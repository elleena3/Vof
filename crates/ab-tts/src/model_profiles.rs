use crate::{presets_for_tts_backend, VoicePresetOption};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// 모델 특성별 전문가 미세조정 파라미터 (모두 Option — 미지정 시 모델별 오디오북 최적 기본값 자동 적용)
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct TtsExpertParams {
    /// 추론/디퓨전 스텝 수 (Supertonic: 2~16 기본 5 · VoxCPM2: 4~24 기본 10 · OmniVoice: 8~48 기본 24 · Chatterbox: 4~20 기본 10)
    #[serde(default)]
    pub num_steps: Option<i32>,
    /// 샘플링 온도/표현 다양성 (Qwen3: 0.2~1.2 기본 0.7 · CosyVoice3: 0.2~1.3 기본 0.8 · Chatterbox: 0.2~1.3 기본 0.8)
    #[serde(default)]
    pub temperature: Option<f32>,
    /// 가이던스(CFG) 강도 (Chatterbox: 0.0~1.0 기본 0.5)
    #[serde(default)]
    pub cfg_scale: Option<f32>,
    /// 감정 과장 강도 (Chatterbox 전용: 0.0~2.0 기본 0.5)
    #[serde(default)]
    pub exaggeration: Option<f32>,
    /// 누적 확률 컷오프 top_p (Chatterbox: 0.5~1.0 기본 0.95)
    #[serde(default)]
    pub top_p: Option<f32>,
    /// 반복 억제 페널티 (Chatterbox: 1.0~2.0 기본 1.2)
    #[serde(default)]
    pub repetition_penalty: Option<f32>,
    /// 목표 발화 길이(초) — OmniVoice 전용 (0.0이면 자동 추정)
    #[serde(default)]
    pub target_duration_s: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TtsExpertKnobSpec {
    pub key: String,
    pub label: String,
    pub description: String,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub default_value: f32,
    pub is_integer: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OmniVoiceAttrChoice {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OmniVoiceInstructSchema {
    pub genders: Vec<OmniVoiceAttrChoice>,
    pub ages: Vec<OmniVoiceAttrChoice>,
    pub pitches: Vec<OmniVoiceAttrChoice>,
    pub styles: Vec<OmniVoiceAttrChoice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TtsModelProfile {
    pub model_id: String,
    pub backend: String,
    pub native_sample_rate: u32,
    pub license_label: String,
    pub non_commercial_notice: Option<String>,
    /// "presets" | "voice_design" | "custom_voice" | "clone_base" | "clone_or_zero_shot" | "baked_or_clone" | "omnivoice_design" | "expressive_zero_shot"
    pub voice_mode: String,
    pub presets: Vec<VoicePresetOption>,
    pub omnivoice_vocab: Option<OmniVoiceInstructSchema>,
    pub expert_knobs: Vec<TtsExpertKnobSpec>,
    pub default_expert_params: TtsExpertParams,
    pub supports_freeform_instruct: bool,
    pub supports_wav_cloning: bool,
}

/// CrispASR `core/omnivoice_instruct_table.h` 48개 공식 허용 어휘 및 카테고리(그룹당 최대 1개) 검증·정규화.
/// 허용되지 않는 자유 문장이 들어가 HTTP 400이 발생하는 일을 원천 차단합니다.
pub fn sanitize_omnivoice_instruct(raw: &str) -> Option<String> {
    let group_of = |tok: &str| -> Option<u8> {
        match tok {
            "female" | "male" | "女" | "男" => Some(0),
            "child" | "teenager" | "young adult" | "middle-aged" | "elderly" | "儿童" | "少年"
            | "青年" | "中年" | "老年" => Some(1),
            "very low pitch" | "low pitch" | "moderate pitch" | "high pitch"
            | "very high pitch" | "极低音调" | "低音调" | "中音调" | "高音调" | "极高音调" => {
                Some(2)
            }
            "whisper" | "耳语" => Some(3),
            "american accent" | "australian accent" | "british accent" | "canadian accent"
            | "chinese accent" | "indian accent" | "japanese accent" | "korean accent"
            | "portuguese accent" | "russian accent" => Some(4),
            "东北话" | "云南话" | "四川话" | "宁夏话" | "桂林话" | "河南话" | "济南话"
            | "甘肃话" | "石家庄话" | "贵州话" | "陕西话" | "青岛话" => Some(5),
            _ => None,
        }
    };

    let mut used_groups: HashSet<u8> = HashSet::new();
    let mut kept: Vec<String> = Vec::new();
    let mut has_accent = false;
    let mut has_dialect = false;

    for part in raw.split([',', '，']) {
        let t = part.trim().to_lowercase();
        if t.is_empty() {
            continue;
        }
        let Some(g) = group_of(&t) else {
            continue;
        };
        // 영어 억양(4)과 중국어 방언(5)은 동시 사용 불가
        if (g == 4 && has_dialect) || (g == 5 && has_accent) {
            continue;
        }
        if used_groups.insert(g) {
            if g == 4 {
                has_accent = true;
            }
            if g == 5 {
                has_dialect = true;
            }
            kept.push(t);
        }
    }

    if kept.is_empty() {
        None
    } else {
        Some(kept.join(", "))
    }
}

pub fn omnivoice_instruct_schema() -> OmniVoiceInstructSchema {
    OmniVoiceInstructSchema {
        genders: vec![
            OmniVoiceAttrChoice { value: "".into(), label: "자동".into() },
            OmniVoiceAttrChoice { value: "female".into(), label: "여성 (female)".into() },
            OmniVoiceAttrChoice { value: "male".into(), label: "남성 (male)".into() },
        ],
        ages: vec![
            OmniVoiceAttrChoice { value: "".into(), label: "자동".into() },
            OmniVoiceAttrChoice { value: "child".into(), label: "어린이 (child)".into() },
            OmniVoiceAttrChoice { value: "teenager".into(), label: "청소년 (teenager)".into() },
            OmniVoiceAttrChoice { value: "young adult".into(), label: "청년 20~30대 (young adult)".into() },
            OmniVoiceAttrChoice { value: "middle-aged".into(), label: "중년 40~50대 (middle-aged)".into() },
            OmniVoiceAttrChoice { value: "elderly".into(), label: "어르신 (elderly)".into() },
        ],
        pitches: vec![
            OmniVoiceAttrChoice { value: "".into(), label: "자동".into() },
            OmniVoiceAttrChoice { value: "very low pitch".into(), label: "아주 낮은 저음".into() },
            OmniVoiceAttrChoice { value: "low pitch".into(), label: "차분한 저음".into() },
            OmniVoiceAttrChoice { value: "moderate pitch".into(), label: "표준 중음".into() },
            OmniVoiceAttrChoice { value: "high pitch".into(), label: "맑은 고음".into() },
            OmniVoiceAttrChoice { value: "very high pitch".into(), label: "높은 톤".into() },
        ],
        styles: vec![
            OmniVoiceAttrChoice { value: "".into(), label: "일반 낭독".into() },
            OmniVoiceAttrChoice { value: "whisper".into(), label: "속삭임 (whisper)".into() },
        ],
    }
}

/// 각 TTS 모델의 아키텍처 특성에 맞춘 기본값·전문가 옵션 스키마 반환
pub fn profile_for_tts_model(model_id: &str, backend: &str) -> TtsModelProfile {
    let presets = presets_for_tts_backend(backend);

    if backend.contains("supertonic") {
        let def = TtsExpertParams {
            num_steps: Some(5),
            ..Default::default()
        };
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 44_100,
            license_label: "OpenRAIL-M".into(),
            non_commercial_notice: None,
            voice_mode: "presets".into(),
            presets,
            omnivoice_vocab: None,
            expert_knobs: vec![TtsExpertKnobSpec {
                key: "num_steps".into(),
                label: "플로우 스텝 수 (품질 ↔ 속도)".into(),
                description: "기본 5스텝으로 초고속 낭독합니다. 8~12로 올리면 발음 선명도가 높아지고, 3~4로 낮추면 더 빨라집니다.".into(),
                min: 2.0,
                max: 16.0,
                step: 1.0,
                default_value: 5.0,
                is_integer: true,
            }],
            default_expert_params: def,
            supports_freeform_instruct: false,
            supports_wav_cloning: false,
        }
    } else if backend.contains("voicedesign") {
        let def = TtsExpertParams {
            temperature: Some(0.7),
            ..Default::default()
        };
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 24_000,
            license_label: "Apache-2.0".into(),
            non_commercial_notice: None,
            voice_mode: "voice_design".into(),
            presets,
            omnivoice_vocab: None,
            expert_knobs: vec![TtsExpertKnobSpec {
                key: "temperature".into(),
                label: "음색 창의성 (Temperature)".into(),
                description: "기본 0.7. 낮출수록 차분하고 일정한 억양, 높일수록 개성 있고 다채로운 음색이 나옵니다.".into(),
                min: 0.2,
                max: 1.2,
                step: 0.05,
                default_value: 0.7,
                is_integer: false,
            }],
            default_expert_params: def,
            supports_freeform_instruct: true,
            supports_wav_cloning: false,
        }
    } else if backend.contains("customvoice") {
        let def = TtsExpertParams {
            temperature: Some(0.7),
            ..Default::default()
        };
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 24_000,
            license_label: "Apache-2.0".into(),
            non_commercial_notice: None,
            voice_mode: "custom_voice".into(),
            presets,
            omnivoice_vocab: None,
            expert_knobs: vec![TtsExpertKnobSpec {
                key: "temperature".into(),
                label: "억양 변동폭 (Temperature)".into(),
                description: "기본 0.7. 장편 낭독 안정성은 0.55~0.75, 극적인 감정 연기는 0.8~1.0을 권장합니다.".into(),
                min: 0.2,
                max: 1.2,
                step: 0.05,
                default_value: 0.7,
                is_integer: false,
            }],
            default_expert_params: def,
            supports_freeform_instruct: true,
            supports_wav_cloning: false,
        }
    } else if backend.contains("voxcpm2") {
        let def = TtsExpertParams {
            num_steps: Some(10),
            ..Default::default()
        };
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 48_000,
            license_label: "Apache-2.0".into(),
            non_commercial_notice: None,
            voice_mode: "clone_or_zero_shot".into(),
            presets,
            omnivoice_vocab: None,
            expert_knobs: vec![TtsExpertKnobSpec {
                key: "num_steps".into(),
                label: "LocDiT 디퓨전 스텝 수".into(),
                description: "기본 10스텝(48kHz 스튜디오 음질). 6~8은 고속 생성, 14~20은 미세 호흡·질감 강화에 유리합니다.".into(),
                min: 4.0,
                max: 24.0,
                step: 1.0,
                default_value: 10.0,
                is_integer: true,
            }],
            default_expert_params: def,
            supports_freeform_instruct: false,
            supports_wav_cloning: true,
        }
    } else if backend.contains("cosyvoice3") {
        let def = TtsExpertParams {
            temperature: Some(0.8),
            ..Default::default()
        };
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 24_000,
            license_label: "Apache-2.0".into(),
            non_commercial_notice: None,
            voice_mode: "baked_or_clone".into(),
            presets,
            omnivoice_vocab: None,
            expert_knobs: vec![TtsExpertKnobSpec {
                key: "temperature".into(),
                label: "RAS 샘플링 온도 (Temperature)".into(),
                description: "기본 0.8 (CosyVoice 3 권장값). 0.2 미만은 무음 루프 위험이 있어 차단되며, 0.6~0.9 구간이 가장 자연스럽습니다.".into(),
                min: 0.25,
                max: 1.3,
                step: 0.05,
                default_value: 0.8,
                is_integer: false,
            }],
            default_expert_params: def,
            supports_freeform_instruct: false,
            supports_wav_cloning: true,
        }
    } else if backend.contains("chatterbox") {
        let def = TtsExpertParams {
            exaggeration: Some(0.5),
            cfg_scale: Some(0.5),
            temperature: Some(0.8),
            num_steps: Some(10),
            top_p: Some(0.95),
            repetition_penalty: Some(1.2),
            target_duration_s: None,
        };
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 24_000,
            license_label: "MIT".into(),
            non_commercial_notice: None,
            voice_mode: "expressive_zero_shot".into(),
            presets,
            omnivoice_vocab: None,
            expert_knobs: vec![
                TtsExpertKnobSpec {
                    key: "exaggeration".into(),
                    label: "감정 표현 강도 (Exaggeration)".into(),
                    description: "기본 0.5. 0.2~0.4는 차분한 다큐/해설, 0.7~1.3은 드라마틱한 소설 대사 연기에 적합합니다.".into(),
                    min: 0.0,
                    max: 2.0,
                    step: 0.05,
                    default_value: 0.5,
                    is_integer: false,
                },
                TtsExpertKnobSpec {
                    key: "cfg_scale".into(),
                    label: "억양 가이던스 (CFG Weight)".into(),
                    description: "기본 0.5. 낮추면 호흡이 여유롭고 차분해지며, 다국어 전환 시 억양 간섭을 줄입니다.".into(),
                    min: 0.0,
                    max: 1.0,
                    step: 0.05,
                    default_value: 0.5,
                    is_integer: false,
                },
                TtsExpertKnobSpec {
                    key: "temperature".into(),
                    label: "표현 다양성 (Temperature)".into(),
                    description: "기본 0.8. 문장 억양의 변화 폭을 조절합니다.".into(),
                    min: 0.2,
                    max: 1.3,
                    step: 0.05,
                    default_value: 0.8,
                    is_integer: false,
                },
                TtsExpertKnobSpec {
                    key: "num_steps".into(),
                    label: "S3Gen CFM 스텝 수".into(),
                    description: "기본 10스텝. 높이면 음질이 섬세해지지만 생성 시간이 늘어납니다.".into(),
                    min: 4.0,
                    max: 20.0,
                    step: 1.0,
                    default_value: 10.0,
                    is_integer: true,
                },
                TtsExpertKnobSpec {
                    key: "top_p".into(),
                    label: "누적 확률 컷오프 (Top-P)".into(),
                    description: "기본 0.95. 낮추면 발음 일탈을 억제합니다.".into(),
                    min: 0.5,
                    max: 1.0,
                    step: 0.05,
                    default_value: 0.95,
                    is_integer: false,
                },
                TtsExpertKnobSpec {
                    key: "repetition_penalty".into(),
                    label: "반복 억제 페널티".into(),
                    description: "기본 1.2. 긴 문장에서 말더듬이나 음절 반복을 방지합니다.".into(),
                    min: 1.0,
                    max: 2.0,
                    step: 0.05,
                    default_value: 1.2,
                    is_integer: false,
                },
            ],
            default_expert_params: def,
            supports_freeform_instruct: false,
            supports_wav_cloning: false,
        }
    } else if backend.contains("omnivoice") {
        let def = TtsExpertParams {
            num_steps: Some(24),
            target_duration_s: Some(0.0),
            ..Default::default()
        };
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 24_000,
            license_label: "CC-BY-NC + Boson (비상업)".into(),
            non_commercial_notice: Some(
                "OmniVoice 가중치는 CC-BY-NC(개인·비상업 용도) 및 Boson 토크나이저 약관이 적용됩니다. 상업용 오디오북에는 Supertonic 3 · Qwen3-TTS · VoxCPM2 · CosyVoice 3 · Chatterbox를 사용하세요.".into(),
            ),
            voice_mode: "omnivoice_design".into(),
            presets,
            omnivoice_vocab: Some(omnivoice_instruct_schema()),
            expert_knobs: vec![
                TtsExpertKnobSpec {
                    key: "num_steps".into(),
                    label: "마스크 디퓨전 스텝 수".into(),
                    description: "기본 24스텝(속도·품질 균형). 16스텝은 빠른 미리듣기, 32스텝은 원본 기준 최고 품질입니다.".into(),
                    min: 8.0,
                    max: 48.0,
                    step: 2.0,
                    default_value: 24.0,
                    is_integer: true,
                },
                TtsExpertKnobSpec {
                    key: "target_duration_s".into(),
                    label: "목표 발화 길이 강제 (초 · 0=자동)".into(),
                    description: "0이면 문장 길이에 맞춰 자동 추정합니다. 0보다 큰 초를 넣으면 지정한 길이에 딱 맞춰 생성합니다.".into(),
                    min: 0.0,
                    max: 30.0,
                    step: 0.5,
                    default_value: 0.0,
                    is_integer: false,
                },
            ],
            default_expert_params: def,
            supports_freeform_instruct: false,
            supports_wav_cloning: true,
        }
    } else if backend.contains("kokoro") {
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 24_000,
            license_label: "Apache-2.0".into(),
            non_commercial_notice: None,
            voice_mode: "presets".into(),
            presets,
            omnivoice_vocab: None,
            expert_knobs: vec![],
            default_expert_params: TtsExpertParams::default(),
            supports_freeform_instruct: false,
            supports_wav_cloning: false,
        }
    } else {
        // qwen3-tts 0.6B Base (목소리 복제)
        let def = TtsExpertParams {
            temperature: Some(0.7),
            ..Default::default()
        };
        TtsModelProfile {
            model_id: model_id.into(),
            backend: backend.into(),
            native_sample_rate: 24_000,
            license_label: "Apache-2.0".into(),
            non_commercial_notice: None,
            voice_mode: "clone_base".into(),
            presets,
            omnivoice_vocab: None,
            expert_knobs: vec![TtsExpertKnobSpec {
                key: "temperature".into(),
                label: "복제 일관성 ↔ 억양 풍부함 (Temperature)".into(),
                description: "기본 0.7. 낮추면 참조 WAV 음색을 더 단단히 고정하고, 높이면 억양이 풍부해집니다.".into(),
                min: 0.2,
                max: 1.2,
                step: 0.05,
                default_value: 0.7,
                is_integer: false,
            }],
            default_expert_params: def,
            supports_freeform_instruct: false,
            supports_wav_cloning: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omnivoice_instruct_sanitizer_keeps_valid_and_drops_conflicts() {
        assert_eq!(
            sanitize_omnivoice_instruct("Female, Young Adult, Low Pitch, invalid gibberish"),
            Some("female, young adult, low pitch".into())
        );
        // 같은 그룹(성별) 중복은 첫 번째만 유지
        assert_eq!(
            sanitize_omnivoice_instruct("male, female, elderly"),
            Some("male, elderly".into())
        );
        // 영어 억양 + 중국어 방언 충돌 방지
        assert_eq!(
            sanitize_omnivoice_instruct("british accent, 四川话"),
            Some("british accent".into())
        );
        // 완전히 무효한 자유 텍스트는 None 반환 (HTTP 400 차단)
        assert_eq!(
            sanitize_omnivoice_instruct("Warm calm 30s Korean narrator"),
            None
        );
    }

    #[test]
    fn model_profiles_expose_architecture_specific_expert_knobs() {
        let cb = profile_for_tts_model("chatterbox_v3_q8", "crispasr_chatterbox");
        assert!(cb.expert_knobs.iter().any(|k| k.key == "exaggeration"));
        assert!(cb.expert_knobs.iter().any(|k| k.key == "cfg_scale"));

        let ov = profile_for_tts_model("omnivoice_q8", "crispasr_omnivoice");
        assert!(ov.omnivoice_vocab.is_some());
        assert!(ov.non_commercial_notice.is_some());
        assert!(ov.expert_knobs.iter().any(|k| k.key == "num_steps"));

        let cv3 = profile_for_tts_model("cosyvoice3_rl_q4k", "crispasr_cosyvoice3_rl");
        assert_eq!(cv3.presets.len(), 8);
        assert_eq!(cv3.presets[0].id, "fleurs-ko");

        let vox = profile_for_tts_model("voxcpm2_q4k", "crispasr_voxcpm2");
        assert_eq!(vox.native_sample_rate, 48_000);
        assert!(vox.supports_wav_cloning);
    }
}
