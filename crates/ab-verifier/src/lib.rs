pub mod dsp;
pub mod fbank;
pub mod g2p_cer;
pub mod wespeaker;

use ab_core::process_guard::GuardedChild;
use ab_core::system_guards::{allocate_ephemeral_loopback_port, generate_session_bearer_token};
use ab_core::types::EmotionTag;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordTimestamp {
    pub word: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsrTranscription {
    pub text: String,
    pub word_timestamps: Vec<WordTimestamp>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VerificationVerdict {
    Pass {
        cer: f64,
        speaker_sim: Option<f64>,
    },
    Warning {
        cer: f64,
        speaker_sim: Option<f64>,
        reason: String,
    },
    Fail {
        cer: f64,
        reason: String,
    },
    VoiceDriftFail {
        target_sim: f64,
        best_other_sim: f64,
    },
}

#[derive(Debug, Clone)]
pub struct CrispAsrLaunchConfig {
    pub gpu_binary: Option<PathBuf>,
    pub cpu_binary: PathBuf,
    pub backend: String, // "cohere_v2"
    pub model_path: PathBuf,
    pub default_lang: String,
    pub threads: usize,
    pub try_gpu: bool,
}

/// CrispASR 상주 HTTP ASR 서버 (`crispasr.exe --server --backend cohere_v2`)
/// GPU 기동 실패(VRAM 부족 등) 시 CPU 안전 빌드로 무중단 폴백합니다.
pub struct CrispAsrServerHandle {
    child: GuardedChild,
    pub base_url: String,
    pub bearer_token: String,
    pub active_device: String, // "gpu" | "cpu"
    pub fallback_reason: Option<String>,
    http: reqwest::Client,
}

impl CrispAsrServerHandle {
    pub async fn start_adaptive(cfg: &CrispAsrLaunchConfig) -> Result<Self> {
        let mut fallback_reason = None;
        if cfg.try_gpu {
            if let Some(gpu_bin) = &cfg.gpu_binary {
                if gpu_bin.exists() {
                    match Self::spawn_and_wait(gpu_bin, cfg, "gpu", None).await {
                        Ok(h) => return Ok(h),
                        Err(e) => {
                            let reason = format!(
                                "GPU ASR 검수 엔진 기동 실패 → CPU 안전 폴백 ({})",
                                e
                            );
                            tracing::warn!("{}", reason);
                            fallback_reason = Some(reason);
                        }
                    }
                }
            }
        }
        Self::spawn_and_wait(&cfg.cpu_binary, cfg, "cpu", fallback_reason).await
    }

    async fn spawn_and_wait(
        binary: &Path,
        cfg: &CrispAsrLaunchConfig,
        device_tag: &str,
        fallback_reason: Option<String>,
    ) -> Result<Self> {
        let port = allocate_ephemeral_loopback_port()?;
        let bearer = generate_session_bearer_token();

        let args = vec![
            "--server".to_string(),
            "--backend".to_string(),
            cfg.backend.clone(),
            "-m".to_string(),
            cfg.model_path.to_string_lossy().to_string(),
            "-l".to_string(),
            cfg.default_lang.clone(),
            "-t".to_string(),
            cfg.threads.max(1).to_string(),
            "--host".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            port.to_string(),
        ];

        let work_dir = binary.parent();
        let mut child = GuardedChild::spawn_with_env(
            binary,
            &args,
            work_dir,
            &[("CRISPASR_API_KEYS", bearer.as_str())],
        )?;

        let base_url = format!("http://127.0.0.1:{}", port);
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()?;

        let deadline = Instant::now() + Duration::from_secs(90);
        let health_url = format!("{}/health", base_url);
        loop {
            if !child.is_alive() {
                bail!("CrispASR 검수 서버가 로딩 중 조기 종료되었습니다.");
            }
            if let Ok(resp) = http.get(&health_url).send().await {
                if resp.status().is_success() {
                    break;
                }
            }
            if Instant::now() >= deadline {
                bail!("CrispASR 검수 서버 /health 준비 시간 초과 (90초)");
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }

        Ok(Self {
            child,
            base_url,
            bearer_token: bearer,
            active_device: device_tag.to_string(),
            fallback_reason,
            http,
        })
    }

    pub fn peak_ram_mb(&self) -> f64 {
        self.child.memory_snapshot().working_set_mb
    }

    pub fn client(&self) -> CrispAsrClient {
        CrispAsrClient {
            base_url: self.base_url.clone(),
            bearer_token: self.bearer_token.clone(),
            http: self.http.clone(),
        }
    }
}

/// CrispASR HTTP 사이드카 클라이언트 (Cohere Transcribe 2 Nano / 2B GGUF, OpenAI 호환 API)
#[derive(Clone)]
pub struct CrispAsrClient {
    base_url: String,
    bearer_token: String,
    http: reqwest::Client,
}

impl CrispAsrClient {
    pub fn new(base_url: String, bearer_token: String) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            bearer_token,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        }
    }

    pub async fn transcribe_wav(
        &self,
        wav_bytes: Vec<u8>,
        lang: &str,
        with_timestamps: bool,
    ) -> Result<AsrTranscription> {
        let part = reqwest::multipart::Part::bytes(wav_bytes)
            .file_name("chunk_16k.wav")
            .mime_str("audio/wav")?;
        let mut form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("language", lang.to_string())
            .text(
                "response_format",
                if with_timestamps { "verbose_json" } else { "json" },
            );
        if with_timestamps {
            form = form.text("timestamp_granularities[]", "word");
        }

        let resp = self
            .http
            .post(format!("{}/v1/audio/transcriptions", self.base_url))
            .bearer_auth(&self.bearer_token)
            .multipart(form)
            .send()
            .await
            .context("CrispASR /v1/audio/transcriptions 요청 실패")?
            .error_for_status()
            .context("CrispASR HTTP 오류 응답")?;

        let json: serde_json::Value = resp.json().await?;
        let text = json
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();

        let mut word_timestamps = Vec::new();
        if let Some(words) = json.get("words").and_then(|v| v.as_array()) {
            for w in words {
                if let (Some(word), Some(s), Some(e)) = (
                    w.get("word").and_then(|v| v.as_str()),
                    w.get("start").and_then(|v| v.as_f64()),
                    w.get("end").and_then(|v| v.as_f64()),
                ) {
                    word_timestamps.push(WordTimestamp {
                        word: word.to_string(),
                        start_ms: (s * 1000.0).round() as u64,
                        end_ms: (e * 1000.0).round() as u64,
                    });
                }
            }
        } else if let Some(segs) = json.get("segments").and_then(|v| v.as_array()) {
            for seg in segs {
                if let (Some(word), Some(s), Some(e)) = (
                    seg.get("text").and_then(|v| v.as_str()),
                    seg.get("start").and_then(|v| v.as_f64()),
                    seg.get("end").and_then(|v| v.as_f64()),
                ) {
                    word_timestamps.push(WordTimestamp {
                        word: word.trim().to_string(),
                        start_ms: (s * 1000.0).round() as u64,
                        end_ms: (e * 1000.0).round() as u64,
                    });
                }
            }
        }
        Ok(AsrTranscription {
            text,
            word_timestamps,
        })
    }
}

/// 256차원 화자 임베딩 코사인 유사도
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = (na.sqrt() * nb.sqrt()).max(1e-9);
    dot / denom
}

/// 화자 음색 이탈 판별 (3음절 미만 초단문 면제, 절대 임계치 AND 상대 마진 < 0.05)
pub fn is_voice_drift(
    target_sim: f32,
    best_other_sim: f32,
    emotion: EmotionTag,
    syllable_count: usize,
) -> bool {
    if syllable_count < 3 {
        return false;
    }
    let abs_threshold = match emotion {
        EmotionTag::Neutral => 0.62,
        _ => 0.52,
    };
    target_sim < abs_threshold && (target_sim - best_other_sim) < 0.05
}

/// 2축 역검증 종합 판정 (DSP + 화자 음색 + G2P CER + 말꼬리 4음절)
pub fn evaluate_verification(
    samples_16k: &[f32],
    reference_text: &str,
    hypothesis_text: Option<&str>,
    emotion: EmotionTag,
    target_sim: Option<f32>,
    best_other_sim: Option<f32>,
) -> VerificationVerdict {
    let syllable_count = reference_text
        .chars()
        .filter(|c| ('가'..='힣').contains(c) || c.is_alphanumeric())
        .count();

    if let Some(dsp_err) = dsp::analyze_dsp(samples_16k, syllable_count) {
        return VerificationVerdict::Fail {
            cer: 1.0,
            reason: dsp_err,
        };
    }

    if let (Some(ts), Some(os)) = (target_sim, best_other_sim) {
        if is_voice_drift(ts, os, emotion, syllable_count) {
            return VerificationVerdict::VoiceDriftFail {
                target_sim: ts as f64,
                best_other_sim: os as f64,
            };
        }
    }

    let Some(hyp) = hypothesis_text else {
        // Tier D 저사양 DSP 단독 고속 검수 모드
        return VerificationVerdict::Pass {
            cer: 0.0,
            speaker_sim: target_sim.map(|v| v as f64),
        };
    };

    let m = g2p_cer::compute_g2p_jamo_cer_detailed(reference_text, hyp);
    let warn_limit = if m.is_code_switched { 0.18 } else { 0.15 };

    if m.full_jamo_cer <= 0.05 && m.tail_jamo_cer <= 0.25 {
        VerificationVerdict::Pass {
            cer: m.full_jamo_cer,
            speaker_sim: target_sim.map(|v| v as f64),
        }
    } else if m.full_jamo_cer <= warn_limit && m.tail_jamo_cer <= 0.35 {
        VerificationVerdict::Warning {
            cer: m.full_jamo_cer,
            speaker_sim: target_sim.map(|v| v as f64),
            reason: format!(
                "발음 확인 필요 (CER {:.1}%, 말꼬리 {:.1}%)",
                m.full_jamo_cer * 100.0,
                m.tail_jamo_cer * 100.0
            ),
        }
    } else {
        VerificationVerdict::Fail {
            cer: m.full_jamo_cer,
            reason: format!(
                "발음 누락/오류 (CER {:.1}%, 말꼬리 {:.1}%)",
                m.full_jamo_cer * 100.0,
                m.tail_jamo_cer * 100.0
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn g2p_jamo_cer_matches_korean_phonological_rules() {
        let cer = g2p_cer::compute_g2p_jamo_cer("독립과 학교", "동닙과 학꾜");
        assert_eq!(cer, 0.0);
    }

    #[test]
    fn code_switch_cer_compensation_reduces_false_positives() {
        let m = g2p_cer::compute_g2p_jamo_cer_detailed(
            "로컬 AI GPU 가속",
            "로컬 에이아이 지피유 가속",
        );
        assert!(m.is_code_switched);
        assert!(m.full_jamo_cer < 0.05);
    }

    #[test]
    fn separated_fbank_shapes_match_wespeaker_80_and_cohere_128() {
        let pcm: Vec<f32> = (0..16_000)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin() * 0.2)
            .collect();
        let ws = fbank::compute_wespeaker_kaldi_fbank_80(&pcm);
        let cohere = fbank::compute_cohere_nemo_fbank_128(&pcm);
        assert_eq!(ws.shape()[0], 1);
        assert_eq!(ws.shape()[2], 80);
        assert_eq!(cohere.shape()[0], 1);
        assert_eq!(cohere.shape()[1], 128);
    }

    #[test]
    fn speaker_guard_catches_voice_drift_and_exempts_short_utterance() {
        assert!(is_voice_drift(0.45, 0.60, EmotionTag::Neutral, 8));
        assert!(!is_voice_drift(0.45, 0.60, EmotionTag::Neutral, 2)); // 3음절 미만 면제
        assert!(!is_voice_drift(0.58, 0.40, EmotionTag::Intense, 10)); // 마진 충분 + 감정 허용
    }

    #[test]
    fn wespeaker_embedding_roundtrip_and_l2_norm() {
        let emb = wespeaker::l2_normalize(&[3.0, 4.0, 0.0]);
        assert!((emb[0] - 0.6).abs() < 1e-5);
        assert!((emb[1] - 0.8).abs() < 1e-5);
        let bytes = wespeaker::embedding_to_bytes(&emb);
        let decoded = wespeaker::bytes_to_embedding(&bytes).unwrap();
        assert!((cosine_similarity(&emb, &decoded) - 1.0).abs() < 1e-5);
    }

    #[tokio::test]
    async fn crispasr_client_parses_verbose_json_transcript() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let body = serde_json::json!({
                    "text": "별빛 시계탑의 작은 여우",
                    "words": [
                        {"word": "별빛", "start": 0.1, "end": 0.45},
                        {"word": "시계탑의", "start": 0.46, "end": 0.95}
                    ]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let client = CrispAsrClient::new(format!("http://{}", addr), "tok".into());
        let tr = client
            .transcribe_wav(vec![0u8; 44], "ko", true)
            .await
            .unwrap();
        assert_eq!(tr.text, "별빛 시계탑의 작은 여우");
        assert_eq!(tr.word_timestamps.len(), 2);
        assert_eq!(tr.word_timestamps[0].start_ms, 100);
    }
}
