pub mod dsp;
pub mod fbank;
pub mod g2p_cer;

use ab_core::types::EmotionTag;
use anyhow::Result;
use serde::{Deserialize, Serialize};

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

/// CrispASR HTTP 사이드카 클라이언트 (Cohere Transcribe 2 Nano / 2B GGUF, verbatim + 명시 언어 강제)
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
            http: reqwest::Client::new(),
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
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("language", lang.to_string())
            .text("mode", "verbatim")
            .text(
                "timestamp_granularities",
                if with_timestamps { "word" } else { "none" },
            );

        let resp = self
            .http
            .post(format!("{}/v1/audio/transcriptions", self.base_url))
            .bearer_auth(&self.bearer_token)
            .multipart(form)
            .send()
            .await?
            .error_for_status()?;

        let json: serde_json::Value = resp.json().await?;
        let text = json
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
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
}
