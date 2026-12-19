export type HardwareTier = "TierS" | "TierA" | "TierB" | "TierC" | "TierD";
export type ComputeDevicePolicy = "Auto" | "CpuOnly" | "Vulkan" | "Cuda";
export type ActiveComputeDevice = "Cpu" | "Vulkan" | "Cuda" | "DirectMl";
export type PipelineMode = "StrictExclusive" | "SplitPipeline";
export type CpuNoiseMode = "Quiet" | "Balanced" | "Max";
export type MathVerbosity = "Precision" | "Natural" | "Summary";
export type EmotionTag = "Neutral" | "Soft" | "Intense" | "Joyful" | "Tense";
export type ChunkStatus =
  | "Pending"
  | "AmbiguousSpeaker"
  | "Synthesized"
  | "Passed"
  | "Warning"
  | "RetryScheduled"
  | "NeedsManualFix";
export type ModelRole =
  | "LlmAnalysis"
  | "TtsAnchor"
  | "TtsMain"
  | "AsrVerifier"
  | "SpeakerGuard"
  | "PdfVisionOcr";
export type CompatibilityLevel = "Optimal" | "Caution" | "Incompatible";
export type ExportMode = "M4bAudiobook" | "Mp3Universal" | "WavPlusSrt" | "OfflineHtmlPackage";

export interface GpuInfo {
  vendor: "Nvidia" | "Amd" | "Intel" | "Other" | "None";
  name: string | null;
  vram_gb: number;
  supports_cuda: boolean;
  supports_vulkan: boolean;
}

export interface DriveInfo {
  mount: string;
  free_gb: number;
  is_ssd: boolean;
  recommended: boolean;
}

export interface SystemProfile {
  tier: HardwareTier;
  tier_label: string;
  physical_cores: number;
  safe_inference_threads: number;
  has_avx2: boolean;
  has_avx512: boolean;
  avx2_warning: boolean;
  total_ram_gb: number;
  available_ram_gb: number;
  ram_bandwidth_gbps: number;
  is_nvme: boolean;
  nvme_iops: number;
  gpu: GpuInfo;
  recommended_policy: ComputeDevicePolicy;
  active_device: ActiveComputeDevice;
  pipeline_mode: PipelineMode;
  gpu_accel_pack_available: boolean;
  recommended_models: { llm_id: string; tts_id: string; asr_id: string | null };
  drives: DriveInfo[];
  recommended_data_root: string;
  hardware_fingerprint: string;
}

export interface AppUpdateInfo {
  status: "UpToDate" | "UpdateAvailable" | "Offline" | "LocalBuildUnconfigured" | "Error";
  current_version: string;
  latest_version: string | null;
  release_notes: string | null;
  published_at: string | null;
  download_url?: string | null;
  html_url?: string | null;
  pending_after_job: boolean;
}

export interface ModelCatalogItem {
  model_id: string;
  display_name: string;
  role: ModelRole;
  backend: string;
  supported_devices: string[];
  is_new: boolean;
  is_custom: boolean;
  download_size_gb: number;
  min_available_ram_gb: number;
  requires_nvme: boolean;
  supports_cloning: boolean;
  supports_voice_design: boolean;
  uncensored_verbatim: boolean;
  supported_langs: string[];
  scores: { speed: number; quality: number; ram_burden: number };
  tags: string[];
  short_guide: string;
  demo_audio_url: string | null;
  compatibility: CompatibilityLevel;
  incompat_reason: string | null;
  install_state:
    | { kind: "NotInstalled" }
    | { kind: "Downloading"; downloaded_bytes: number; total_bytes: number; speed_mbps: number; paused: boolean }
    | { kind: "VerifyingSha256" }
    | { kind: "Installed"; local_path: string; is_default: boolean };
}

export interface ProjectSummary {
  project_id: string;
  title: string;
  author: string;
  book_mode: string;
  workspace_dir: string;
  cover_path: string | null;
  current_step: number;
  progress_ratio: number;
  total_duration_ms: number;
  last_output_path: string | null;
  updated_at: string;
}

export interface ChapterDto {
  chapter_idx: number;
  title: string;
  is_included: boolean;
  source_filename: string | null;
  chunk_count: number;
}

export interface CharacterDto {
  canonical_id: string;
  display_name: string;
  aliases: string[];
  role_type: string;
  gender: string;
  age_band: string;
  color_hex: string;
  voice_prompt: string;
  anchor_wav_path: string;
  anchor_transcript: string;
  intense_anchor_path: string | null;
  soft_anchor_path: string | null;
  preset_fallback: string | null;
  fixed_seed: number;
  is_locked: boolean;
  line_count: number;
}

export interface ProjectDetailsDto {
  summary: ProjectSummary;
  chapters: ChapterDto[];
  characters: CharacterDto[];
}

export interface ProjectMarkdownDto {
  source_format: string;
  target_lang: string;
  verbatim_uncensored: boolean;
  markdown_preview: string;
  total_chars: number;
  file_path: string;
  source_pdf_path?: string | null;
}

export interface PdfInspectInfo {
  file_name: string;
  page_count: number;
  total_text_chars: number;
  avg_chars_per_page: number;
  is_scanned: boolean;
  embedded_image_count: number;
  detected_table_count: number;
  recommended_mode: "fast_text" | "hybrid_vision" | "vision_required" | string;
  recommended_model_id: string;
  summary_ko: string;
}

export interface PdfMarkdownMetrics {
  total_chars: number;
  math_formula_count: number;
  table_row_count: number;
  image_desc_count: number;
  heading_count: number;
}

export interface ExternalVisionConfig {
  base_url?: string | null;
  api_key?: string | null;
  model_name?: string | null;
}

export interface PdfCompareEntry {
  engine_id: string;
  display_name: string;
  status: "ok" | "not_installed" | "error" | string;
  active_device: string;
  elapsed_ms: number;
  pages_processed: number;
  metrics: PdfMarkdownMetrics;
  markdown: string;
  error_message: string | null;
}

export interface PdfReconvertSummary {
  engine_id: string;
  display_name: string;
  active_device: string;
  pages_processed: number;
  chapters_count: number;
  total_chunks: number;
  elapsed_ms: number;
  metrics: PdfMarkdownMetrics;
}

export interface EngineAutoInstallReport {
  enabled: boolean;
  bundled_cpu_ready: boolean;
  recommended_pack_ids: string[];
  newly_installed_packs: string[];
  already_installed_packs: string[];
  failed_packs: string[];
  summary_message: string;
}

export interface StudioChunkDto {
  chunk_id: string;
  chapter_idx: number;
  seq_idx: number;
  lang: string;
  speaker_id: string;
  speaker_name: string;
  speaker_color: string;
  speaker_confidence: number;
  emotion: EmotionTag;
  is_monologue: boolean;
  speed_rate: number;
  pause_after_ms: number;
  display_text: string;
  tts_input_text: string;
  verify_ref_text: string;
  status: ChunkStatus;
  last_cer: number | null;
  last_speaker_sim: number | null;
  last_reason: string | null;
  wav_path: string | null;
  prev_wav_path: string | null;
  actual_duration_ms: number | null;
  sync_start_ms?: number | null;
  sync_end_ms?: number | null;
  take_count?: number;
}

export interface ChunkTakeDto {
  take_id: string;
  chunk_id: string;
  take_index: number;
  label: string;
  wav_path: string;
  duration_ms: number;
  model_id: string | null;
  model_name: string | null;
  speaker_id: string;
  preset_slot: string | null;
  voice_prompt: string | null;
  tts_input_text: string;
  speed_rate: number;
  pause_after_ms: number;
  created_at: string;
  is_active: boolean;
}

export interface ResynthResult {
  wav_path: string;
  prev_wav_path: string | null;
  actual_duration_ms: number;
  take_id: string;
  take_index: number;
  take_count: number;
  model_name: string;
  audio_data_url?: string | null;
}

export interface ProjectStorageInfo {
  project_id: string;
  title: string;
  takes_count: number;
  saved_audio_bytes: number;
  last_output_path: string | null;
}

export interface GlobalVoiceDto {
  voice_id: string;
  display_name: string;
  tags: string[];
  gender: string;
  age_band: string;
  voice_prompt: string;
  anchor_wav_path: string;
  anchor_transcript: string;
  created_at: string;
}

export interface DoctorCheck {
  id: string;
  title: string;
  status: "Pass" | "Warn" | "Fail";
  summary: string;
  action_code: string | null;
}

export interface DoctorReport {
  checks: DoctorCheck[];
  models_bytes: number;
  temp_wav_bytes: number;
  output_bytes: number;
  data_root_dir: string;
}

export interface BenchModelResult {
  model_id: string;
  display_name: string;
  compute_device: string;
  raw_rtf: number;
  avg_retries: number;
  effective_rtf: number;
  first_pass_rate: number;
  cer_score: number;
  speaker_sim_score: number;
  peak_ram_mb: number;
  swap_pressure_events: number;
  est_10h_book_minutes: number;
}

export interface BenchReport {
  report_id: string;
  stage: string;
  dataset_kind: string;
  measured_at: string;
  entries: BenchModelResult[];
}

export interface EnginePackInfo {
  pack_id: string;
  display_name: string;
  engine_subdir: string;
  target_device: string;
  primary_binary: string;
  est_size_mb: number;
  description: string;
  zip_urls: string[];
  installed: boolean;
}

export interface LlmAnalysisSummary {
  engine_used: string;
  active_device: string;
  chapters_analyzed: number;
  total_chunks: number;
  discovered_characters: number;
  target_lang: string;
  verbatim_uncensored: boolean;
  fallback_notice: string | null;
}

export interface VoicePresetOption {
  id: string;
  label: string;
  gender: string;
  description: string;
}

export interface VoicePreviewResult {
  cache_key: string;
  model_id: string;
  wav_path: string;
  audio_data_url: string;
  engine_used: string;
  active_device: string;
  preset_used: string | null;
  voice_prompt_used: string | null;
  seed_used: number;
  elapsed_ms: number;
  duration_ms: number;
  from_cache: boolean;
  created_at: string;
}

export interface CachedVoicePreviewEntry {
  cache_key: string;
  model_id: string;
  backend: string;
  preset_slot: string | null;
  voice_prompt: string | null;
  lang: string;
  speed_rate: number;
  text: string;
  seed: number;
  ref_wav_name: string | null;
  engine_used: string;
  active_device: string;
  wav_path: string;
  duration_ms: number;
  size_bytes: number;
  created_at: string;
  last_played_at: string;
}

export interface AnchorGenResult {
  canonical_id: string;
  anchor_wav_path: string;
  audio_data_url?: string | null;
  engine_used: string;
  preset_slot?: string | null;
  fixed_seed: number;
  has_wespeaker_embedding: boolean;
}

export interface TtsExpertParams {
  num_steps?: number | null;
  temperature?: number | null;
  cfg_scale?: number | null;
  exaggeration?: number | null;
  top_p?: number | null;
  repetition_penalty?: number | null;
  target_duration_s?: number | null;
}

export interface TtsExpertKnobSpec {
  key: keyof TtsExpertParams;
  label: string;
  description: string;
  min: number;
  max: number;
  step: number;
  default_value: number;
  is_integer: boolean;
}

export interface OmniVoiceAttrChoice {
  value: string;
  label: string;
}

export interface OmniVoiceInstructSchema {
  genders: OmniVoiceAttrChoice[];
  ages: OmniVoiceAttrChoice[];
  pitches: OmniVoiceAttrChoice[];
  styles: OmniVoiceAttrChoice[];
}

export interface TtsModelProfile {
  model_id: string;
  backend: string;
  native_sample_rate: number;
  license_label: string;
  non_commercial_notice: string | null;
  voice_mode: string;
  presets: VoicePresetOption[];
  omnivoice_vocab: OmniVoiceInstructSchema | null;
  expert_knobs: TtsExpertKnobSpec[];
  default_expert_params: TtsExpertParams;
  supports_freeform_instruct: boolean;
  supports_wav_cloning: boolean;
}

export interface SeamlessJoinOptions {
  trim_silence: boolean;
  trim_threshold_db: number;
  trim_keep_pad_ms: number;
  sentence_gap_ms: number;
  paragraph_gap_ms: number;
  crossfade_ms: number;
  comfort_noise_dbfs: number;
  target_lufs: number;
}

export interface VideoMuxOptions {
  video_path: string;
  output_path?: string | null;
  keep_original_audio: boolean;
  original_audio_volume: number;
  narration_volume: number;
  embed_subtitles_srt: boolean;
  trim_to_shortest: boolean;
}

export interface VideoMuxResult {
  output_path: string;
  size_bytes: number;
  elapsed_ms: number;
  mixed_original_audio: boolean;
  embedded_subtitles: boolean;
}

export interface BuildCheckpointStatus {
  total_chunks: number;
  completed_chunks: number;
  remaining_chunks: number;
  total_duration_ms: number;
  last_tts_model_id: string | null;
  active_tts_model_id: string | null;
  model_changed_since_checkpoint: boolean;
}

export interface BuildPipelineResult {
  status: "completed" | "paused" | string;
  completed_chunks: number;
  total_chunks: number;
  newly_synthesized: number;
  resumed_skipped: number;
  message: string;
}

export type AppEvent =
  | { kind: "SystemHeartbeat"; available_ram_gb: number; battery_pct: number | null; on_ac: boolean }
  | { kind: "UpdateAvailable"; info: AppUpdateInfo }
  | { kind: "UpdateDownloadProgress"; downloaded_bytes: number; total_bytes: number }
  | { kind: "ModelDownloadProgress"; model_id: string; downloaded_bytes: number; total_bytes: number; speed_mbps: number; stage: string }
  | { kind: "LlmPrefillHeartbeat"; chapter_idx: number; elapsed_sec: number; phase: string }
  | { kind: "PdfVisionProgress"; model_id: string; current_page: number; total_pages: number; phase: string }
  | { kind: "StageSwitched"; stage: string; model_id: string }
  | { kind: "ComputeFallbackToCpu"; stage: string; reason: string }
  | { kind: "ChunkProgress"; completed: number; total: number; current_chunk_id: string; eta_sec: number }
  | { kind: "ChunkVerified"; chunk_id: string; status: ChunkStatus; cer: number | null; speaker_sim: number | null; reason: string | null }
  | { kind: "BatteryAutoPaused"; battery_pct: number }
  | { kind: "ChapterCached"; chapter_idx: number; reused: boolean }
  | { kind: "ExportFinished"; output_path: string };
