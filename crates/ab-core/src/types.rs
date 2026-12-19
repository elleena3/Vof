use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HardwareTier {
    TierS,
    TierA,
    TierB,
    TierC,
    TierD,
}

impl HardwareTier {
    pub fn label_ko(self) -> &'static str {
        match self {
            Self::TierS => "GPU 고성능 PC",
            Self::TierA => "CPU 대용량·NVMe PC",
            Self::TierB => "표준 균형 PC",
            Self::TierC => "저사양 CPU PC",
            Self::TierD => "초저사양·구형 PC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ComputeDevicePolicy {
    Auto,
    CpuOnly,
    Vulkan,
    Cuda,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActiveComputeDevice {
    Cpu,
    Vulkan,
    Cuda,
    DirectMl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PipelineMode {
    StrictExclusive,
    SplitPipeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CpuNoiseMode {
    Quiet,
    Balanced,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BookMode {
    SingleNarrator,
    MultiSpeakerDrama,
    ScriptDrama,
    SubtitleNarration,
}

impl BookMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SingleNarrator => "SingleNarrator",
            Self::MultiSpeakerDrama => "MultiSpeakerDrama",
            Self::ScriptDrama => "ScriptDrama",
            Self::SubtitleNarration => "SubtitleNarration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MathVerbosity {
    Precision,
    Natural,
    Summary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmotionTag {
    Neutral,
    Soft,
    Intense,
    Joyful,
    Tense,
}

impl EmotionTag {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Neutral => "Neutral",
            Self::Soft => "Soft",
            Self::Intense => "Intense",
            Self::Joyful => "Joyful",
            Self::Tense => "Tense",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "soft" | "whisper" | "calm" | "sad" => Self::Soft,
            "intense" | "angry" | "shout" | "excited" => Self::Intense,
            "joyful" | "happy" | "cheerful" => Self::Joyful,
            "tense" | "anxious" | "fear" | "urgent" => Self::Tense,
            _ => Self::Neutral,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChunkStatus {
    Pending,
    AmbiguousSpeaker,
    Synthesized,
    Passed,
    Warning,
    RetryScheduled,
    NeedsManualFix,
}

impl ChunkStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::AmbiguousSpeaker => "AmbiguousSpeaker",
            Self::Synthesized => "Synthesized",
            Self::Passed => "Passed",
            Self::Warning => "Warning",
            Self::RetryScheduled => "RetryScheduled",
            Self::NeedsManualFix => "NeedsManualFix",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "AmbiguousSpeaker" => Self::AmbiguousSpeaker,
            "Synthesized" => Self::Synthesized,
            "Passed" => Self::Passed,
            "Warning" => Self::Warning,
            "RetryScheduled" => Self::RetryScheduled,
            "NeedsManualFix" => Self::NeedsManualFix,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelRole {
    LlmAnalysis,
    TtsAnchor,
    TtsMain,
    AsrVerifier,
    SpeakerGuard,
    PdfVisionOcr,
}

impl ModelRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LlmAnalysis => "LlmAnalysis",
            Self::TtsAnchor => "TtsAnchor",
            Self::TtsMain => "TtsMain",
            Self::AsrVerifier => "AsrVerifier",
            Self::SpeakerGuard => "SpeakerGuard",
            Self::PdfVisionOcr => "PdfVisionOcr",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompatibilityLevel {
    Optimal,
    Caution,
    Incompatible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportMode {
    M4bAudiobook,
    Mp3Universal,
    WavPlusSrt,
    OfflineHtmlPackage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Other,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuInfo {
    pub vendor: GpuVendor,
    pub name: Option<String>,
    pub vram_gb: f64,
    pub supports_cuda: bool,
    pub supports_vulkan: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveInfo {
    pub mount: String,
    pub free_gb: f64,
    pub is_ssd: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecommendedModels {
    pub llm_id: String,
    pub tts_id: String,
    pub asr_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemProfile {
    pub tier: HardwareTier,
    pub tier_label: String,
    pub physical_cores: usize,
    pub safe_inference_threads: usize,
    pub has_avx2: bool,
    pub has_avx512: bool,
    pub avx2_warning: bool,
    pub total_ram_gb: f64,
    pub available_ram_gb: f64,
    pub ram_bandwidth_gbps: f64,
    pub is_nvme: bool,
    pub nvme_iops: u64,
    pub gpu: GpuInfo,
    pub recommended_policy: ComputeDevicePolicy,
    pub active_device: ActiveComputeDevice,
    pub pipeline_mode: PipelineMode,
    pub gpu_accel_pack_available: bool,
    pub recommended_models: RecommendedModels,
    pub drives: Vec<DriveInfo>,
    pub recommended_data_root: String,
    pub hardware_fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadFileSpec {
    pub relative_path: String,
    #[serde(default)]
    pub role_tag: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub urls: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelScores {
    pub speed: u8,
    pub quality: u8,
    pub ram_burden: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelSpec {
    pub model_id: String,
    pub display_name: String,
    pub role: ModelRole,
    pub backend: String,
    #[serde(default)]
    pub supported_devices: Vec<String>,
    #[serde(default)]
    pub is_new: bool,
    #[serde(default)]
    pub is_builtin: bool,
    pub min_available_ram_gb: f64,
    pub min_vram_gb_for_gpu: Option<f64>,
    #[serde(default)]
    pub requires_nvme: bool,
    #[serde(default)]
    pub min_free_disk_gb: f64,
    #[serde(default)]
    pub requires_avx2: bool,
    #[serde(default)]
    pub default_ctx: u32,
    #[serde(default)]
    pub extra_args: Vec<String>,
    pub ple_relative_path: Option<String>,
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub supports_cloning: bool,
    #[serde(default)]
    pub supports_voice_design: bool,
    #[serde(default)]
    pub uncensored_verbatim: bool,
    #[serde(default)]
    pub supported_langs: Vec<String>,
    pub scores: ModelScores,
    #[serde(default)]
    pub tags: Vec<String>,
    pub short_guide: String,
    pub demo_audio_url: Option<String>,
    #[serde(default)]
    pub files: Vec<DownloadFileSpec>,
}

impl ModelSpec {
    pub fn total_download_size_gb(&self) -> f64 {
        let sum: u64 = self.files.iter().map(|f| f.size_bytes).sum();
        (sum as f64) / 1_000_000_000.0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelManifest {
    pub manifest_version: String,
    pub updated_at: String,
    pub models: Vec<ModelSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum ModelInstallState {
    NotInstalled,
    Downloading {
        downloaded_bytes: u64,
        total_bytes: u64,
        speed_mbps: f64,
        paused: bool,
    },
    VerifyingSha256,
    Installed {
        local_path: String,
        is_default: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCatalogItem {
    pub model_id: String,
    pub display_name: String,
    pub role: ModelRole,
    pub backend: String,
    pub supported_devices: Vec<String>,
    pub is_new: bool,
    pub is_custom: bool,
    pub download_size_gb: f64,
    pub min_available_ram_gb: f64,
    pub requires_nvme: bool,
    #[serde(default)]
    pub supports_cloning: bool,
    #[serde(default)]
    pub supports_voice_design: bool,
    #[serde(default)]
    pub uncensored_verbatim: bool,
    pub supported_langs: Vec<String>,
    pub scores: ModelScores,
    pub tags: Vec<String>,
    pub short_guide: String,
    pub demo_audio_url: Option<String>,
    pub compatibility: CompatibilityLevel,
    pub incompat_reason: Option<String>,
    pub install_state: ModelInstallState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppUpdateInfo {
    pub status: String, // "UpToDate" | "UpdateAvailable" | "Offline" | "LocalBuildUnconfigured" | "Error"
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
    pub pending_after_job: bool,
}

/// SemVer 비교 ("0.4.0" vs "v0.4.1" -> true)
pub fn is_version_newer(current: &str, candidate: &str) -> bool {
    let parse = |s: &str| -> (u64, u64, u64) {
        let core = s
            .trim()
            .trim_start_matches(['v', 'V'])
            .split(['-', '+'])
            .next()
            .unwrap_or("0");
        let mut parts = core.split('.');
        let major = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        (major, minor, patch)
    };
    parse(candidate) > parse(current)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub project_id: String,
    pub title: String,
    pub author: String,
    pub book_mode: String,
    pub workspace_dir: String,
    pub cover_path: Option<String>,
    pub current_step: i32,
    pub progress_ratio: f64,
    pub total_duration_ms: i64,
    pub last_output_path: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterDto {
    pub chapter_idx: i32,
    pub title: String,
    pub is_included: bool,
    pub source_filename: Option<String>,
    pub chunk_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterDto {
    pub canonical_id: String,
    pub display_name: String,
    pub aliases: Vec<String>,
    pub role_type: String,
    pub gender: String,
    pub age_band: String,
    pub color_hex: String,
    pub voice_prompt: String,
    pub anchor_wav_path: String,
    pub anchor_transcript: String,
    pub intense_anchor_path: Option<String>,
    pub soft_anchor_path: Option<String>,
    pub preset_fallback: Option<String>,
    pub fixed_seed: i64,
    pub is_locked: bool,
    pub line_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioChunkDto {
    pub chunk_id: String,
    pub chapter_idx: i32,
    pub seq_idx: i32,
    pub lang: String,
    pub speaker_id: String,
    pub speaker_name: String,
    pub speaker_color: String,
    pub speaker_confidence: f64,
    pub emotion: EmotionTag,
    pub is_monologue: bool,
    pub speed_rate: f64,
    pub pause_after_ms: i32,
    pub display_text: String,
    pub tts_input_text: String,
    pub verify_ref_text: String,
    pub status: ChunkStatus,
    pub last_cer: Option<f64>,
    pub last_speaker_sim: Option<f64>,
    pub last_reason: Option<String>,
    pub wav_path: Option<String>,
    pub prev_wav_path: Option<String>,
    pub actual_duration_ms: Option<i64>,
    #[serde(default)]
    pub sync_start_ms: Option<i64>,
    #[serde(default)]
    pub sync_end_ms: Option<i64>,
    #[serde(default)]
    pub take_count: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkTakeDto {
    pub take_id: String,
    pub chunk_id: String,
    pub take_index: i32,
    pub label: String,
    pub wav_path: String,
    pub duration_ms: i64,
    pub model_id: Option<String>,
    pub model_name: Option<String>,
    pub speaker_id: String,
    pub preset_slot: Option<String>,
    pub voice_prompt: Option<String>,
    pub tts_input_text: String,
    pub speed_rate: f64,
    pub pause_after_ms: i32,
    pub created_at: String,
    pub is_active: bool,
}

impl StudioChunkDto {
    /// 안전 일시정지·앱 재시작·업데이트 후 체크포인트 이어하기 가능 여부:
    /// 완료 상태(Passed/Warning/Synthesized)이고 실제 유효한 WAV(>44B 헤더)가 디스크에 존재해야 함.
    pub fn is_resumable_checkpoint(&self) -> bool {
        let status_ok = matches!(
            self.status,
            ChunkStatus::Passed | ChunkStatus::Warning | ChunkStatus::Synthesized
        );
        if !status_ok {
            return false;
        }
        let Some(ref p) = self.wav_path else {
            return false;
        };
        if p.trim().is_empty() {
            return false;
        }
        std::fs::metadata(p)
            .map(|m| m.is_file() && m.len() > 44)
            .unwrap_or(false)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalVoiceDto {
    pub voice_id: String,
    pub display_name: String,
    pub tags: Vec<String>,
    pub gender: String,
    pub age_band: String,
    pub voice_prompt: String,
    pub anchor_wav_path: String,
    pub anchor_transcript: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorCheck {
    pub id: String,
    pub title: String,
    pub status: String, // "Pass" | "Warn" | "Fail"
    pub summary: String,
    pub action_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
    pub models_bytes: u64,
    pub temp_wav_bytes: u64,
    pub output_bytes: u64,
    pub data_root_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum AppEvent {
    SystemHeartbeat {
        available_ram_gb: f64,
        battery_pct: Option<u8>,
        on_ac: bool,
    },
    UpdateAvailable {
        info: AppUpdateInfo,
    },
    UpdateDownloadProgress {
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    ModelDownloadProgress {
        model_id: String,
        downloaded_bytes: u64,
        total_bytes: u64,
        speed_mbps: f64,
        stage: String,
    },
    LlmPrefillHeartbeat {
        chapter_idx: i32,
        elapsed_sec: u64,
        phase: String,
    },
    PdfVisionProgress {
        model_id: String,
        current_page: usize,
        total_pages: usize,
        phase: String,
    },
    StageSwitched {
        stage: String,
        model_id: String,
    },
    ComputeFallbackToCpu {
        stage: String,
        reason: String,
    },
    ChunkProgress {
        completed: usize,
        total: usize,
        current_chunk_id: String,
        eta_sec: u64,
    },
    ChunkVerified {
        chunk_id: String,
        status: ChunkStatus,
        cer: Option<f64>,
        speaker_sim: Option<f64>,
        reason: Option<String>,
    },
    BatteryAutoPaused {
        battery_pct: u8,
    },
    ChapterCached {
        chapter_idx: i32,
        reused: bool,
    },
    ExportFinished {
        output_path: String,
    },
}
