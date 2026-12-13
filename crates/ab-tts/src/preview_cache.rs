use crate::model_profiles::{sanitize_omnivoice_instruct, TtsExpertParams};
use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const MAX_CACHED_VOICE_PREVIEWS: usize = 120;

#[derive(Debug, Clone)]
pub struct PreviewCacheKeyInput<'a> {
    pub model_id: &'a str,
    pub backend: &'a str,
    pub lang: &'a str,
    pub speed_rate: f32,
    pub text: &'a str,
    pub preset_slot: Option<&'a str>,
    pub voice_prompt: Option<&'a str>,
    pub seed: i64,
    pub ref_wav_path: Option<&'a Path>,
    pub ref_text: Option<&'a str>,
    pub expert: Option<&'a TtsExpertParams>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedVoicePreviewEntry {
    pub cache_key: String,
    pub model_id: String,
    pub backend: String,
    pub preset_slot: Option<String>,
    pub voice_prompt: Option<String>,
    pub lang: String,
    pub speed_rate: f32,
    pub text: String,
    pub seed: i64,
    pub ref_wav_name: Option<String>,
    pub engine_used: String,
    pub active_device: String,
    pub wav_path: String,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub created_at: String,
    pub last_played_at: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PreviewCacheIndex {
    version: u32,
    entries: Vec<CachedVoicePreviewEntry>,
}

fn ref_wav_fingerprint(path: Option<&Path>) -> String {
    let Some(p) = path else {
        return "__default_voice_pack__".to_string();
    };
    let meta = std::fs::metadata(p).ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}|{}|{}", p.to_string_lossy(), len, mtime)
}

fn round_opt_f32(v: Option<f32>) -> Option<i32> {
    v.map(|x| (x * 100.0).round() as i32)
}

/// 모델 특성에 맞춰 불필요한 파라미터(예: Supertonic의 무관한 프롬프트·시드)를 정규화해
/// 결정론적 미리듣기 캐시 키를 생성합니다.
pub fn compute_preview_cache_key(input: &PreviewCacheKeyInput<'_>) -> String {
    let backend = input.backend.trim().to_lowercase();
    let is_voice_design = backend.contains("voicedesign");
    let is_custom_voice = backend.contains("customvoice");
    let is_preset_only = backend.contains("supertonic") || backend.contains("kokoro");
    let is_cosyvoice3 = backend.contains("cosyvoice3");
    let is_voxcpm2 = backend.contains("voxcpm2");
    let is_omnivoice = backend.contains("omnivoice");
    let is_chatterbox = backend.contains("chatterbox");
    let is_clone_base = backend == "qwen3-tts";

    let norm_lang = if input.lang.trim().is_empty() || input.lang.eq_ignore_ascii_case("original") {
        "ko".to_string()
    } else {
        input.lang.trim().to_lowercase()
    };
    let speed_q = (input.speed_rate.clamp(0.5, 2.0) * 100.0).round() as i32;
    let norm_text = input.text.trim();

    let norm_preset = if is_preset_only || is_custom_voice || is_cosyvoice3 {
        let raw = input.preset_slot.unwrap_or("").trim();
        if backend.contains("supertonic") {
            raw.to_uppercase()
        } else {
            raw.to_lowercase()
        }
    } else {
        String::new()
    };

    // Supertonic/Kokoro/VoxCPM2/CosyVoice3/Chatterbox는 voice_prompt를 무시하므로 제외, OmniVoice는 공식 어휘로 정규화
    let norm_prompt = if is_voice_design || is_custom_voice {
        input.voice_prompt.unwrap_or("").trim().to_string()
    } else if is_omnivoice {
        sanitize_omnivoice_instruct(input.voice_prompt.unwrap_or("")).unwrap_or_default()
    } else {
        String::new()
    };

    // 음색이 시드에 따라 크게 바뀌는 창조/제로샷 모델은 seed 포함, 고정 프리셋/복제 모델은 0으로 정규화
    let norm_seed = if is_voice_design || is_omnivoice || is_chatterbox || (is_voxcpm2 && input.ref_wav_path.is_none()) {
        input.seed
    } else {
        0
    };

    let norm_ref = if is_clone_base || is_voxcpm2 || is_omnivoice || (is_cosyvoice3 && input.ref_wav_path.is_some()) {
        format!(
            "{}|{}",
            ref_wav_fingerprint(input.ref_wav_path),
            input.ref_text.unwrap_or("").trim()
        )
    } else {
        String::new()
    };

    // 전문가 파라미터는 실제로 이 백엔드가 해석하고 기본값과 다를 때만 키에 반영
    let exp = input.expert.cloned().unwrap_or_default();
    let expert_tag = if backend.contains("supertonic") {
        serde_json::json!({ "steps": exp.num_steps.filter(|&s| s != 5) })
    } else if is_voxcpm2 {
        serde_json::json!({ "steps": exp.num_steps.filter(|&s| s != 10) })
    } else if is_omnivoice {
        serde_json::json!({
            "steps": exp.num_steps.filter(|&s| s != 24),
            "dur": round_opt_f32(exp.target_duration_s.filter(|&d| d > 0.05))
        })
    } else if is_chatterbox {
        serde_json::json!({
            "exag": round_opt_f32(exp.exaggeration.filter(|&v| (v - 0.5).abs() > 0.01)),
            "cfg": round_opt_f32(exp.cfg_scale.filter(|&v| (v - 0.5).abs() > 0.01)),
            "temp": round_opt_f32(exp.temperature.filter(|&v| (v - 0.8).abs() > 0.01)),
            "steps": exp.num_steps.filter(|&s| s != 10),
            "top_p": round_opt_f32(exp.top_p.filter(|&v| (v - 0.95).abs() > 0.01)),
            "rep": round_opt_f32(exp.repetition_penalty.filter(|&v| (v - 1.2).abs() > 0.01)),
        })
    } else if is_cosyvoice3 {
        serde_json::json!({
            "temp": round_opt_f32(exp.temperature.filter(|&v| (v - 0.8).abs() > 0.01))
        })
    } else if is_voice_design || is_custom_voice || is_clone_base {
        serde_json::json!({
            "temp": round_opt_f32(exp.temperature.filter(|&v| (v - 0.7).abs() > 0.01))
        })
    } else {
        serde_json::json!({})
    };

    let canonical = serde_json::json!({
        "v": 2,
        "model_id": input.model_id.trim(),
        "backend": backend,
        "lang": norm_lang,
        "speed_q": speed_q,
        "text": norm_text,
        "preset": norm_preset,
        "prompt": norm_prompt,
        "seed": norm_seed,
        "ref": norm_ref,
        "expert": expert_tag,
    });

    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string().as_bytes());
    let digest = hex::encode(hasher.finalize());
    let safe_model: String = input
        .model_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    format!("{}_{}", safe_model, &digest[..24])
}

/// 디스크 영구 목소리 미리듣기 캐시 저장소 (`<DataRoot>/previews/cache/`)
pub struct VoicePreviewCacheStore {
    cache_dir: PathBuf,
    index_path: PathBuf,
}

impl VoicePreviewCacheStore {
    pub fn open(previews_root: &Path) -> Result<Self> {
        let cache_dir = previews_root.join("cache");
        std::fs::create_dir_all(&cache_dir)?;
        let index_path = cache_dir.join("index.json");
        Ok(Self {
            cache_dir,
            index_path,
        })
    }

    pub fn wav_path_for_key(&self, cache_key: &str) -> PathBuf {
        self.cache_dir.join(format!("{}.wav", cache_key))
    }

    fn load_index(&self) -> PreviewCacheIndex {
        let Ok(raw) = std::fs::read_to_string(&self.index_path) else {
            return PreviewCacheIndex {
                version: 1,
                entries: Vec::new(),
            };
        };
        let mut idx: PreviewCacheIndex =
            serde_json::from_str(&raw).unwrap_or(PreviewCacheIndex {
                version: 1,
                entries: Vec::new(),
            });
        // 디스크에서 지워진 깨진 엔트리 자동 정리
        idx.entries.retain(|e| Path::new(&e.wav_path).exists());
        idx
    }

    fn save_index(&self, idx: &PreviewCacheIndex) -> Result<()> {
        let tmp = self.cache_dir.join("index.json.tmp");
        let bytes = serde_json::to_vec_pretty(idx)?;
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &self.index_path)?;
        Ok(())
    }

    pub fn get(&self, cache_key: &str) -> Option<CachedVoicePreviewEntry> {
        let mut idx = self.load_index();
        let pos = idx.entries.iter().position(|e| e.cache_key == cache_key)?;
        if !Path::new(&idx.entries[pos].wav_path).exists() {
            idx.entries.remove(pos);
            let _ = self.save_index(&idx);
            return None;
        }
        idx.entries[pos].last_played_at = Utc::now().to_rfc3339();
        let entry = idx.entries[pos].clone();
        let _ = self.save_index(&idx);
        Some(entry)
    }

    pub fn list(&self, model_id: Option<&str>) -> Vec<CachedVoicePreviewEntry> {
        let idx = self.load_index();
        let mut items: Vec<CachedVoicePreviewEntry> = match model_id {
            Some(mid) if !mid.trim().is_empty() => idx
                .entries
                .into_iter()
                .filter(|e| e.model_id == mid)
                .collect(),
            _ => idx.entries,
        };
        items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        items
    }

    pub fn upsert(&self, entry: CachedVoicePreviewEntry) -> Result<()> {
        let mut idx = self.load_index();
        idx.version = 1;
        idx.entries.retain(|e| e.cache_key != entry.cache_key);
        idx.entries.push(entry);

        // 최근 재생/생성 기준 최대 MAX_CACHED_VOICE_PREVIEWS건 유지
        if idx.entries.len() > MAX_CACHED_VOICE_PREVIEWS {
            idx.entries
                .sort_by(|a, b| b.last_played_at.cmp(&a.last_played_at));
            let dropped = idx.entries.split_off(MAX_CACHED_VOICE_PREVIEWS);
            for old in dropped {
                let _ = std::fs::remove_file(&old.wav_path);
            }
        }
        self.save_index(&idx)
    }

    pub fn clear(&self, model_id: Option<&str>) -> Result<u64> {
        let mut idx = self.load_index();
        let mut freed: u64 = 0;

        let filter_model = model_id.filter(|s| !s.trim().is_empty());
        let mut kept = Vec::new();
        for e in idx.entries.drain(..) {
            let should_remove = match filter_model {
                Some(mid) => e.model_id == mid,
                None => true,
            };
            if should_remove {
                if let Ok(meta) = std::fs::metadata(&e.wav_path) {
                    freed += meta.len();
                }
                let _ = std::fs::remove_file(&e.wav_path);
            } else {
                kept.push(e);
            }
        }
        idx.entries = kept;
        self.save_index(&idx)?;

        // 전체 삭제 시 이전 버전(v0.7.0)의 타임스탬프 임시 WAV도 함께 정리
        if filter_model.is_none() {
            if let Some(parent) = self.cache_dir.parent() {
                if let Ok(rd) = std::fs::read_dir(parent) {
                    for ent in rd.flatten() {
                        let p = ent.path();
                        if p.extension().and_then(|s| s.to_str()) == Some("wav") {
                            if let Ok(meta) = std::fs::metadata(&p) {
                                freed += meta.len();
                            }
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }
        }
        Ok(freed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supertonic_cache_key_ignores_unrelated_prompt_and_seed() {
        let k1 = compute_preview_cache_key(&PreviewCacheKeyInput {
            model_id: "supertonic3_onnx",
            backend: "supertonic",
            lang: "ko",
            speed_rate: 1.0,
            text: "안녕하세요 테스트입니다.",
            preset_slot: Some("f1"),
            voice_prompt: Some("Warm female"),
            seed: 42,
            ref_wav_path: None,
            ref_text: None,
            expert: None,
        });
        let def_exp = TtsExpertParams {
            num_steps: Some(5),
            ..Default::default()
        };
        let k2 = compute_preview_cache_key(&PreviewCacheKeyInput {
            model_id: "supertonic3_onnx",
            backend: "supertonic",
            lang: "KO",
            speed_rate: 1.0,
            text: "  안녕하세요 테스트입니다. ",
            preset_slot: Some("F1"),
            voice_prompt: Some("Completely different prompt"),
            seed: 99999,
            ref_wav_path: None,
            ref_text: None,
            expert: Some(&def_exp),
        });
        assert_eq!(k1, k2);

        let hi_steps = TtsExpertParams {
            num_steps: Some(10),
            ..Default::default()
        };
        let k_steps = compute_preview_cache_key(&PreviewCacheKeyInput {
            model_id: "supertonic3_onnx",
            backend: "supertonic",
            lang: "ko",
            speed_rate: 1.0,
            text: "안녕하세요 테스트입니다.",
            preset_slot: Some("F1"),
            voice_prompt: None,
            seed: 42,
            ref_wav_path: None,
            ref_text: None,
            expert: Some(&hi_steps),
        });
        assert_ne!(k1, k_steps);

        let k_f2 = compute_preview_cache_key(&PreviewCacheKeyInput {
            model_id: "supertonic3_onnx",
            backend: "supertonic",
            lang: "ko",
            speed_rate: 1.0,
            text: "안녕하세요 테스트입니다.",
            preset_slot: Some("F2"),
            voice_prompt: None,
            seed: 42,
            ref_wav_path: None,
            ref_text: None,
            expert: None,
        });
        assert_ne!(k1, k_f2);
    }

    #[test]
    fn voicedesign_cache_key_distinguishes_seed_and_prompt() {
        let base = PreviewCacheKeyInput {
            model_id: "qwen3_17b_anchor",
            backend: "qwen3-tts-1.7b-voicedesign",
            lang: "ko",
            speed_rate: 1.0,
            text: "안녕하세요",
            preset_slot: None,
            voice_prompt: Some("Warm 30s female"),
            seed: 1001,
            ref_wav_path: None,
            ref_text: None,
            expert: None,
        };
        let mut diff_seed = base.clone();
        diff_seed.seed = 2002;
        let mut diff_prompt = base.clone();
        diff_prompt.voice_prompt = Some("Deep 40s male");

        assert_ne!(
            compute_preview_cache_key(&base),
            compute_preview_cache_key(&diff_seed)
        );
        assert_ne!(
            compute_preview_cache_key(&base),
            compute_preview_cache_key(&diff_prompt)
        );
    }

    #[test]
    fn preview_cache_store_persists_lists_and_clears_by_model() {
        let dir = std::env::temp_dir().join(format!(
            "voxforge_preview_cache_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let store = VoicePreviewCacheStore::open(&dir).unwrap();
        let wav_a = store.wav_path_for_key("model_a_key1");
        let wav_b = store.wav_path_for_key("model_b_key1");
        std::fs::write(&wav_a, vec![0u8; 512]).unwrap();
        std::fs::write(&wav_b, vec![0u8; 1024]).unwrap();

        let now = Utc::now().to_rfc3339();
        store
            .upsert(CachedVoicePreviewEntry {
                cache_key: "model_a_key1".into(),
                model_id: "model_a".into(),
                backend: "supertonic".into(),
                preset_slot: Some("F1".into()),
                voice_prompt: None,
                lang: "ko".into(),
                speed_rate: 1.0,
                text: "테스트".into(),
                seed: 42,
                ref_wav_name: None,
                engine_used: "Supertonic 3 (CPU)".into(),
                active_device: "cpu".into(),
                wav_path: wav_a.to_string_lossy().to_string(),
                duration_ms: 3500,
                size_bytes: 512,
                created_at: now.clone(),
                last_played_at: now.clone(),
            })
            .unwrap();
        store
            .upsert(CachedVoicePreviewEntry {
                cache_key: "model_b_key1".into(),
                model_id: "model_b".into(),
                backend: "qwen3-tts-1.7b-customvoice".into(),
                preset_slot: Some("sohee".into()),
                voice_prompt: None,
                lang: "ko".into(),
                speed_rate: 1.0,
                text: "테스트".into(),
                seed: 42,
                ref_wav_name: None,
                engine_used: "Qwen3 CustomVoice (CPU)".into(),
                active_device: "cpu".into(),
                wav_path: wav_b.to_string_lossy().to_string(),
                duration_ms: 4200,
                size_bytes: 1024,
                created_at: now.clone(),
                last_played_at: now,
            })
            .unwrap();

        assert!(store.get("model_a_key1").is_some());
        assert_eq!(store.list(Some("model_a")).len(), 1);
        assert_eq!(store.list(None).len(), 2);

        let freed_a = store.clear(Some("model_a")).unwrap();
        assert_eq!(freed_a, 512);
        assert!(store.get("model_a_key1").is_none());
        assert_eq!(store.list(None).len(), 1);

        let freed_all = store.clear(None).unwrap();
        assert_eq!(freed_all, 1024);
        assert!(store.list(None).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
