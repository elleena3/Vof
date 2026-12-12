use ab_core::system_guards::default_safe_data_root;
use ab_core::types::{
    ActiveComputeDevice, CompatibilityLevel, ComputeDevicePolicy, CpuNoiseMode, DriveInfo, GpuInfo,
    GpuVendor, HardwareTier, ModelSpec, PipelineMode, RecommendedModels, SystemProfile,
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Instant;
use sysinfo::{DiskKind, Disks, System};

#[derive(Debug, Clone)]
pub struct RuntimeComputeDecision {
    pub active_device: ActiveComputeDevice,
    pub threads: usize,
    pub pipeline_mode: PipelineMode,
    pub selected_model_id: String,
    pub downgraded_reason: Option<String>,
}

pub fn safe_threads_for_noise(physical_cores: usize, mode: CpuNoiseMode) -> usize {
    let cores = physical_cores.max(1);
    match mode {
        CpuNoiseMode::Quiet => (cores / 2).max(1),
        CpuNoiseMode::Balanced => cores.saturating_sub(2).max(2).min(cores),
        CpuNoiseMode::Max => cores.saturating_sub(1).max(1),
    }
}

pub fn detect_simd() -> (bool, bool) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        let avx2 = std::is_x86_feature_detected!("avx2");
        let avx512 = std::is_x86_feature_detected!("avx512f");
        (avx2, avx512)
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        (false, false)
    }
}

/// 64MB x 8회 메모리 복사 실측 (기본) — 테스트 시 크기 축소 가능
pub fn measure_ram_bandwidth_gbps(block_mb: usize, rounds: usize) -> f64 {
    let len = block_mb.max(1) * 1024 * 1024;
    let src = vec![0x5Au8; len];
    let mut dst = vec![0u8; len];
    let start = Instant::now();
    for _ in 0..rounds.max(1) {
        dst.copy_from_slice(&src);
        std::hint::black_box(&dst);
    }
    let secs = start.elapsed().as_secs_f64().max(1e-6);
    let total_gb = (len as f64 * rounds.max(1) as f64) / 1e9;
    (total_gb / secs * 10.0).round() / 10.0
}

pub fn scan_local_drives() -> (Vec<DriveInfo>, String) {
    let disks = Disks::new_with_refreshed_list();
    let mut drives: Vec<DriveInfo> = Vec::new();
    for d in disks.list() {
        let mount = d.mount_point().to_string_lossy().to_string();
        if mount.is_empty() {
            continue;
        }
        let free_gb = (d.available_space() as f64 / 1_073_741_824.0 * 10.0).round() / 10.0;
        let is_ssd = matches!(d.kind(), DiskKind::SSD);
        drives.push(DriveInfo {
            mount,
            free_gb,
            is_ssd,
            recommended: false,
        });
    }

    let default_root = default_safe_data_root();
    let mut recommended_root = default_root.to_string_lossy().to_string();

    // Windows에서 C:\ 여유 < 40GB 이면 가장 여유로운 로컬 드라이브를 기본 추천
    let c_drive_free = drives
        .iter()
        .find(|d| d.mount.to_uppercase().starts_with("C:"))
        .map(|d| d.free_gb);

    if let Some(best_idx) = drives
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| {
            a.free_gb
                .partial_cmp(&b.free_gb)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _)| i)
    {
        if let Some(c_free) = c_drive_free {
            if c_free < 40.0 && drives[best_idx].free_gb > c_free + 10.0 {
                drives[best_idx].recommended = true;
                let base = PathBuf::from(&drives[best_idx].mount).join("VoxForgeData");
                recommended_root = base.to_string_lossy().to_string();
            } else if let Some(c_d) = drives
                .iter_mut()
                .find(|d| d.mount.to_uppercase().starts_with("C:"))
            {
                c_d.recommended = true;
            }
        } else {
            drives[best_idx].recommended = true;
        }
    }

    (drives, recommended_root)
}

/// Windows Direct I/O 4KB 랜덤 읽기 IOPS (OS 페이지 캐시 오염 방지)
pub fn probe_direct_io_nvme(test_dir: &Path) -> (bool, u64) {
    let _ = std::fs::create_dir_all(test_dir);
    let probe_path = test_dir.join(".vof_nvme_probe.bin");
    let file_size = 8 * 1024 * 1024usize; // 8 MB 테스트 파일

    // 4KB 정렬 버퍼 작성
    let data = vec![0xA5u8; file_size];
    if std::fs::write(&probe_path, &data).is_err() {
        return (false, 0);
    }

    let iops = probe_4k_random_reads(&probe_path, file_size);
    let _ = std::fs::remove_file(&probe_path);
    // NVMe 기준: Direct I/O 4KB 랜덤 읽기 12,000+ IOPS (보수적 임계치)
    (iops >= 12_000, iops)
}

#[cfg(windows)]
fn probe_4k_random_reads(path: &Path, file_size: usize) -> u64 {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, SetFilePointerEx, FILE_BEGIN, FILE_FLAG_NO_BUFFERING,
        FILE_GENERIC_READ, FILE_SHARE_READ, OPEN_EXISTING,
    };

    let wide: Vec<u16> = OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            FILE_GENERIC_READ,
            FILE_SHARE_READ,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_NO_BUFFERING,
            null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return 0;
        }

        // 4KB 정렬 버퍼 확보
        let layout = std::alloc::Layout::from_size_align(4096, 4096).unwrap();
        let buf = std::alloc::alloc_zeroed(layout);
        if buf.is_null() {
            CloseHandle(handle);
            return 0;
        }

        let blocks = (file_size / 4096) as u64;
        let iters = 256u64;
        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        let start = Instant::now();
        let mut completed = 0u64;
        for _ in 0..iters {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let blk = (seed >> 16) % blocks;
            let offset = (blk * 4096) as i64;
            if SetFilePointerEx(handle, offset, null_mut(), FILE_BEGIN) == 0 {
                break;
            }
            let mut read_bytes = 0u32;
            if ReadFile(handle, buf, 4096, &mut read_bytes, null_mut()) == 0 {
                break;
            }
            completed += 1;
        }
        let secs = start.elapsed().as_secs_f64().max(1e-6);
        std::alloc::dealloc(buf, layout);
        CloseHandle(handle);
        (completed as f64 / secs) as u64
    }
}

#[cfg(not(windows))]
fn probe_4k_random_reads(path: &Path, file_size: usize) -> u64 {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return 0;
    };
    let mut buf = [0u8; 4096];
    let blocks = (file_size / 4096) as u64;
    let iters = 256u64;
    let mut seed = 0x1234_5678_9ABC_DEF0u64;
    let start = Instant::now();
    let mut completed = 0u64;
    for _ in 0..iters {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let blk = (seed >> 16) % blocks;
        if f.seek(SeekFrom::Start(blk * 4096)).is_err() || f.read_exact(&mut buf).is_err() {
            break;
        }
        completed += 1;
    }
    let secs = start.elapsed().as_secs_f64().max(1e-6);
    (completed as f64 / secs) as u64
}

/// GPU 감지 (Windows: CUDA DLL / Vulkan DLL / nvidia-smi / 레지스트리 64비트 VRAM; Linux: nvidia-smi / /dev/dri)
pub fn detect_gpu() -> GpuInfo {
    #[cfg(windows)]
    {
        detect_gpu_windows()
    }
    #[cfg(not(windows))]
    {
        detect_gpu_linux()
    }
}

#[cfg(windows)]
fn dll_loadable_windows(name: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let wide: Vec<u16> = OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let h = LoadLibraryW(wide.as_ptr());
        if !h.is_null() {
            FreeLibrary(h);
            true
        } else {
            false
        }
    }
}

#[cfg(windows)]
fn detect_gpu_windows() -> GpuInfo {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let supports_cuda = dll_loadable_windows("nvcuda.dll");
    let supports_vulkan = dll_loadable_windows("vulkan-1.dll");

    // 1순위: nvidia-smi로 정확한 64비트 전용 VRAM 조회
    if supports_cuda {
        if let Ok(out) = std::process::Command::new("nvidia-smi")
            .args([
                "--query-gpu=name,memory.total",
                "--format=csv,noheader,nounits",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(first) = text.lines().next() {
                    let parts: Vec<&str> = first.split(',').map(|s| s.trim()).collect();
                    if parts.len() >= 2 {
                        let vram_mb: f64 = parts[1].parse().unwrap_or(0.0);
                        return GpuInfo {
                            vendor: GpuVendor::Nvidia,
                            name: Some(parts[0].to_string()),
                            vram_gb: (vram_mb / 1024.0 * 10.0).round() / 10.0,
                            supports_cuda: true,
                            supports_vulkan,
                        };
                    }
                }
            }
        }
    }

    // 2순위: PowerShell 레지스트리 64비트 qwMemorySize 조회 (AMD/Intel/외장 GPU 4GB 상한 우회)
    let ps_cmd = r#"Get-ItemProperty -Path 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*' -ErrorAction SilentlyContinue | Where-Object { $_.DriverDesc } | ForEach-Object { $m = if ($_.'HardwareInformation.qwMemorySize') { $_.'HardwareInformation.qwMemorySize' } else { 0 }; "$($_.DriverDesc)|$m" }"#;
    if let Ok(out) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", ps_cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut best: Option<(String, u64)> = None;
            for line in text.lines() {
                if let Some((desc, mem_s)) = line.split_once('|') {
                    let bytes: u64 = mem_s.trim().parse().unwrap_or(0);
                    let desc_trim = desc.trim().to_string();
                    if desc_trim.to_lowercase().contains("microsoft basic") {
                        continue;
                    }
                    if best.as_ref().map_or(true, |b| bytes > b.1) {
                        best = Some((desc_trim, bytes));
                    }
                }
            }
            if let Some((name, bytes)) = best {
                let lower = name.to_lowercase();
                let vendor = if lower.contains("nvidia") {
                    GpuVendor::Nvidia
                } else if lower.contains("amd") || lower.contains("radeon") {
                    GpuVendor::Amd
                } else if lower.contains("intel") {
                    GpuVendor::Intel
                } else {
                    GpuVendor::Other
                };
                let vram_gb = (bytes as f64 / 1_073_741_824.0 * 10.0).round() / 10.0;
                return GpuInfo {
                    vendor,
                    name: Some(name),
                    vram_gb,
                    supports_cuda: supports_cuda && vendor == GpuVendor::Nvidia,
                    supports_vulkan,
                };
            }
        }
    }

    GpuInfo {
        vendor: GpuVendor::None,
        name: None,
        vram_gb: 0.0,
        supports_cuda: false,
        supports_vulkan,
    }
}

#[cfg(not(windows))]
fn detect_gpu_linux() -> GpuInfo {
    if let Ok(out) = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = text.lines().next() {
                let parts: Vec<&str> = first.split(',').map(|s| s.trim()).collect();
                if parts.len() >= 2 {
                    let vram_mb: f64 = parts[1].parse().unwrap_or(0.0);
                    return GpuInfo {
                        vendor: GpuVendor::Nvidia,
                        name: Some(parts[0].to_string()),
                        vram_gb: (vram_mb / 1024.0 * 10.0).round() / 10.0,
                        supports_cuda: true,
                        supports_vulkan: true,
                    };
                }
            }
        }
    }
    GpuInfo {
        vendor: GpuVendor::None,
        name: None,
        vram_gb: 0.0,
        supports_cuda: false,
        supports_vulkan: false,
    }
}

/// 5티어(Tier S ~ Tier D) 가변 하드웨어 분류 순수 함수 (단위 테스트 가능)
#[allow(clippy::too_many_arguments)]
pub fn classify_hardware_profile(
    physical_cores: usize,
    has_avx2: bool,
    has_avx512: bool,
    total_ram_gb: f64,
    available_ram_gb: f64,
    ram_bandwidth_gbps: f64,
    is_nvme: bool,
    nvme_iops: u64,
    gpu: GpuInfo,
    drives: Vec<DriveInfo>,
    recommended_data_root: String,
) -> SystemProfile {
    let best_free_disk_gb = drives
        .iter()
        .map(|d| d.free_gb)
        .fold(0.0f64, |acc, v| acc.max(v));

    let has_capable_gpu =
        gpu.vram_gb >= 8.0 && (gpu.supports_cuda || gpu.supports_vulkan) && has_avx2;
    let has_entry_gpu =
        gpu.vram_gb >= 4.0 && (gpu.supports_cuda || gpu.supports_vulkan) && has_avx2;

    let (tier, recommended_policy, active_device, pipeline_mode, recommended_models) =
        if !has_avx2 || available_ram_gb < 6.0 {
            // Tier D: 초저사양 또는 구형 non-AVX2 CPU — 크래시 0% 안전 모드
            (
                HardwareTier::TierD,
                ComputeDevicePolicy::CpuOnly,
                ActiveComputeDevice::Cpu,
                PipelineMode::StrictExclusive,
                RecommendedModels {
                    llm_id: "rule_based_parser".to_string(),
                    tts_id: "supertonic3_onnx".to_string(),
                    asr_id: None, // 선택적 DSP 단독 검수
                },
            )
        } else if has_capable_gpu && available_ram_gb >= 12.0 {
            // Tier S: GPU 고성능 PC (CUDA 우선, 없으면 Vulkan)
            let (pol, dev) = if gpu.supports_cuda {
                (ComputeDevicePolicy::Cuda, ActiveComputeDevice::Cuda)
            } else {
                (ComputeDevicePolicy::Vulkan, ActiveComputeDevice::Vulkan)
            };
            let llm_id = if gpu.vram_gb >= 12.0 && is_nvme && best_free_disk_gb >= 38.0 {
                "qwen4_35b_iq3"
            } else {
                "qwen35_9b_q4"
            };
            (
                HardwareTier::TierS,
                pol,
                dev,
                PipelineMode::SplitPipeline,
                RecommendedModels {
                    llm_id: llm_id.to_string(),
                    tts_id: "qwen3_06b_base".to_string(),
                    asr_id: Some("cohere_transcribe2_nano".to_string()),
                },
            )
        } else if available_ram_gb >= 19.0 && is_nvme && best_free_disk_gb >= 35.0 {
            // Tier A: CPU 대용량 RAM + NVMe PLE 오프로딩 가능 PC
            (
                HardwareTier::TierA,
                ComputeDevicePolicy::CpuOnly,
                ActiveComputeDevice::Cpu,
                PipelineMode::StrictExclusive,
                RecommendedModels {
                    llm_id: "qwen4_35b_iq3".to_string(),
                    tts_id: "qwen3_06b_base".to_string(),
                    asr_id: Some("cohere_transcribe2_nano".to_string()),
                },
            )
        } else if available_ram_gb >= 10.0 {
            // Tier B: 표준 균형 PC (엔트리 GPU가 있으면 Auto로 가속 추천, 없으면 CPU)
            let (pol, dev) = if has_entry_gpu && gpu.supports_cuda {
                (ComputeDevicePolicy::Auto, ActiveComputeDevice::Cuda)
            } else if has_entry_gpu && gpu.supports_vulkan {
                (ComputeDevicePolicy::Auto, ActiveComputeDevice::Vulkan)
            } else {
                (ComputeDevicePolicy::CpuOnly, ActiveComputeDevice::Cpu)
            };
            let llm_id = if available_ram_gb >= 14.5 && is_nvme && best_free_disk_gb >= 30.0 {
                "qwen4_35b_iq2"
            } else {
                "qwen35_9b_q4"
            };
            let pipe = if available_ram_gb >= 12.0 && llm_id != "qwen4_35b_iq2" {
                PipelineMode::SplitPipeline
            } else {
                PipelineMode::StrictExclusive
            };
            (
                HardwareTier::TierB,
                pol,
                dev,
                pipe,
                RecommendedModels {
                    llm_id: llm_id.to_string(),
                    tts_id: "qwen3_06b_base".to_string(),
                    asr_id: Some("cohere_transcribe2_nano".to_string()),
                },
            )
        } else {
            // Tier C: 저사양 CPU 전용 PC (RAM 6.0 ~ 9.9 GB)
            (
                HardwareTier::TierC,
                ComputeDevicePolicy::CpuOnly,
                ActiveComputeDevice::Cpu,
                PipelineMode::StrictExclusive,
                RecommendedModels {
                    llm_id: "qwen35_4b_q4".to_string(),
                    tts_id: "supertonic3_onnx".to_string(),
                    asr_id: Some("cohere_transcribe2_nano".to_string()),
                },
            )
        };

    let fp_raw = format!(
        "c{}_avx2:{}_ram{:.0}_nvme:{}_gpu:{:?}_{:.0}",
        physical_cores, has_avx2, total_ram_gb, is_nvme, gpu.vendor, gpu.vram_gb
    );
    let mut hasher = Sha256::new();
    hasher.update(fp_raw.as_bytes());
    let hardware_fingerprint = hex::encode(hasher.finalize())[..16].to_string();

    SystemProfile {
        tier,
        tier_label: tier.label_ko().to_string(),
        physical_cores,
        safe_inference_threads: safe_threads_for_noise(physical_cores, CpuNoiseMode::Balanced),
        has_avx2,
        has_avx512,
        avx2_warning: !has_avx2,
        total_ram_gb: (total_ram_gb * 10.0).round() / 10.0,
        available_ram_gb: (available_ram_gb * 10.0).round() / 10.0,
        ram_bandwidth_gbps,
        is_nvme,
        nvme_iops,
        gpu_accel_pack_available: has_entry_gpu,
        gpu,
        recommended_policy,
        active_device,
        pipeline_mode,
        recommended_models,
        drives,
        recommended_data_root,
        hardware_fingerprint,
    }
}

/// 실제 PC 환경 측정 및 5티어 진단 실행
pub fn run_system_profile(probe_dir: &Path) -> SystemProfile {
    let mut sys = System::new_all();
    sys.refresh_memory();
    let physical_cores = sys.physical_core_count().unwrap_or(4).max(1);
    let total_ram_gb = sys.total_memory() as f64 / 1_073_741_824.0;
    let available_ram_gb = sys.available_memory() as f64 / 1_073_741_824.0;
    let (has_avx2, has_avx512) = detect_simd();
    let ram_bw = measure_ram_bandwidth_gbps(32, 4);
    let (drives, recommended_data_root) = scan_local_drives();
    let (is_nvme, nvme_iops) = probe_direct_io_nvme(probe_dir);
    let gpu = detect_gpu();

    classify_hardware_profile(
        physical_cores,
        has_avx2,
        has_avx512,
        total_ram_gb,
        available_ram_gb,
        ram_bw,
        is_nvme,
        nvme_iops,
        gpu,
        drives,
        recommended_data_root,
    )
}

/// 개별 모델의 현재 PC 호환성 판별 (색약 보호용 도형+텍스트 사유 포함)
pub fn evaluate_model_compatibility(
    profile: &SystemProfile,
    model: &ModelSpec,
) -> (CompatibilityLevel, Option<String>) {
    if model.is_builtin {
        return (CompatibilityLevel::Optimal, None);
    }
    if model.requires_avx2 && !profile.has_avx2 {
        return (
            CompatibilityLevel::Incompatible,
            Some("구형 CPU(AVX2 미지원)에서는 실행할 수 없어요.".into()),
        );
    }
    let best_free = profile
        .drives
        .iter()
        .map(|d| d.free_gb)
        .fold(0.0f64, |acc, v| acc.max(v));
    if model.min_free_disk_gb > 0.0 && best_free > 0.0 && best_free < model.min_free_disk_gb {
        return (
            CompatibilityLevel::Incompatible,
            Some(format!(
                "디스크 여유 공간이 부족해요 (필요 {:.1} GB).",
                model.min_free_disk_gb
            )),
        );
    }
    if model.requires_nvme && !profile.is_nvme {
        return (
            CompatibilityLevel::Incompatible,
            Some("고속 NVMe SSD가 필요한 대형 모델이에요.".into()),
        );
    }
    let gpu_covers = model
        .min_vram_gb_for_gpu
        .map(|req| profile.gpu.vram_gb >= req && (profile.gpu.supports_cuda || profile.gpu.supports_vulkan))
        .unwrap_or(false);

    if !gpu_covers && profile.available_ram_gb < model.min_available_ram_gb {
        return (
            CompatibilityLevel::Incompatible,
            Some(format!(
                "현재 가용 RAM({:.1} GB)이 부족해요 (필요 {:.1} GB).",
                profile.available_ram_gb, model.min_available_ram_gb
            )),
        );
    }
    if !gpu_covers && profile.available_ram_gb < model.min_available_ram_gb + 2.0 {
        return (
            CompatibilityLevel::Caution,
            Some("실행 가능하지만 다른 프로그램을 닫아두면 더 쾌적해요.".into()),
        );
    }
    (CompatibilityLevel::Optimal, None)
}

/// 실행 직전 가변 운영 정책 결정 (GPU 요청 시 가능하면 가속, 불가/OOM 시 CPU 폴백, RAM 부족 시 경량 모델 강등)
pub fn resolve_runtime_decision(
    profile: &SystemProfile,
    policy: ComputeDevicePolicy,
    noise: CpuNoiseMode,
    current_available_ram_gb: f64,
    requested_model: &ModelSpec,
    fallback_model_id: &str,
) -> RuntimeComputeDecision {
    let threads = safe_threads_for_noise(profile.physical_cores, noise);

    let active_device = match policy {
        ComputeDevicePolicy::CpuOnly => ActiveComputeDevice::Cpu,
        ComputeDevicePolicy::Cuda => {
            if profile.gpu.supports_cuda
                && requested_model.supported_devices.iter().any(|d| d == "cuda")
            {
                ActiveComputeDevice::Cuda
            } else {
                ActiveComputeDevice::Cpu
            }
        }
        ComputeDevicePolicy::Vulkan => {
            if profile.gpu.supports_vulkan
                && requested_model
                    .supported_devices
                    .iter()
                    .any(|d| d == "vulkan")
            {
                ActiveComputeDevice::Vulkan
            } else {
                ActiveComputeDevice::Cpu
            }
        }
        ComputeDevicePolicy::Auto => {
            if profile.gpu.vram_gb >= requested_model.min_vram_gb_for_gpu.unwrap_or(999.0) {
                if profile.gpu.supports_cuda
                    && requested_model.supported_devices.iter().any(|d| d == "cuda")
                {
                    ActiveComputeDevice::Cuda
                } else if profile.gpu.supports_vulkan
                    && requested_model
                        .supported_devices
                        .iter()
                        .any(|d| d == "vulkan")
                {
                    ActiveComputeDevice::Vulkan
                } else {
                    ActiveComputeDevice::Cpu
                }
            } else {
                ActiveComputeDevice::Cpu
            }
        }
    };

    let (selected_model_id, downgraded_reason) =
        if active_device == ActiveComputeDevice::Cpu
            && current_available_ram_gb < requested_model.min_available_ram_gb
        {
            (
                fallback_model_id.to_string(),
                Some(format!(
                    "ERR_RAM_SHORTAGE: 현재 가용 RAM({:.1} GB)이 부족해 '{}'로 자동 전환했습니다.",
                    current_available_ram_gb, fallback_model_id
                )),
            )
        } else {
            (requested_model.model_id.clone(), None)
        };

    let pipeline_mode =
        if selected_model_id.starts_with("qwen4_") || current_available_ram_gb < 12.0 {
            PipelineMode::StrictExclusive
        } else {
            PipelineMode::SplitPipeline
        };

    RuntimeComputeDecision {
        active_device,
        threads,
        pipeline_mode,
        selected_model_id,
        downgraded_reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_drive(free_gb: f64) -> Vec<DriveInfo> {
        vec![DriveInfo {
            mount: "C:\\".into(),
            free_gb,
            is_ssd: true,
            recommended: true,
        }]
    }

    fn no_gpu() -> GpuInfo {
        GpuInfo {
            vendor: GpuVendor::None,
            name: None,
            vram_gb: 0.0,
            supports_cuda: false,
            supports_vulkan: false,
        }
    }

    #[test]
    fn classifies_all_five_adaptive_tiers() {
        // Tier S: NVIDIA 12GB GPU
        let gpu_s = GpuInfo {
            vendor: GpuVendor::Nvidia,
            name: Some("RTX 4070".into()),
            vram_gb: 12.0,
            supports_cuda: true,
            supports_vulkan: true,
        };
        let p_s = classify_hardware_profile(8, true, false, 32.0, 20.0, 45.0, true, 50_000, gpu_s, mock_drive(100.0), "C:\\VF".into());
        assert_eq!(p_s.tier, HardwareTier::TierS);
        assert_eq!(p_s.active_device, ActiveComputeDevice::Cuda);

        // Tier A: CPU-only, 20GB avail RAM, NVMe
        let p_a = classify_hardware_profile(8, true, false, 24.0, 20.0, 40.0, true, 30_000, no_gpu(), mock_drive(80.0), "C:\\VF".into());
        assert_eq!(p_a.tier, HardwareTier::TierA);
        assert_eq!(p_a.pipeline_mode, PipelineMode::StrictExclusive);
        assert_eq!(p_a.recommended_models.llm_id, "qwen4_35b_iq3");

        // Tier B: CPU-only, 12GB avail RAM
        let p_b = classify_hardware_profile(6, true, false, 16.0, 12.5, 30.0, false, 4_000, no_gpu(), mock_drive(60.0), "C:\\VF".into());
        assert_eq!(p_b.tier, HardwareTier::TierB);
        assert_eq!(p_b.recommended_models.llm_id, "qwen35_9b_q4");

        // Tier C: Low-spec CPU-only, 7.5GB avail RAM
        let p_c = classify_hardware_profile(4, true, false, 8.0, 7.5, 20.0, false, 2_000, no_gpu(), mock_drive(40.0), "C:\\VF".into());
        assert_eq!(p_c.tier, HardwareTier::TierC);
        assert_eq!(p_c.recommended_models.tts_id, "supertonic3_onnx");
        assert_eq!(p_c.pipeline_mode, PipelineMode::StrictExclusive);

        // Tier D: Legacy non-AVX2 CPU
        let p_d = classify_hardware_profile(4, false, false, 16.0, 10.0, 15.0, false, 1_000, no_gpu(), mock_drive(40.0), "C:\\VF".into());
        assert_eq!(p_d.tier, HardwareTier::TierD);
        assert!(p_d.avx2_warning);
        assert_eq!(p_d.recommended_models.llm_id, "rule_based_parser");
    }

    #[test]
    fn cpu_noise_thread_limits() {
        assert_eq!(safe_threads_for_noise(8, CpuNoiseMode::Quiet), 4);
        assert_eq!(safe_threads_for_noise(8, CpuNoiseMode::Balanced), 6);
        assert_eq!(safe_threads_for_noise(8, CpuNoiseMode::Max), 7);
        assert_eq!(safe_threads_for_noise(2, CpuNoiseMode::Balanced), 2);
    }
}
