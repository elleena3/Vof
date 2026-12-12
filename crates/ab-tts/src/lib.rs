use ab_core::types::EmotionTag;
use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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

/// 프리셋 엔진(Supertonic 3 / Kokoro)용 결정론적 화자 슬롯 매퍼
pub fn map_voice_preset_slot(gender: &str, age_band: &str, speaker_idx: usize) -> String {
    let g = gender.to_lowercase();
    let a = age_band.to_lowercase();
    let pool: &[&str] = match (g.as_str(), a.as_str()) {
        ("male", "elder") => &["M_ELDER_01", "M_ELDER_02"],
        ("male", "child") => &["M_YOUNG_01", "M_YOUNG_02"],
        ("male", _) => &["M_ADULT_01", "M_ADULT_02", "M_ADULT_03", "M_ADULT_04"],
        ("female", "elder") => &["F_ELDER_01", "F_ELDER_02"],
        ("female", "child") => &["F_YOUNG_01", "F_YOUNG_02"],
        ("female", _) => &["F_ADULT_01", "F_ADULT_02", "F_ADULT_03", "F_ADULT_04"],
        _ => &["NARRATOR_01", "NARRATOR_02"],
    };
    pool[speaker_idx % pool.len()].to_string()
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
            // 쉼표에 가중치 우선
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

/// Qwen3-TTS 상주 HTTP 서버 (`tts-server.exe`, qwentts.cpp OpenAI-compatible + 클론 보이스 레지스트리)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_all_five_emotions_to_three_anchors() {
        assert_eq!(route_emotion_to_anchor(EmotionTag::Neutral).anchor_slot, "neutral");
        assert_eq!(route_emotion_to_anchor(EmotionTag::Soft).anchor_slot, "soft");
        assert_eq!(route_emotion_to_anchor(EmotionTag::Intense).anchor_slot, "intense");
        assert_eq!(route_emotion_to_anchor(EmotionTag::Joyful).anchor_slot, "neutral");
        assert_eq!(route_emotion_to_anchor(EmotionTag::Tense).anchor_slot, "intense");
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
}
