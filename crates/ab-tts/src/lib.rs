use ab_core::process_guard::GuardedChild;
use ab_core::system_guards::{allocate_ephemeral_loopback_port, generate_session_bearer_token};
use ab_core::types::EmotionTag;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmotionAnchorRoute {
    pub anchor_slot: &'static str, // "neutral" | "soft" | "intense"
    pub gain_db: f32,
    pub speed_mult: f32,
    pub temp_delta: f32,
    pub pause_delta_ms: i32,
}

/// 5종 감정 → 3종 앵커(neutral/soft/intense) + DSP 결정론적 매핑 (v2.1 계약)
pub fn route_emotion_to_anchor(emotion: EmotionTag) -> EmotionAnchorRoute {
    match emotion {
        EmotionTag::Neutral => EmotionAnchorRoute {
            anchor_slot: "neutral",
            gain_db: 0.0,
            speed_mult: 1.00,
            temp_delta: 0.0,
            pause_delta_ms: 0,
        },
        EmotionTag::Soft => EmotionAnchorRoute {
            anchor_slot: "soft",
            gain_db: -3.0,
            speed_mult: 0.96,
            temp_delta: -0.05,
            pause_delta_ms: 50,
        },
        EmotionTag::Intense => EmotionAnchorRoute {
            anchor_slot: "intense",
            gain_db: 2.0,
            speed_mult: 1.03,
            temp_delta: 0.05,
            pause_delta_ms: -40,
        },
        EmotionTag::Joyful => EmotionAnchorRoute {
            anchor_slot: "neutral",
            gain_db: 0.5,
            speed_mult: 1.04,
            temp_delta: 0.05,
            pause_delta_ms: -20,
        },
        EmotionTag::Tense => EmotionAnchorRoute {
            anchor_slot: "intense",
            gain_db: 1.0,
            speed_mult: 1.05,
            temp_delta: 0.0,
            pause_delta_ms: -80,
        },
    }
}

/// Supertonic 3 GGUF 내장 10종 성우 슬롯 (F1..F5, M1..M5) 결정론적 매퍼
pub fn map_supertonic_voice_preset(gender: &str, age_band: &str, speaker_idx: usize) -> String {
    let g = gender.to_lowercase();
    let a = age_band.to_lowercase();
    let pool: &[&str] = match (g.as_str(), a.as_str()) {
        ("male", "elder") => &["M5", "M4"],
        ("male", "child") => &["M2", "M3"],
        ("male", _) => &["M1", "M2", "M3", "M4", "M5"],
        ("female", "elder") => &["F5", "F4"],
        ("female", "child") => &["F2", "F3"],
        ("female", _) => &["F1", "F2", "F3", "F4", "F5"],
        _ => &["M1", "F1", "M2", "F2"],
    };
    pool[speaker_idx % pool.len()].to_string()
}

/// 범용 프리셋 엔진용 화자 슬롯 매퍼 (하위 호환 유지)
pub fn map_voice_preset_slot(gender: &str, age_band: &str, speaker_idx: usize) -> String {
    map_supertonic_voice_preset(gender, age_band, speaker_idx)
}

/// 3단계 에스컬레이션 재시도 정책
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EscalationParams {
    pub seed: i64,
    pub temperature: f32,
    pub split_clause: bool,
}

pub fn escalation_params_for_attempt(base_seed: i64, attempt: u32) -> Option<EscalationParams> {
    match attempt {
        0 => Some(EscalationParams {
            seed: base_seed,
            temperature: 0.70,
            split_clause: false,
        }),
        1 => Some(EscalationParams {
            seed: base_seed.wrapping_add(137),
            temperature: 0.45,
            split_clause: false,
        }),
        2 => Some(EscalationParams {
            seed: base_seed.wrapping_add(271),
            temperature: 0.40,
            split_clause: true,
        }),
        _ => None, // 3회 실패 시 보조 엔진 폴백 또는 NeedsManualFix 격리
    }
}

/// Attempt 2 절 단위 2분할 유틸 (중앙 인근 쉼표/공백 기준)
pub fn split_at_clause_midpoint(text: &str) -> Option<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 12 {
        return None;
    }
    let mid = chars.len() / 2;
    let mut best_idx: Option<usize> = None;
    let mut best_dist = usize::MAX;
    for (i, &c) in chars.iter().enumerate() {
        if i < 4 || i + 4 >= chars.len() {
            continue;
        }
        let is_break = matches!(c, ',' | '，' | ';' | ' ' | '·');
        if is_break {
            let d = i.abs_diff(mid);
            let weighted = if matches!(c, ',' | '，' | ';') {
                d / 2
            } else {
                d
            };
            if weighted < best_dist {
                best_dist = weighted;
                best_idx = Some(i);
            }
        }
    }
    let idx = best_idx?;
    let left: String = chars[..=idx].iter().collect();
    let right: String = chars[idx + 1..].iter().collect();
    let (l, r) = (left.trim().to_string(), right.trim().to_string());
    if l.is_empty() || r.is_empty() {
        None
    } else {
        Some((l, r))
    }
}

#[derive(Debug, Clone)]
pub struct SynthRequest {
    pub text: String,
    pub lang: String,
    pub speaker_id: String,
    pub emotion: EmotionTag,
    pub anchor_wav_path: Option<PathBuf>,
    pub anchor_transcript: Option<String>,
    pub preset_slot: Option<String>,
    pub voice_prompt: Option<String>,
    pub seed: i64,
    pub temperature: f32,
    pub speed_rate: f32,
}

#[derive(Debug, Clone)]
pub struct SynthAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

#[async_trait]
pub trait TTSEngine: Send + Sync {
    fn engine_name(&self) -> &str;
    async fn synthesize(&self, req: &SynthRequest) -> Result<SynthAudio>;
}

#[derive(Debug, Clone)]
pub struct CrispAsrTtsLaunchConfig {
    pub gpu_binary: Option<PathBuf>,
    pub cpu_binary: PathBuf,
    pub backend: String, // "supertonic" | "qwen3-tts" | "qwen3-tts-1.7b-voicedesign" | "kokoro"
    pub model_path: PathBuf,
    pub codec_path: Option<PathBuf>,
    pub voice_dir: Option<PathBuf>,
    pub default_voice_file: Option<PathBuf>,
    pub default_lang: String,
    pub threads: usize,
    pub try_gpu: bool,
}

/// CrispASR 통합 TTS 상주 HTTP 서버 (`crispasr.exe --server`)
/// Supertonic 3 / Qwen3-TTS 0.6B / Qwen3-TTS 1.7B VoiceDesign / Kokoro 82M을 단일 C++ 바이너리로 구동.
/// GPU 기동 실패(VRAM 부족 등) 시 CPU 안전 빌드로 무중단 폴백합니다.
pub struct CrispAsrTtsServer {
    child: GuardedChild,
    pub base_url: String,
    pub bearer_token: String,
    pub backend: String,
    pub active_device: String, // "gpu" | "cpu"
    pub fallback_reason: Option<String>,
    http: reqwest::Client,
}

impl CrispAsrTtsServer {
    pub async fn start_adaptive(cfg: &CrispAsrTtsLaunchConfig) -> Result<Self> {
        let mut fallback_reason: Option<String> = None;

        if cfg.try_gpu {
            if let Some(gpu_bin) = &cfg.gpu_binary {
                if gpu_bin.exists() {
                    match Self::spawn_and_wait(gpu_bin, cfg, "gpu", None).await {
                        Ok(server) => return Ok(server),
                        Err(e) => {
                            let reason = format!(
                                "GPU TTS 엔진({}) 기동 실패 → CPU 안전 모드로 전환 ({})",
                                cfg.backend, e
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
        cfg: &CrispAsrTtsLaunchConfig,
        device_tag: &str,
        fallback_reason: Option<String>,
    ) -> Result<Self> {
        let port = allocate_ephemeral_loopback_port()?;
        let bearer = generate_session_bearer_token();

        let mut args = vec![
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
            "--no-spoken-disclaimer".to_string(),
            "--accept-marking-responsibility".to_string(),
        ];
        if let Some(codec) = &cfg.codec_path {
            if codec.exists() {
                args.push("--codec-model".to_string());
                args.push(codec.to_string_lossy().to_string());
            }
        }
        if let Some(vdir) = &cfg.voice_dir {
            if vdir.exists() {
                args.push("--voice-dir".to_string());
                args.push(vdir.to_string_lossy().to_string());
            }
        }
        if let Some(vf) = &cfg.default_voice_file {
            if vf.exists() {
                args.push("--voice".to_string());
                args.push(vf.to_string_lossy().to_string());
            }
        }

        let work_dir = binary.parent();
        let mut child = GuardedChild::spawn_with_env(
            binary,
            &args,
            work_dir,
            &[("CRISPASR_API_KEYS", bearer.as_str())],
        )?;

        let base_url = format!("http://127.0.0.1:{}", port);
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(180))
            .build()?;

        let deadline = Instant::now() + Duration::from_secs(90);
        let health_url = format!("{}/health", base_url);
        loop {
            if !child.is_alive() {
                bail!(
                    "CrispASR TTS 서버({})가 모델 로딩 중 조기 종료되었습니다.",
                    cfg.backend
                );
            }
            if let Ok(resp) = http.get(&health_url).send().await {
                if resp.status().is_success() {
                    break;
                }
            }
            if Instant::now() >= deadline {
                bail!("CrispASR TTS 서버 /health 준비 시간 초과 (90초)");
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }

        Ok(Self {
            child,
            base_url,
            bearer_token: bearer,
            backend: cfg.backend.clone(),
            active_device: device_tag.to_string(),
            fallback_reason,
            http,
        })
    }

    pub fn peak_ram_mb(&self) -> f64 {
        self.child.memory_snapshot().working_set_mb
    }

    pub fn engine(&self) -> CrispAsrTtsEngine {
        CrispAsrTtsEngine {
            base_url: self.base_url.clone(),
            bearer_token: self.bearer_token.clone(),
            backend: self.backend.clone(),
            http: self.http.clone(),
        }
    }
}

/// CrispASR `/v1/audio/speech` OpenAI-compatible HTTP TTS 클라이언트
#[derive(Clone)]
pub struct CrispAsrTtsEngine {
    base_url: String,
    bearer_token: String,
    backend: String,
    http: reqwest::Client,
}

impl CrispAsrTtsEngine {
    pub fn new(base_url: String, bearer_token: String, backend: String) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            bearer_token,
            backend,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(180))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        }
    }
}

#[async_trait]
impl TTSEngine for CrispAsrTtsEngine {
    fn engine_name(&self) -> &str {
        &self.backend
    }

    async fn synthesize(&self, req: &SynthRequest) -> Result<SynthAudio> {
        let route = route_emotion_to_anchor(req.emotion);
        let speed = (req.speed_rate * route.speed_mult).clamp(0.5, 2.0);
        let temp = (req.temperature + route.temp_delta).clamp(0.0, 1.2);

        let mut payload = serde_json::json!({
            "model": self.backend,
            "input": req.text,
            "language": req.lang,
            "speed": speed,
            "seed": req.seed.abs(),
            "response_format": "wav",
            "spoken_disclaimer": false
        });

        if self.backend == "supertonic" {
            let preset = req
                .preset_slot
                .clone()
                .unwrap_or_else(|| "M1".to_string());
            payload["voice"] = serde_json::Value::String(preset);
        } else if self.backend.contains("voicedesign") {
            payload["temperature"] = serde_json::json!(temp);
            if let Some(instr) = &req.voice_prompt {
                if !instr.trim().is_empty() {
                    payload["instructions"] = serde_json::Value::String(instr.clone());
                }
            }
        } else if self.backend.contains("qwen3-tts") {
            payload["temperature"] = serde_json::json!(temp);
            if let Some(anchor) = &req.anchor_wav_path {
                if let Some(fname) = anchor.file_name().and_then(|s| s.to_str()) {
                    payload["voice"] = serde_json::Value::String(fname.to_string());
                    payload["consent_attestation"] =
                        serde_json::Value::String("Local user-created audiobook voice anchor".into());
                }
            }
            if let Some(rt) = &req.anchor_transcript {
                if !rt.trim().is_empty() {
                    payload["ref_text"] = serde_json::Value::String(rt.clone());
                }
            }
        } else if let Some(preset) = &req.preset_slot {
            payload["voice"] = serde_json::Value::String(preset.clone());
        }

        let resp = self
            .http
            .post(format!("{}/v1/audio/speech", self.base_url))
            .bearer_auth(&self.bearer_token)
            .json(&payload)
            .send()
            .await
            .context("CrispASR TTS HTTP 호출 실패")?
            .error_for_status()
            .context("CrispASR TTS HTTP 오류 응답")?;

        let wav_bytes = resp.bytes().await?;
        decode_wav_bytes_to_f32(&wav_bytes)
    }
}

/// 독립형 qwentts.cpp 상주 HTTP 서버 (`tts-server.exe`) 지원 어댑터
pub struct QwenTtsServerEngine {
    base_url: String,
    bearer_token: String,
    http: reqwest::Client,
}

impl QwenTtsServerEngine {
    pub fn new(base_url: String, bearer_token: String) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            bearer_token,
            http: reqwest::Client::new(),
        }
    }
}

#[async_trait]
impl TTSEngine for QwenTtsServerEngine {
    fn engine_name(&self) -> &str {
        "qwentts_server"
    }

    async fn synthesize(&self, req: &SynthRequest) -> Result<SynthAudio> {
        let route = route_emotion_to_anchor(req.emotion);
        let body = serde_json::json!({
            "input": req.text,
            "voice": req.speaker_id,
            "language": req.lang,
            "speed": (req.speed_rate * route.speed_mult).clamp(0.7, 1.5),
            "temperature": (req.temperature + route.temp_delta).clamp(0.1, 1.2),
            "seed": req.seed,
            "response_format": "wav",
            "ref_audio": req.anchor_wav_path.as_ref().map(|p| p.to_string_lossy().to_string()),
            "ref_text": req.anchor_transcript,
        });

        let resp = self
            .http
            .post(format!("{}/v1/audio/speech", self.base_url))
            .bearer_auth(&self.bearer_token)
            .json(&body)
            .send()
            .await?
            .error_for_status()?;

        let wav_bytes = resp.bytes().await?;
        decode_wav_bytes_to_f32(&wav_bytes)
    }
}

/// Windows 내장 SAPI5 (모델 미설치 / Tier D 즉시 체험용) + 크로스플랫폼 오프라인 미리보기 폴백 엔진
pub struct BuiltinFallbackTtsEngine;

#[async_trait]
impl TTSEngine for BuiltinFallbackTtsEngine {
    fn engine_name(&self) -> &str {
        "builtin_fallback_tts"
    }

    async fn synthesize(&self, req: &SynthRequest) -> Result<SynthAudio> {
        #[cfg(windows)]
        {
            if let Ok(audio) = synthesize_windows_sapi5(&req.text, req.speed_rate) {
                if !audio.samples.is_empty() {
                    return Ok(audio);
                }
            }
        }
        Ok(synthesize_offline_preview_tone(
            &req.text,
            &req.speaker_id,
            req.emotion,
        ))
    }
}

#[cfg(windows)]
fn synthesize_windows_sapi5(text: &str, speed_rate: f32) -> Result<SynthAudio> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let tmp_wav = std::env::temp_dir().join(format!("vof_sapi_{}.wav", uuid::Uuid::new_v4()));
    let rate = (((speed_rate - 1.0) * 8.0).round() as i32).clamp(-6, 6);
    let escaped = text.replace('\'', "''").replace('\n', " ");
    let script = format!(
        "Add-Type -AssemblyName System.Speech; \
         $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
         $s.Rate = {}; \
         $s.SetOutputToWaveFile('{}'); \
         $s.Speak('{}'); \
         $s.Dispose();",
        rate,
        tmp_wav.display(),
        escaped
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if !status.success() || !tmp_wav.exists() {
        let _ = std::fs::remove_file(&tmp_wav);
        anyhow::bail!("Windows SAPI5 합성 실패");
    }
    let bytes = std::fs::read(&tmp_wav)?;
    let _ = std::fs::remove_file(&tmp_wav);
    decode_wav_bytes_to_f32(&bytes)
}

/// 모델 미설치 환경에서도 오디오 파이프라인·재생·내보내기를 즉시 검증할 수 있는 부드러운 음절 리듬 프리뷰
pub fn synthesize_offline_preview_tone(
    text: &str,
    speaker_id: &str,
    emotion: EmotionTag,
) -> SynthAudio {
    let sr = 24_000u32;
    let syl_count = text
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
        .count()
        .clamp(3, 60);
    let base_freq = match speaker_id {
        "fox" => 392.0f32,
        "owl" => 196.0f32,
        "system_voice" => 523.25f32,
        _ => 261.63f32,
    };
    let emo_mult = match emotion {
        EmotionTag::Intense => 1.15,
        EmotionTag::Joyful => 1.10,
        EmotionTag::Soft => 0.90,
        EmotionTag::Tense => 1.08,
        EmotionTag::Neutral => 1.0,
    };
    let syl_samples = (sr as f32 * 0.14) as usize;
    let gap_samples = (sr as f32 * 0.03) as usize;
    let mut out = Vec::with_capacity(syl_count * (syl_samples + gap_samples));

    for idx in 0..syl_count {
        let pitch = base_freq * emo_mult * (1.0 + ((idx % 5) as f32 - 2.0) * 0.04);
        for n in 0..syl_samples {
            let t = n as f32 / sr as f32;
            let env = (std::f32::consts::PI * n as f32 / syl_samples as f32).sin();
            let wave = (2.0 * std::f32::consts::PI * pitch * t).sin() * 0.65
                + (2.0 * std::f32::consts::PI * pitch * 2.0 * t).sin() * 0.25;
            out.push(wave * env * 0.22);
        }
        out.extend(std::iter::repeat_n(0.0f32, gap_samples));
    }
    SynthAudio {
        samples: out,
        sample_rate: sr,
    }
}

pub fn decode_wav_bytes_to_f32(bytes: &[u8]) -> Result<SynthAudio> {
    let cursor = std::io::Cursor::new(bytes);
    let mut reader = hound::WavReader::new(cursor)?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?,
        hound::SampleFormat::Int => {
            let max_v = ((1i64 << (spec.bits_per_sample - 1)) - 1) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max_v))
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    let mono = if channels == 1 {
        raw
    } else {
        raw.chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / channels as f32)
            .collect()
    };
    Ok(SynthAudio {
        samples: mono,
        sample_rate: spec.sample_rate,
    })
}

/// f32 PCM을 메모리 내 16-bit WAV 바이트로 인코딩 (ASR 전송 / 테스트용)
pub fn encode_f32_to_wav_bytes(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    {
        let mut writer = hound::WavWriter::new(&mut buf, spec)?;
        for &s in samples {
            let clamped = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            writer.write_sample(clamped)?;
        }
        writer.finalize()?;
    }
    Ok(buf.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn maps_all_five_emotions_to_three_anchors() {
        assert_eq!(route_emotion_to_anchor(EmotionTag::Neutral).anchor_slot, "neutral");
        assert_eq!(route_emotion_to_anchor(EmotionTag::Soft).anchor_slot, "soft");
        assert_eq!(route_emotion_to_anchor(EmotionTag::Intense).anchor_slot, "intense");
        assert_eq!(route_emotion_to_anchor(EmotionTag::Joyful).anchor_slot, "neutral");
        assert_eq!(route_emotion_to_anchor(EmotionTag::Tense).anchor_slot, "intense");
    }

    #[test]
    fn maps_supertonic_voices_to_f1_f5_and_m1_m5() {
        assert_eq!(map_supertonic_voice_preset("Female", "Adult", 0), "F1");
        assert_eq!(map_supertonic_voice_preset("Male", "Elder", 0), "M5");
        assert_eq!(map_supertonic_voice_preset("Female", "Child", 1), "F3");
    }

    #[test]
    fn splits_long_sentence_near_clause_midpoint() {
        let (l, r) = split_at_clause_midpoint(
            "깊은 밤 언덕 위 시계탑에서, 은은한 종소리가 멀리 퍼졌습니다.",
        )
        .unwrap();
        assert!(l.ends_with(','));
        assert!(r.starts_with("은은한"));
    }

    #[test]
    fn escalation_stops_after_attempt_2() {
        assert!(escalation_params_for_attempt(100, 0).is_some());
        assert!(escalation_params_for_attempt(100, 2).unwrap().split_clause);
        assert!(escalation_params_for_attempt(100, 3).is_none());
    }

    #[tokio::test]
    async fn crispasr_tts_engine_sends_bearer_and_decodes_wav() {
        let wav_bytes = encode_f32_to_wav_bytes(&vec![0.1f32; 2400], 24_000).unwrap();
        let wav_clone = wav_bytes.clone();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                assert!(req_str.contains("authorization: Bearer secret123") || req_str.contains("Authorization: Bearer secret123"));
                assert!(req_str.contains("\"spoken_disclaimer\":false"));
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    wav_clone.len()
                );
                let _ = sock.write_all(header.as_bytes()).await;
                let _ = sock.write_all(&wav_clone).await;
            }
        });

        let eng = CrispAsrTtsEngine::new(
            format!("http://{}", addr),
            "secret123".into(),
            "supertonic".into(),
        );
        let audio = eng
            .synthesize(&SynthRequest {
                text: "안녕하세요, 테스트입니다.".into(),
                lang: "ko".into(),
                speaker_id: "narrator".into(),
                emotion: EmotionTag::Neutral,
                anchor_wav_path: None,
                anchor_transcript: None,
                preset_slot: Some("M1".into()),
                voice_prompt: None,
                seed: 42,
                temperature: 0.7,
                speed_rate: 1.0,
            })
            .await
            .unwrap();
        assert_eq!(audio.sample_rate, 24_000);
        assert_eq!(audio.samples.len(), 2400);
    }
}
