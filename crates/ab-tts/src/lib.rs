pub mod model_profiles;
pub mod preview_cache;
pub use model_profiles::{
    omnivoice_instruct_schema, profile_for_tts_model, sanitize_omnivoice_instruct,
    OmniVoiceAttrChoice, OmniVoiceInstructSchema, TtsExpertKnobSpec, TtsExpertParams,
    TtsModelProfile,
};
pub use preview_cache::{
    compute_preview_cache_key, CachedVoicePreviewEntry, PreviewCacheKeyInput,
    VoicePreviewCacheStore, MAX_CACHED_VOICE_PREVIEWS,
};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoicePresetOption {
    pub id: String,
    pub label: String,
    pub gender: String,
    pub description: String,
}

/// 모델 백엔드별 내장 성우/음색 프리셋 목록 반환 (UI 선택기 · 목소리 테스트 공용)
pub fn presets_for_tts_backend(backend: &str) -> Vec<VoicePresetOption> {
    if backend.contains("supertonic") {
        vec![
            VoicePresetOption {
                id: "F1".into(),
                label: "F1 · 차분한 여성 (중저음 해설)".into(),
                gender: "Female".into(),
                description: "안정적이고 차분한 중저음 여성 톤 — 소설 해설·명상·안내 추천".into(),
            },
            VoicePresetOption {
                id: "F2".into(),
                label: "F2 · 밝고 경쾌한 여성 (청년)".into(),
                gender: "Female".into(),
                description: "생기 있고 경쾌한 젊은 여성 톤 — 발랄한 캐릭터 대사 추천".into(),
            },
            VoicePresetOption {
                id: "F3".into(),
                label: "F3 · 또렷한 아나운서 여성".into(),
                gender: "Female".into(),
                description: "방송 아나운서처럼 명료한 발음 — 다큐·자막 나레이션 추천".into(),
            },
            VoicePresetOption {
                id: "F4".into(),
                label: "F4 · 당당하고 선명한 여성".into(),
                gender: "Female".into(),
                description: "표현력이 풍부하고 자신감 있는 톤 — 강한 여성 캐릭터·강의 추천".into(),
            },
            VoicePresetOption {
                id: "F5".into(),
                label: "F5 · 따뜻하고 부드러운 여성 (오디오북)".into(),
                gender: "Female".into(),
                description: "포근하고 감성적인 낭독 톤 — 장편 소설·동화 오디오북 강력 추천".into(),
            },
            VoicePresetOption {
                id: "M1".into(),
                label: "M1 · 활기차고 표준적인 남성".into(),
                gender: "Male".into(),
                description: "또렷하고 에너지 있는 표준 남성 톤 — 일반 나레이션·주인공 추천".into(),
            },
            VoicePresetOption {
                id: "M2".into(),
                label: "M2 · 깊고 중후한 남성 (저음)".into(),
                gender: "Male".into(),
                description: "묵직하고 진중한 저음 남성 톤 — 스릴러·다큐멘터리·중년 남성 추천".into(),
            },
            VoicePresetOption {
                id: "M3".into(),
                label: "M3 · 신뢰감 있는 세련된 남성".into(),
                gender: "Male".into(),
                description: "단정하고 권위 있는 프레젠테이션 톤 — 비문학·전문서·자막 해설 추천".into(),
            },
            VoicePresetOption {
                id: "M4".into(),
                label: "M4 · 부드럽고 친근한 젊은 남성".into(),
                gender: "Male".into(),
                description: "온화하고 편안한 청년 남성 톤 — 로맨스·일상물·친근한 해설 추천".into(),
            },
            VoicePresetOption {
                id: "M5".into(),
                label: "M5 · 따뜻하고 감성적인 남성 (오디오북)".into(),
                gender: "Male".into(),
                description: "차분히 이야기를 들려주는 스토리텔링 톤 — 장편 오디오북·감성 낭독 추천".into(),
            },
        ]
    } else if backend.contains("customvoice") {
        vec![
            VoicePresetOption {
                id: "sohee".into(),
                label: "Sohee · 한국어 네이티브 여성 ★".into(),
                gender: "Female".into(),
                description: "따뜻하고 표현력 풍부한 한국어 네이티브 여성 성우 (다국어 지원)".into(),
            },
            VoicePresetOption {
                id: "serena".into(),
                label: "Serena · 따뜻하고 부드러운 여성".into(),
                gender: "Female".into(),
                description: "온화하고 차분한 여성 음색 (한·영·일·중 다국어 지원)".into(),
            },
            VoicePresetOption {
                id: "vivian".into(),
                label: "Vivian · 밝고 또렷한 젊은 여성".into(),
                gender: "Female".into(),
                description: "선명하고 개성 있는 젊은 여성 음색".into(),
            },
            VoicePresetOption {
                id: "ono_anna".into(),
                label: "Ono Anna · 발랄하고 섬세한 여성".into(),
                gender: "Female".into(),
                description: "경쾌하고 맑은 음색 (일본어 네이티브 · 다국어 지원)".into(),
            },
            VoicePresetOption {
                id: "ryan".into(),
                label: "Ryan · 리드미컬한 남성 성우".into(),
                gender: "Male".into(),
                description: "안정적이고 힘 있는 남성 음색 (영어 네이티브 · 다국어 지원)".into(),
            },
            VoicePresetOption {
                id: "aiden".into(),
                label: "Aiden · 밝고 친근한 젊은 남성".into(),
                gender: "Male".into(),
                description: "맑고 부드러운 청년 남성 음색".into(),
            },
            VoicePresetOption {
                id: "uncle_fu".into(),
                label: "Uncle Fu · 깊고 중후한 장년 남성".into(),
                gender: "Male".into(),
                description: "낮고 묵직한 중년·장년 남성 음색".into(),
            },
            VoicePresetOption {
                id: "dylan".into(),
                label: "Dylan · 맑고 편안한 청년 남성".into(),
                gender: "Male".into(),
                description: "자연스러운 젊은 남성 음색".into(),
            },
            VoicePresetOption {
                id: "eric".into(),
                label: "Eric · 개성 있고 활기찬 남성".into(),
                gender: "Male".into(),
                description: "생동감 있는 중저음 남성 음색".into(),
            },
        ]
    } else if backend.contains("cosyvoice3") {
        vec![
            VoicePresetOption {
                id: "fleurs-ko".into(),
                label: "FLEURS-KO · 한국어 내장 성우 ★".into(),
                gender: "Neutral".into(),
                description: "CosyVoice 3 기본 한국어 내장 성우 (24kHz · 다국어 교차 낭독 지원)".into(),
            },
            VoicePresetOption {
                id: "fleurs-en".into(),
                label: "FLEURS-EN · 영어 내장 성우".into(),
                gender: "Neutral".into(),
                description: "영어 표준 음색 (다국어 낭독 지원)".into(),
            },
            VoicePresetOption {
                id: "fleurs-ja".into(),
                label: "FLEURS-JA · 일본어 내장 성우".into(),
                gender: "Neutral".into(),
                description: "일본어 표준 음색 (다국어 낭독 지원)".into(),
            },
            VoicePresetOption {
                id: "fleurs-zh".into(),
                label: "FLEURS-ZH · 중국어 내장 성우".into(),
                gender: "Neutral".into(),
                description: "중국어 표준 음색".into(),
            },
            VoicePresetOption {
                id: "zero_shot".into(),
                label: "Zero-Shot · 공식 기본 성우".into(),
                gender: "Female".into(),
                description: "FunAudioLLM CosyVoice 3 기본 제로샷 레퍼런스 성우".into(),
            },
            VoicePresetOption {
                id: "fleurs-de".into(),
                label: "FLEURS-DE · 독일어 내장 성우".into(),
                gender: "Neutral".into(),
                description: "독일어 표준 음색".into(),
            },
            VoicePresetOption {
                id: "fleurs-fr".into(),
                label: "FLEURS-FR · 프랑스어 내장 성우".into(),
                gender: "Neutral".into(),
                description: "프랑스어 표준 음색".into(),
            },
            VoicePresetOption {
                id: "fleurs-es".into(),
                label: "FLEURS-ES · 스페인어 내장 성우".into(),
                gender: "Neutral".into(),
                description: "스페인어 표준 음색".into(),
            },
        ]
    } else if backend.contains("kokoro") {
        vec![VoicePresetOption {
            id: "af_heart".into(),
            label: "Heart · 표준 영어 여성 (af_heart)".into(),
            gender: "Female".into(),
            description: "Kokoro 82M 기본 영어 여성 성우".into(),
        }]
    } else {
        vec![]
    }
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
    pub expert: TtsExpertParams,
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

        let deadline = Instant::now() + Duration::from_secs(150);
        let health_url = format!("{}/health", base_url);
        loop {
            if !child.is_alive() {
                let code = child.exit_code();
                let hint = match code {
                    Some(0xC000_0135) => " (필수 런타임 DLL 누락 — GPU 팩 대신 CPU 모드로 전환하거나 VC++ 재배포 패키지 확인 필요)",
                    Some(0xC000_001D) => " (구형 CPU AVX2 미지원 — [모델 허브]에서 Legacy CPU 호환팩 설치 필요)",
                    _ => "",
                };
                bail!(
                    "CrispASR TTS 서버({})가 모델 로딩 중 조기 종료되었습니다 (종료 코드: {:?}, 모델: {}){}",
                    cfg.backend,
                    code,
                    cfg.model_path.display(),
                    hint
                );
            }
            if let Ok(resp) = http.get(&health_url).send().await {
                if resp.status().is_success() {
                    break;
                }
            }
            if Instant::now() >= deadline {
                bail!("CrispASR TTS 서버({}) /health 준비 시간 초과 (150초)", cfg.backend);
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

    pub fn is_alive(&mut self) -> bool {
        self.child.is_alive()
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
                .timeout(Duration::from_secs(240))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        }
    }
}

fn is_valid_supertonic_preset(v: &str) -> bool {
    matches!(
        v,
        "F1" | "F2" | "F3" | "F4" | "F5" | "M1" | "M2" | "M3" | "M4" | "M5"
    )
}

fn is_valid_qwen3_customvoice_speaker(v: &str) -> bool {
    matches!(
        v.to_lowercase().as_str(),
        "sohee"
            | "serena"
            | "vivian"
            | "ono_anna"
            | "ryan"
            | "aiden"
            | "uncle_fu"
            | "dylan"
            | "eric"
    )
}

fn default_qwen3_customvoice_for_lang(lang: &str) -> &'static str {
    match lang.trim().to_lowercase().as_str() {
        "ko" => "sohee",
        "ja" => "ono_anna",
        "zh" => "vivian",
        _ => "ryan",
    }
}

fn is_valid_cosyvoice3_voice(v: &str) -> bool {
    matches!(
        v.to_lowercase().as_str(),
        "fleurs-ko"
            | "fleurs-en"
            | "fleurs-ja"
            | "fleurs-zh"
            | "fleurs-de"
            | "fleurs-fr"
            | "fleurs-es"
            | "zero_shot"
    )
}

fn default_cosyvoice3_voice_for_lang(lang: &str) -> &'static str {
    match lang.trim().to_lowercase().as_str() {
        "ko" => "fleurs-ko",
        "ja" => "fleurs-ja",
        "zh" => "fleurs-zh",
        "de" => "fleurs-de",
        "fr" => "fleurs-fr",
        "es" => "fleurs-es",
        _ => "fleurs-en",
    }
}

/// CrispASR v0.8.59 `/v1/audio/speech` 모델 백엔드별 JSON 페이로드 생성기
pub fn build_crispasr_speech_payload(backend: &str, req: &SynthRequest) -> serde_json::Value {
    let route = route_emotion_to_anchor(req.emotion);
    let speed = (req.speed_rate * route.speed_mult).clamp(0.5, 2.0);
    let base_temp = req.expert.temperature.unwrap_or(req.temperature);
    let temp = (base_temp + route.temp_delta).clamp(0.0, 1.3);
    let lang = if req.lang.trim().is_empty() || req.lang.eq_ignore_ascii_case("original") {
        "ko".to_string()
    } else {
        req.lang.trim().to_lowercase()
    };

    let mut payload = serde_json::json!({
        "model": backend,
        "input": req.text,
        "language": lang,
        "speed": speed,
        "seed": req.seed.unsigned_abs(),
        "response_format": "wav",
        "spoken_disclaimer": false,
        "marking_attestation": "Local audiobook production; operator provides AI disclosure in output metadata"
    });

    if backend == "supertonic" {
        let preset = req
            .preset_slot
            .as_deref()
            .map(str::trim)
            .filter(|s| is_valid_supertonic_preset(s))
            .unwrap_or("F1");
        payload["voice"] = serde_json::Value::String(preset.to_string());
        if let Some(steps) = req.expert.num_steps {
            payload["num_steps"] = serde_json::json!(steps.clamp(2, 16));
        }
    } else if backend.contains("voicedesign") {
        payload["temperature"] = serde_json::json!(temp.clamp(0.15, 1.2));
        let instr = req
            .voice_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Warm, clear, calm audiobook narrator voice with natural pacing");
        payload["instructions"] = serde_json::Value::String(instr.to_string());
    } else if backend.contains("customvoice") {
        payload["temperature"] = serde_json::json!(temp.clamp(0.15, 1.2));
        let spk = req
            .preset_slot
            .as_deref()
            .map(str::trim)
            .filter(|s| is_valid_qwen3_customvoice_speaker(s))
            .map(|s| s.to_lowercase())
            .unwrap_or_else(|| default_qwen3_customvoice_for_lang(&lang).to_string());
        payload["voice"] = serde_json::Value::String(spk);
        if let Some(instr) = req
            .voice_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            payload["instructions"] = serde_json::Value::String(instr.to_string());
        }
    } else if backend.contains("qwen3-tts") {
        payload["temperature"] = serde_json::json!(temp.clamp(0.15, 1.2));
        // CrispASR qwen3-tts Base는 --voice-dir 내부 파일 매칭 시 확장자 없는 bare stem을 요구함
        if let Some(anchor) = &req.anchor_wav_path {
            if let Some(stem) = anchor.file_stem().and_then(|s| s.to_str()) {
                payload["voice"] = serde_json::Value::String(stem.to_string());
                payload["consent_attestation"] =
                    serde_json::Value::String("Local user-created audiobook voice anchor".into());
            }
        }
        if let Some(rt) = &req.anchor_transcript {
            if !rt.trim().is_empty() {
                payload["ref_text"] = serde_json::Value::String(rt.clone());
            }
        }
    } else if backend.contains("voxcpm2") {
        // VoxCPM2: 48kHz tokenizer-free CFM — 참조 WAV가 있으면 복제, 없으면 제로샷
        let steps = req.expert.num_steps.unwrap_or(10).clamp(4, 24);
        payload["num_steps"] = serde_json::json!(steps);
        if let Some(anchor) = &req.anchor_wav_path {
            if let Some(stem) = anchor.file_stem().and_then(|s| s.to_str()) {
                payload["voice"] = serde_json::Value::String(stem.to_string());
                payload["consent_attestation"] =
                    serde_json::Value::String("Local user-created audiobook voice anchor".into());
            }
        }
    } else if backend.contains("cosyvoice3") {
        // CosyVoice 3: 0.0 greedy는 silent_tokens 루프 위험 → 최소 0.25 보장 (기본 0.8)
        let cv_temp = req.expert.temperature.unwrap_or(0.8).clamp(0.25, 1.3);
        payload["temperature"] = serde_json::json!(cv_temp);
        // CosyVoice 3 내장 보이스 뱅크(fleurs-ko 등)와 WAV 복제 모두 CrispASR v0.8.59의 consent_attestation 필수
        payload["consent_attestation"] =
            serde_json::Value::String("Local user-authorized audiobook voice reference".into());
        if let Some(anchor) = &req.anchor_wav_path {
            if let Some(stem) = anchor.file_stem().and_then(|s| s.to_str()) {
                payload["voice"] = serde_json::Value::String(stem.to_string());
            }
            if let Some(rt) = &req.anchor_transcript {
                if !rt.trim().is_empty() {
                    payload["ref_text"] = serde_json::Value::String(rt.clone());
                }
            }
        } else {
            let baked = req
                .preset_slot
                .as_deref()
                .map(str::trim)
                .filter(|s| is_valid_cosyvoice3_voice(s))
                .map(|s| s.to_lowercase())
                .unwrap_or_else(|| default_cosyvoice3_voice_for_lang(&lang).to_string());
            payload["voice"] = serde_json::Value::String(baked);
        }
    } else if backend.contains("chatterbox") {
        // Chatterbox Multilingual v3: 감정 과장(exaggeration)·CFG·샘플링 파라미터 풀 지원
        let cb_temp = req.expert.temperature.unwrap_or(0.8).clamp(0.2, 1.3);
        let exag = req.expert.exaggeration.unwrap_or(0.5).clamp(0.0, 2.0);
        let cfg = req.expert.cfg_scale.unwrap_or(0.5).clamp(0.0, 1.0);
        let steps = req.expert.num_steps.unwrap_or(10).clamp(4, 20);
        let top_p = req.expert.top_p.unwrap_or(0.95).clamp(0.5, 1.0);
        let rep = req.expert.repetition_penalty.unwrap_or(1.2).clamp(1.0, 2.0);
        payload["temperature"] = serde_json::json!(cb_temp);
        payload["exaggeration"] = serde_json::json!(exag);
        payload["cfg_scale"] = serde_json::json!(cfg);
        payload["num_steps"] = serde_json::json!(steps);
        payload["top_p"] = serde_json::json!(top_p);
        payload["repetition_penalty"] = serde_json::json!(rep);
    } else if backend.contains("omnivoice") {
        // OmniVoice: 공식 48개 폐쇄 어휘로 검증된 instructions만 전송(HTTP 400 차단) + num_steps + 선택적 duration
        let steps = req.expert.num_steps.unwrap_or(24).clamp(8, 48);
        payload["num_steps"] = serde_json::json!(steps);
        if let Some(dur) = req.expert.target_duration_s {
            if dur > 0.05 {
                payload["duration"] = serde_json::json!(dur.clamp(0.2, 60.0));
            }
        }
        if let Some(raw_prompt) = req.voice_prompt.as_deref() {
            if let Some(clean_instr) = sanitize_omnivoice_instruct(raw_prompt) {
                payload["instructions"] = serde_json::Value::String(clean_instr);
            }
        }
        if let Some(anchor) = &req.anchor_wav_path {
            if let Some(stem) = anchor.file_stem().and_then(|s| s.to_str()) {
                payload["voice"] = serde_json::Value::String(stem.to_string());
                payload["consent_attestation"] =
                    serde_json::Value::String("Local user-created audiobook voice anchor".into());
            }
            if let Some(rt) = &req.anchor_transcript {
                if !rt.trim().is_empty() {
                    payload["ref_text"] = serde_json::Value::String(rt.clone());
                }
            }
        }
    } else if backend.contains("kokoro") {
        if let Some(preset) = req
            .preset_slot
            .as_deref()
            .map(str::trim)
            .filter(|s| s.contains('_') && s.len() >= 4)
        {
            payload["voice"] = serde_json::Value::String(preset.to_string());
        }
    } else if let Some(preset) = &req.preset_slot {
        if !preset.trim().is_empty() {
            payload["voice"] = serde_json::Value::String(preset.trim().to_string());
        }
    }

    payload
}

#[async_trait]
impl TTSEngine for CrispAsrTtsEngine {
    fn engine_name(&self) -> &str {
        &self.backend
    }

    async fn synthesize(&self, req: &SynthRequest) -> Result<SynthAudio> {
        let payload = build_crispasr_speech_payload(&self.backend, req);

        let resp = self
            .http
            .post(format!("{}/v1/audio/speech", self.base_url))
            .bearer_auth(&self.bearer_token)
            .json(&payload)
            .send()
            .await
            .context("CrispASR TTS HTTP 호출 실패")?;

        let status = resp.status();
        if !status.is_success() {
            let err_body = resp.text().await.unwrap_or_default();
            bail!(
                "CrispASR TTS 합성 오류 ({} · HTTP {}): {}",
                self.backend,
                status.as_u16(),
                err_body.trim()
            );
        }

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

// 참고: Windows 기본 SAPI5 기계음 폴백은 사용자 요청에 따라 v0.7.0에서 완전히 제거되었습니다.
// 모든 음성 합성은 다운로드된 로컬 AI 목소리 모델(Supertonic 3, Qwen3-TTS, Kokoro 등)만 사용합니다.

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
                expert: TtsExpertParams::default(),
            })
            .await
            .unwrap();
        assert_eq!(audio.sample_rate, 24_000);
        assert_eq!(audio.samples.len(), 2400);
    }

    #[tokio::test]
    async fn qwen3_tts_base_sends_bare_stem_without_wav_extension() {
        let wav_bytes = encode_f32_to_wav_bytes(&vec![0.1f32; 1200], 24_000).unwrap();
        let wav_clone = wav_bytes.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                assert!(req_str.contains("\"voice\":\"narrator_neutral\""));
                assert!(!req_str.contains("narrator_neutral.wav"));
                assert!(req_str.contains("\"consent_attestation\""));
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
            "tok".into(),
            "qwen3-tts".into(),
        );
        let audio = eng
            .synthesize(&SynthRequest {
                text: "테스트 문장입니다.".into(),
                lang: "ko".into(),
                speaker_id: "narrator".into(),
                emotion: EmotionTag::Neutral,
                anchor_wav_path: Some(PathBuf::from("/tmp/voices/narrator_neutral.wav")),
                anchor_transcript: Some("기준 대사".into()),
                preset_slot: None,
                voice_prompt: None,
                seed: 7,
                temperature: 0.7,
                speed_rate: 1.0,
                expert: TtsExpertParams::default(),
            })
            .await
            .unwrap();
        assert_eq!(audio.samples.len(), 1200);
    }

    #[tokio::test]
    async fn voicedesign_always_supplies_non_empty_instructions() {
        let wav_bytes = encode_f32_to_wav_bytes(&vec![0.1f32; 1200], 24_000).unwrap();
        let wav_clone = wav_bytes.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                assert!(req_str.contains("\"instructions\":\"Warm, clear"));
                assert!(!req_str.contains("\"voice\":"));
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
            "tok".into(),
            "qwen3-tts-1.7b-voicedesign".into(),
        );
        let audio = eng
            .synthesize(&SynthRequest {
                text: "안녕하세요.".into(),
                lang: "ko".into(),
                speaker_id: "narrator".into(),
                emotion: EmotionTag::Neutral,
                anchor_wav_path: None,
                anchor_transcript: None,
                preset_slot: Some("M1".into()),
                voice_prompt: Some("   ".into()),
                seed: 9,
                temperature: 0.7,
                speed_rate: 1.0,
                expert: TtsExpertParams::default(),
            })
            .await
            .unwrap();
        assert_eq!(audio.samples.len(), 1200);
    }

    #[test]
    fn preset_catalog_and_latest_gguf_payloads_match_crispasr_contract() {
        assert_eq!(presets_for_tts_backend("supertonic").len(), 10);
        assert_eq!(presets_for_tts_backend("qwen3-tts-1.7b-customvoice").len(), 9);
        assert_eq!(presets_for_tts_backend("cosyvoice3-tts-rl").len(), 8);
        assert_eq!(presets_for_tts_backend("kokoro").len(), 1);

        let base_req = SynthRequest {
            text: "최신 네이티브 음성 테스트".into(),
            lang: "ko".into(),
            speaker_id: "narrator".into(),
            emotion: EmotionTag::Neutral,
            anchor_wav_path: None,
            anchor_transcript: None,
            preset_slot: None,
            voice_prompt: Some("female, young adult, invalid phrase".into()),
            seed: 42,
            temperature: 0.7,
            speed_rate: 1.0,
            expert: TtsExpertParams {
                num_steps: Some(16),
                temperature: Some(0.9),
                cfg_scale: Some(0.4),
                exaggeration: Some(1.1),
                top_p: Some(0.9),
                repetition_penalty: Some(1.3),
                target_duration_s: Some(4.5),
            },
        };

        let ov = build_crispasr_speech_payload("omnivoice", &base_req);
        assert_eq!(ov["instructions"], "female, young adult");
        assert_eq!(ov["num_steps"], 16);
        assert_eq!(ov["duration"], 4.5);

        let cv3 = build_crispasr_speech_payload("cosyvoice3-tts-rl", &base_req);
        assert_eq!(cv3["voice"], "fleurs-ko");
        assert!(cv3["consent_attestation"].as_str().unwrap().len() > 5);

        let cb = build_crispasr_speech_payload("chatterbox", &base_req);
        assert!((cb["exaggeration"].as_f64().unwrap() - 1.1).abs() < 1e-3);
        assert!((cb["cfg_scale"].as_f64().unwrap() - 0.4).abs() < 1e-3);
        assert_eq!(cb["num_steps"], 16);

        let vox = build_crispasr_speech_payload("voxcpm2-tts", &base_req);
        assert_eq!(vox["num_steps"], 16);
    }
}
