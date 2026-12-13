use ab_core::db::{get_setting, DbHandle};
use ab_core::system_guards::default_safe_data_root;
use ab_core::types::{
    ComputeDevicePolicy, CpuNoiseMode, ModelInstallState, ModelManifest, ModelRole, ModelSpec,
    SystemProfile,
};
use ab_tts::CrispAsrTtsServer;
use anyhow::Result;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

pub const DEFAULT_MANIFEST_JSON: &str = include_str!("../../config/models_manifest.json");

/// 모델 허브 목소리 테스트 · 3단계 성우 캐스팅용 상주 TTS 워밍업 서버
/// 같은 모델의 여러 성우(F1~M5 등)를 연속 생성할 때 모델 재로딩 시간을 제거합니다.
pub struct WarmPreviewTtsServer {
    pub model_id: String,
    pub backend: String,
    pub voice_dir: Option<PathBuf>,
    pub default_voice_file: Option<PathBuf>,
    pub threads: usize,
    pub try_gpu: bool,
    pub server: CrispAsrTtsServer,
    pub last_used: Instant,
}

impl WarmPreviewTtsServer {
    pub fn matches(
        &mut self,
        model_id: &str,
        backend: &str,
        voice_dir: Option<&PathBuf>,
        default_voice_file: Option<&PathBuf>,
        threads: usize,
        try_gpu: bool,
    ) -> bool {
        if !self.server.is_alive() {
            return false;
        }
        let needs_voice_dir = backend == "qwen3-tts"
            || backend.contains("voxcpm2")
            || backend.contains("cosyvoice3")
            || backend.contains("omnivoice");
        let voice_dir_match = if needs_voice_dir {
            self.voice_dir.as_ref() == voice_dir
                && self.default_voice_file.as_ref() == default_voice_file
        } else {
            true
        };
        self.model_id == model_id
            && self.backend == backend
            && self.threads == threads
            && self.try_gpu == try_gpu
            && voice_dir_match
    }
}

pub struct AppState {
    pub global_db: DbHandle,
    pub data_root: RwLock<PathBuf>,
    pub resource_dir: PathBuf,
    pub system_profile: RwLock<SystemProfile>,
    pub compute_policy: RwLock<ComputeDevicePolicy>,
    pub noise_mode: RwLock<CpuNoiseMode>,
    pub manifest: RwLock<ModelManifest>,
    pub is_busy: AtomicBool,
    pub pending_update_after_job: AtomicBool,
    pub build_cancel: tokio::sync::Mutex<Option<CancellationToken>>,
    pub active_downloads: tokio::sync::Mutex<HashMap<String, CancellationToken>>,
    pub download_states: RwLock<HashMap<String, ModelInstallState>>,
    pub preview_tts_server: tokio::sync::Mutex<Option<WarmPreviewTtsServer>>,
}

impl AppState {
    pub fn initialize(resource_dir: PathBuf) -> Result<Self> {
        let initial_root = default_safe_data_root();
        std::fs::create_dir_all(&initial_root)?;
        let global_db = DbHandle::open_global(&initial_root.join("global.sqlite"))?;

        let (saved_root, saved_policy, saved_noise) = {
            let conn = global_db.conn.blocking_lock();
            let root = get_setting(&conn, "data_root_dir")?
                .and_then(|j| serde_json::from_str::<String>(&j).ok())
                .map(PathBuf::from)
                .unwrap_or_else(|| initial_root.clone());
            let policy = get_setting(&conn, "compute_device_policy")?
                .and_then(|j| serde_json::from_str::<ComputeDevicePolicy>(&j).ok())
                .unwrap_or(ComputeDevicePolicy::Auto);
            let noise = get_setting(&conn, "cpu_noise_mode")?
                .and_then(|j| serde_json::from_str::<CpuNoiseMode>(&j).ok())
                .unwrap_or(CpuNoiseMode::Balanced);
            (root, policy, noise)
        };

        std::fs::create_dir_all(saved_root.join("models"))?;
        std::fs::create_dir_all(saved_root.join("workspaces"))?;
        std::fs::create_dir_all(saved_root.join("engines"))?;
        std::fs::create_dir_all(saved_root.join("outputs"))?;

        let profile = ab_profiler::run_system_profile(&saved_root);
        let manifest: ModelManifest = serde_json::from_str(DEFAULT_MANIFEST_JSON)?;

        Ok(Self {
            global_db,
            data_root: RwLock::new(saved_root),
            resource_dir,
            system_profile: RwLock::new(profile),
            compute_policy: RwLock::new(saved_policy),
            noise_mode: RwLock::new(saved_noise),
            manifest: RwLock::new(manifest),
            is_busy: AtomicBool::new(false),
            pending_update_after_job: AtomicBool::new(false),
            build_cancel: tokio::sync::Mutex::new(None),
            active_downloads: tokio::sync::Mutex::new(HashMap::new()),
            download_states: RwLock::new(HashMap::new()),
            preview_tts_server: tokio::sync::Mutex::new(None),
        })
    }

    /// 미리듣기 워밍업 서버를 즉시 종료해 RAM/VRAM을 확보합니다 (본 제작·LLM·벤치마크·모델 삭제 전 호출)
    pub async fn stop_preview_tts_server(&self) {
        let mut guard = self.preview_tts_server.lock().await;
        if let Some(warm) = guard.take() {
            tracing::info!(
                "미리듣기 워밍업 TTS 서버({}) 종료 및 메모리 반환",
                warm.model_id
            );
            drop(warm);
        }
    }

    /// 일정 시간 이상 사용하지 않은 미리듣기 워밍업 서버를 자동 정리합니다.
    pub async fn evict_idle_preview_tts_server(&self, max_idle: Duration) {
        let mut guard = self.preview_tts_server.lock().await;
        let should_evict = guard
            .as_mut()
            .map(|w| !w.server.is_alive() || w.last_used.elapsed() >= max_idle)
            .unwrap_or(false);
        if should_evict {
            if let Some(warm) = guard.take() {
                tracing::info!(
                    "유휴 미리듣기 워밍업 TTS 서버({}) 자동 정리 완료",
                    warm.model_id
                );
                drop(warm);
            }
        }
    }

    pub fn current_data_root(&self) -> PathBuf {
        self.data_root.read().unwrap().clone()
    }

    pub fn set_busy(&self, busy: bool) {
        self.is_busy.store(busy, Ordering::SeqCst);
    }

    pub fn is_busy(&self) -> bool {
        self.is_busy.load(Ordering::SeqCst)
    }

    pub fn effective_threads(&self) -> usize {
        let cores = self.system_profile.read().unwrap().physical_cores;
        let noise = *self.noise_mode.read().unwrap();
        ab_profiler::safe_threads_for_noise(cores, noise)
    }

    pub fn should_try_gpu(&self) -> bool {
        let profile = self.system_profile.read().unwrap().clone();
        let policy = *self.compute_policy.read().unwrap();
        if !profile.has_avx2 {
            return false;
        }
        match policy {
            ComputeDevicePolicy::CpuOnly => false,
            ComputeDevicePolicy::Cuda => profile.gpu.supports_cuda,
            ComputeDevicePolicy::Vulkan => profile.gpu.supports_vulkan,
            ComputeDevicePolicy::Auto => profile.gpu.supports_cuda || profile.gpu.supports_vulkan,
        }
    }

    /// 격리된 엔진 디렉터리에서 실행 파일 탐색 (사용자 GPU/Legacy 팩 우선 → 앱 번들 기본 → 개발 fallback)
    pub fn resolve_engine_binary(&self, engine_subdir: &str, binary_name: &str) -> Option<PathBuf> {
        let user_candidate = self
            .current_data_root()
            .join("engines")
            .join(engine_subdir)
            .join(binary_name);
        if user_candidate.exists() {
            return Some(user_candidate);
        }
        let bundled = self
            .resource_dir
            .join("engines")
            .join(engine_subdir)
            .join(binary_name);
        if bundled.exists() {
            return Some(bundled);
        }
        let dev_candidate = PathBuf::from("src-tauri/resources/engines")
            .join(engine_subdir)
            .join(binary_name);
        if dev_candidate.exists() {
            return Some(dev_candidate);
        }
        None
    }

    pub fn resolve_ffmpeg(&self) -> Option<PathBuf> {
        #[cfg(windows)]
        let name = "ffmpeg.exe";
        #[cfg(not(windows))]
        let name = "ffmpeg";
        self.resolve_engine_binary("ffmpeg", name)
    }

    /// PC 환경(CUDA/Vulkan/CPU)에 따른 llama-server (GPU 후보, CPU 기본) 경로 쌍 반환
    pub fn resolve_llama_binaries(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        #[cfg(windows)]
        let bin = "llama-server.exe";
        #[cfg(not(windows))]
        let bin = "llama-server";

        let profile = self.system_profile.read().unwrap().clone();
        let policy = *self.compute_policy.read().unwrap();
        let gpu_bin = match policy {
            ComputeDevicePolicy::CpuOnly => None,
            ComputeDevicePolicy::Cuda => self.resolve_engine_binary("llama-cuda", bin),
            ComputeDevicePolicy::Vulkan => self.resolve_engine_binary("llama-vulkan", bin),
            ComputeDevicePolicy::Auto => {
                if profile.gpu.supports_cuda {
                    self.resolve_engine_binary("llama-cuda", bin)
                        .or_else(|| self.resolve_engine_binary("llama-vulkan", bin))
                } else if profile.gpu.supports_vulkan {
                    self.resolve_engine_binary("llama-vulkan", bin)
                } else {
                    None
                }
            }
        };
        let cpu_bin = self.resolve_engine_binary("llama-cpu", bin);
        (gpu_bin, cpu_bin)
    }

    /// PC 환경(non-AVX2 Legacy / CUDA / Vulkan / CPU)에 따른 crispasr (GPU 후보, CPU 기본) 경로 쌍 반환
    pub fn resolve_crispasr_binaries(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        #[cfg(windows)]
        let bin = "crispasr.exe";
        #[cfg(not(windows))]
        let bin = "crispasr";

        let profile = self.system_profile.read().unwrap().clone();
        let policy = *self.compute_policy.read().unwrap();

        if !profile.has_avx2 {
            // non-AVX2 구형 CPU: 반드시 SSE2 legacy 빌드 우선 사용
            let legacy = self
                .resolve_engine_binary("crispasr-cpu-legacy", bin)
                .or_else(|| self.resolve_engine_binary("crispasr-cpu", bin));
            return (None, legacy);
        }

        let gpu_bin = match policy {
            ComputeDevicePolicy::CpuOnly => None,
            ComputeDevicePolicy::Cuda => self.resolve_engine_binary("crispasr-cuda", bin),
            ComputeDevicePolicy::Vulkan => self.resolve_engine_binary("crispasr-vulkan", bin),
            ComputeDevicePolicy::Auto => {
                if profile.gpu.supports_cuda {
                    self.resolve_engine_binary("crispasr-cuda", bin)
                        .or_else(|| self.resolve_engine_binary("crispasr-vulkan", bin))
                } else if profile.gpu.supports_vulkan {
                    self.resolve_engine_binary("crispasr-vulkan", bin)
                } else {
                    None
                }
            }
        };
        let cpu_bin = self.resolve_engine_binary("crispasr-cpu", bin);
        (gpu_bin, cpu_bin)
    }

    pub fn resolve_ort_runtime_dir(&self) -> PathBuf {
        let bundled = self.resource_dir.join("engines").join("ort");
        if bundled.exists() {
            return bundled;
        }
        let user = self.current_data_root().join("engines").join("ort");
        if user.exists() {
            return user;
        }
        PathBuf::from("src-tauri/resources/engines/ort")
    }

    pub fn find_model_spec(&self, model_id: &str) -> Option<ModelSpec> {
        self.manifest
            .read()
            .unwrap()
            .models
            .iter()
            .find(|m| m.model_id == model_id)
            .cloned()
    }

    pub fn is_model_files_installed(&self, spec: &ModelSpec) -> bool {
        if spec.is_builtin {
            return true;
        }
        if spec.files.is_empty() {
            return false;
        }
        let root = self.current_data_root().join("models");
        spec.files.iter().all(|f| root.join(&f.relative_path).exists())
    }

    pub fn resolve_model_file_by_role(&self, spec: &ModelSpec, role_tag: &str) -> Option<PathBuf> {
        let root = self.current_data_root().join("models");
        spec.files
            .iter()
            .find(|f| f.role_tag == role_tag)
            .map(|f| root.join(&f.relative_path))
            .filter(|p| p.exists())
    }

    pub fn resolve_primary_model_file(&self, spec: &ModelSpec) -> Option<PathBuf> {
        let root = self.current_data_root().join("models");
        let chosen = spec
            .files
            .iter()
            .find(|f| {
                matches!(
                    f.role_tag.as_str(),
                    "model_primary" | "talker" | "gguf" | "onnx"
                )
            })
            .or_else(|| spec.files.first());
        chosen.map(|f| root.join(&f.relative_path)).filter(|p| p.exists())
    }

    /// 지정된 역할(LLM/TTS/ASR/SpeakerGuard)에서 현재 선택(또는 설치)된 실모델 탐색
    /// TtsAnchor 요청 시 통합된 TtsMain 중 supports_voice_design=true(예: Qwen3-TTS 1.7B VoiceDesign) 모델을 우선 반환
    pub async fn resolve_installed_model_for_role(&self, role: ModelRole) -> Option<ModelSpec> {
        let models = self.manifest.read().unwrap().models.clone();

        if role == ModelRole::TtsAnchor {
            if let Some(vd) = models.iter().find(|m| {
                (m.role == ModelRole::TtsMain || m.role == ModelRole::TtsAnchor)
                    && m.supports_voice_design
                    && self.is_model_files_installed(m)
            }) {
                return Some(vd.clone());
            }
            return None;
        }

        let setting_key = match role {
            ModelRole::LlmAnalysis => "default_llm_id",
            ModelRole::TtsMain => "default_tts_id",
            ModelRole::TtsAnchor => "default_tts_id",
            ModelRole::AsrVerifier => "default_asr_id",
            ModelRole::SpeakerGuard => "default_speaker_guard_id",
            ModelRole::PdfVisionOcr => "default_pdf_ocr_id",
        };
        let saved_id = {
            let conn = self.global_db.conn.lock().await;
            get_setting(&conn, setting_key)
                .ok()
                .flatten()
                .and_then(|j| serde_json::from_str::<String>(&j).ok())
        };

        if let Some(id) = saved_id {
            if let Some(spec) = models.iter().find(|m| m.model_id == id && m.role == role) {
                if self.is_model_files_installed(spec) {
                    return Some(spec.clone());
                }
            }
        }
        // 사용자가 별도 선택하지 않았거나 미설치면 설치된 비-내장 모델 우선 반환
        models
            .into_iter()
            .find(|m| m.role == role && !m.is_builtin && self.is_model_files_installed(m))
    }

    /// 스캔 PDF 자동 전환 등에 사용할 설치된 비-내장 로컬 PDF Vision OCR(VLM) 모델 탐색
    pub async fn resolve_installed_pdf_vlm(&self) -> Option<ModelSpec> {
        let models = self.manifest.read().unwrap().models.clone();
        let saved_id = {
            let conn = self.global_db.conn.lock().await;
            get_setting(&conn, "default_pdf_ocr_id")
                .ok()
                .flatten()
                .and_then(|j| serde_json::from_str::<String>(&j).ok())
        };
        if let Some(id) = saved_id {
            if let Some(spec) = models.iter().find(|m| {
                m.model_id == id
                    && m.role == ModelRole::PdfVisionOcr
                    && !m.is_builtin
                    && self.is_model_files_installed(m)
            }) {
                return Some(spec.clone());
            }
        }
        models.into_iter().find(|m| {
            m.role == ModelRole::PdfVisionOcr
                && !m.is_builtin
                && self.is_model_files_installed(m)
        })
    }
}
