use ab_core::db::{get_setting, DbHandle};
use ab_core::system_guards::default_safe_data_root;
use ab_core::types::{
    ComputeDevicePolicy, CpuNoiseMode, ModelManifest, SystemProfile,
};
use anyhow::Result;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;
use tokio_util::sync::CancellationToken;

pub const DEFAULT_MANIFEST_JSON: &str = include_str!("../../config/models_manifest.json");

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
        })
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

    /// 격리된 엔진 디렉터리에서 실행 파일 탐색 (사용자 GPU 가속팩 우선 → 앱 번들 CPU 기본)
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
        // 개발 환경 fallback (src-tauri/resources/engines/...)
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

    pub fn resolve_ort_runtime_dir(&self) -> PathBuf {
        let bundled = self.resource_dir.join("engines").join("ort");
        if bundled.exists() {
            return bundled;
        }
        self.current_data_root().join("engines").join("ort")
    }
}
