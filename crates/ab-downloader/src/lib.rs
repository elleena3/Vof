use ab_core::types::{DownloadFileSpec, ModelSpec};
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use reqwest::header::RANGE;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgressEvent {
    pub model_id: String,
    pub file_index: usize,
    pub total_files: usize,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_mbps: f64,
    pub stage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnginePackInfo {
    pub pack_id: String,
    pub display_name: String,
    pub engine_subdir: String,
    pub target_device: String, // "vulkan" | "cuda" | "cpu_legacy"
    pub primary_binary: String,
    pub est_size_mb: u64,
    pub description: String,
    pub zip_urls: Vec<String>,
    pub installed: bool,
}

static ORT_INIT: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();

/// System32 구버전 onnxruntime.dll 충돌 및 non-AVX2 SIGILL 크래시를 원천 차단하는 격리 초기화
pub fn init_isolated_ort(
    runtime_dir: &Path,
    has_avx2: bool,
) -> Result<&'static ort::environment::Environment> {
    if !has_avx2 {
        bail!("ERR_NO_AVX2_LEGACY_CPU: AVX2 미지원 CPU에서는 AVX2 ONNX Runtime DLL을 로드할 수 없습니다.");
    }
    let res = ORT_INIT.get_or_init(|| {
        #[cfg(windows)]
        let lib_name = "onnxruntime.dll";
        #[cfg(target_os = "macos")]
        let lib_name = "libonnxruntime.dylib";
        #[cfg(all(unix, not(target_os = "macos")))]
        let lib_name = "libonnxruntime.so";

        let lib_path = runtime_dir.join(lib_name);
        if !lib_path.exists() {
            return Err(format!(
                "ERR_RUNTIME_DLL_MISSING: 격리된 ONNX Runtime 라이브러리({})를 찾을 수 없습니다.",
                lib_path.display()
            ));
        }
        ort::init_from(&lib_path)
            .map_err(|e| format!("ONNX Runtime 동적 로드 실패: {}", e))?
            .build()
            .map_err(|e| format!("ONNX Runtime Environment 초기화 실패: {}", e))
    });
    match res {
        Ok(env) => Ok(env),
        Err(msg) => bail!("{}", msg),
    }
}

pub fn build_http_client(manual_proxy: Option<&str>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent("VoxForge-RS/2.1")
        .connect_timeout(std::time::Duration::from_secs(20));
    if let Some(proxy_url) = manual_proxy.filter(|s| !s.trim().is_empty()) {
        builder = builder.proxy(reqwest::Proxy::all(proxy_url)?);
    }
    Ok(builder.build()?)
}

/// 확장자 교체가 아닌 ".part" 접미사 추가: encoder.onnx / encoder.onnx_data 덮어쓰기 충돌 방지
pub fn make_part_path(final_path: &Path) -> PathBuf {
    let mut os: OsString = final_path.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

/// 다운로드 전 1.5배 안전 여유 공간 검사
pub fn check_free_disk_space(dest_root: &Path, required_bytes: u64) -> Result<()> {
    if required_bytes == 0 {
        return Ok(());
    }
    let safety_bytes = (required_bytes as f64 * 1.5) as u64;
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let canonical = dest_root
        .canonicalize()
        .unwrap_or_else(|_| dest_root.to_path_buf());
    if let Some(disk) = disks
        .iter()
        .filter(|d| canonical.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
    {
        if disk.available_space() < safety_bytes {
            bail!(
                "ERR_DISK_LOW: 필요 안전 여유 공간 {:.2} GB (현재 {:.2} GB)",
                safety_bytes as f64 / 1_000_000_000.0,
                disk.available_space() as f64 / 1_000_000_000.0
            );
        }
    }
    Ok(())
}

/// 단일 파일 HTTP Range 이어받기 + 미러 폴백 + 스트리밍 SHA-256 / GGUF 헤더 검증
pub async fn download_file_resumable(
    client: &reqwest::Client,
    spec: &DownloadFileSpec,
    dest_root: &Path,
    cancel: &CancellationToken,
    mut on_bytes: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let final_path = dest_root.join(&spec.relative_path);
    if final_path.exists() {
        let len = tokio::fs::metadata(&final_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if len > 0 {
            on_bytes(len, spec.size_bytes.max(len));
            return Ok(final_path);
        }
    }
    if let Some(parent) = final_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    check_free_disk_space(dest_root, spec.size_bytes)?;

    let part_path = make_part_path(&final_path);
    let mut existing_len = tokio::fs::metadata(&part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);

    let mut last_err = None;
    for url in &spec.urls {
        let mut req = client.get(url);
        if existing_len > 0 {
            req = req.header(RANGE, format!("bytes={}-", existing_len));
        }
        let resp = match req.send().await {
            Ok(r) if r.status().is_success() || r.status().as_u16() == 206 => r,
            Ok(r) if r.status().as_u16() == 416 && existing_len > 0 => {
                // 이미 끝까지 받아진 .part 파일일 가능성 → 크기 재확인
                let retry_resp = client.get(url).send().await;
                match retry_resp {
                    Ok(rr) if rr.status().is_success() => {
                        existing_len = 0;
                        rr
                    }
                    _ => {
                        last_err = Some(anyhow::anyhow!("HTTP 416 from {}", url));
                        continue;
                    }
                }
            }
            Ok(r) => {
                last_err = Some(anyhow::anyhow!("HTTP {} from {}", r.status(), url));
                continue;
            }
            Err(e) => {
                last_err = Some(e.into());
                continue;
            }
        };

        let append = resp.status().as_u16() == 206;
        if !append {
            existing_len = 0;
        }
        let content_total = resp
            .content_length()
            .map(|cl| if append { existing_len + cl } else { cl })
            .unwrap_or(spec.size_bytes);
        let expected_total = content_total.max(spec.size_bytes);

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(&part_path)
            .await?;

        let mut stream = resp.bytes_stream();
        let mut downloaded = existing_len;
        while let Some(chunk) = stream.next().await {
            if cancel.is_cancelled() {
                file.flush().await?;
                bail!("ERR_DOWNLOAD_PAUSED");
            }
            let data = chunk?;
            file.write_all(&data).await?;
            downloaded += data.len() as u64;
            on_bytes(downloaded, expected_total.max(downloaded));
        }
        file.flush().await?;
        drop(file);

        // SHA-256 무결성 검증 (핀이 지정된 경우 엄격 검증)
        if !spec.sha256.is_empty()
            && !spec.sha256.starts_with("REPLACE")
            && !spec.sha256.starts_with("PIN_")
        {
            let actual = compute_file_sha256(&part_path).await?;
            if !actual.eq_ignore_ascii_case(&spec.sha256) {
                let _ = tokio::fs::remove_file(&part_path).await;
                last_err = Some(anyhow::anyhow!(
                    "SHA-256 불일치: 기대 {}, 실제 {}",
                    spec.sha256,
                    actual
                ));
                existing_len = 0;
                continue;
            }
        } else if final_path
            .extension()
            .and_then(|s| s.to_str())
            .map_or(false, |e| e.eq_ignore_ascii_case("gguf"))
        {
            // GGUF 매직 바이트 최소 무결성 점검 (HTML 에러 페이지 다운로드 차단)
            let mut f = std::fs::File::open(&part_path)?;
            let mut magic = [0u8; 4];
            if f.read_exact(&mut magic).is_err() || &magic != b"GGUF" {
                let _ = tokio::fs::remove_file(&part_path).await;
                last_err = Some(anyhow::anyhow!(
                    "GGUF 헤더 손상 ({}): 미러에서 올바른 모델 파일을 받지 못했습니다.",
                    url
                ));
                existing_len = 0;
                continue;
            }
        }

        tokio::fs::rename(&part_path, &final_path).await?;
        return Ok(final_path);
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("모든 다운로드 미러 실패")))
        .context("ERR_DOWNLOAD_NETWORK")
}

/// 모델 명세 전체(멀티 파일/샤드/공용 토크나이저 포함) 이어받기 다운로드
pub async fn download_model_spec(
    client: &reqwest::Client,
    spec: &ModelSpec,
    models_root: &Path,
    cancel: &CancellationToken,
    mut on_progress: impl FnMut(DownloadProgressEvent),
) -> Result<u64> {
    if spec.is_builtin || spec.files.is_empty() {
        return Ok(0);
    }

    let total_files = spec.files.len();
    let total_expected: u64 = spec.files.iter().map(|f| f.size_bytes).sum();

    // 아직 받지 않은 잔여 바이트 기준 1.5x 디스크 여유 검증
    let mut remaining_bytes = 0u64;
    for f in &spec.files {
        let p = models_root.join(&f.relative_path);
        if !p.exists() {
            let part_len = tokio::fs::metadata(make_part_path(&p))
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            remaining_bytes += f.size_bytes.saturating_sub(part_len);
        }
    }
    check_free_disk_space(models_root, remaining_bytes)?;

    let mut completed_prefix_bytes = 0u64;
    let started = Instant::now();
    let mut last_emit = Instant::now();
    let mut last_bytes_snapshot = 0u64;

    for (idx, fspec) in spec.files.iter().enumerate() {
        let mut file_done = 0u64;
        let path = download_file_resumable(
            client,
            fspec,
            models_root,
            cancel,
            |cur, file_total| {
                file_done = cur;
                let agg_done = completed_prefix_bytes + cur;
                let agg_total = total_expected.max(completed_prefix_bytes + file_total);
                let now = Instant::now();
                let dt = now.duration_since(last_emit).as_secs_f64();
                if dt >= 0.25 || cur >= file_total {
                    let speed = if dt > 0.01 {
                        (agg_done.saturating_sub(last_bytes_snapshot) as f64 / 1_048_576.0) / dt
                    } else {
                        let total_dt = now.duration_since(started).as_secs_f64().max(0.05);
                        (agg_done as f64 / 1_048_576.0) / total_dt
                    };
                    last_emit = now;
                    last_bytes_snapshot = agg_done;
                    on_progress(DownloadProgressEvent {
                        model_id: spec.model_id.clone(),
                        file_index: idx + 1,
                        total_files,
                        downloaded_bytes: agg_done,
                        total_bytes: agg_total,
                        speed_mbps: (speed * 10.0).round() / 10.0,
                        stage: "downloading".into(),
                    });
                }
            },
        )
        .await?;

        let actual_len = tokio::fs::metadata(&path)
            .await
            .map(|m| m.len())
            .unwrap_or(file_done.max(fspec.size_bytes));
        completed_prefix_bytes += actual_len;
    }

    on_progress(DownloadProgressEvent {
        model_id: spec.model_id.clone(),
        file_index: total_files,
        total_files,
        downloaded_bytes: completed_prefix_bytes,
        total_bytes: completed_prefix_bytes.max(total_expected),
        speed_mbps: 0.0,
        stage: "completed".into(),
    });
    Ok(completed_prefix_bytes)
}

/// 모델 파일 안전 삭제 (다른 설치 모델과 공유 중인 토크나이저 등은 보존)
pub fn delete_model_files(
    target: &ModelSpec,
    models_root: &Path,
    all_specs: &[ModelSpec],
) -> Result<u64> {
    let mut shared_paths: HashSet<String> = HashSet::new();
    for other in all_specs {
        if other.model_id == target.model_id {
            continue;
        }
        let other_installed = !other.files.is_empty()
            && other
                .files
                .iter()
                .all(|f| models_root.join(&f.relative_path).exists());
        if other_installed {
            for f in &other.files {
                shared_paths.insert(f.relative_path.clone());
            }
        }
    }

    let mut freed = 0u64;
    for f in &target.files {
        if shared_paths.contains(&f.relative_path) {
            continue;
        }
        let p = models_root.join(&f.relative_path);
        for candidate in [p.clone(), make_part_path(&p)] {
            if candidate.exists() {
                if let Ok(meta) = std::fs::metadata(&candidate) {
                    freed += meta.len();
                }
                let _ = std::fs::remove_file(&candidate);
            }
        }
    }
    Ok(freed)
}

/// Windows GPU 가속팩(Vulkan/CUDA) 및 구형 non-AVX2 CPU 팩 카탈로그
pub fn catalog_engine_packs(engines_root: &Path) -> Vec<EnginePackInfo> {
    let packs = vec![
        EnginePackInfo {
            pack_id: "llama_vulkan".into(),
            display_name: "llama.cpp Vulkan GPU 가속팩 (AMD · Intel · NVIDIA 공용)".into(),
            engine_subdir: "llama-vulkan".into(),
            target_device: "vulkan".into(),
            primary_binary: "llama-server.exe".into(),
            est_size_mb: 48,
            description: "AMD Radeon · Intel Arc · NVIDIA GPU에서 대본 분석(LLM)을 Vulkan으로 가속합니다.".into(),
            zip_urls: vec![
                "https://github.com/ggml-org/llama.cpp/releases/download/b13171/llama-b13171-bin-win-vulkan-x64.zip".into(),
            ],
            installed: false,
        },
        EnginePackInfo {
            pack_id: "llama_cuda".into(),
            display_name: "llama.cpp NVIDIA CUDA 12.4 가속팩 (RTX/GTX 추천)".into(),
            engine_subdir: "llama-cuda".into(),
            target_device: "cuda".into(),
            primary_binary: "llama-server.exe".into(),
            est_size_mb: 340,
            description: "NVIDIA CUDA GPU에서 대본 분석(LLM)을 최고 속도로 가속합니다 (CUDA 런타임 DLL 포함).".into(),
            zip_urls: vec![
                "https://github.com/ggml-org/llama.cpp/releases/download/b13171/llama-b13171-bin-win-cuda-12.4-x64.zip".into(),
                "https://github.com/ggml-org/llama.cpp/releases/download/b13171/cudart-llama-bin-win-cuda-12.4-x64.zip".into(),
            ],
            installed: false,
        },
        EnginePackInfo {
            pack_id: "crispasr_vulkan".into(),
            display_name: "CrispASR Vulkan GPU 가속팩 (TTS · 발음 검수 가속)".into(),
            engine_subdir: "crispasr-vulkan".into(),
            target_device: "vulkan".into(),
            primary_binary: "crispasr.exe".into(),
            est_size_mb: 45,
            description: "Supertonic 3 · Qwen3-TTS · Cohere Transcribe 2를 Vulkan GPU로 가속합니다.".into(),
            zip_urls: vec![
                "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.59/crispasr-windows-x86_64-vulkan.zip".into(),
            ],
            installed: false,
        },
        EnginePackInfo {
            pack_id: "crispasr_cuda".into(),
            display_name: "CrispASR NVIDIA CUDA 가속팩 (TTS · 발음 검수 최고속)".into(),
            engine_subdir: "crispasr-cuda".into(),
            target_device: "cuda".into(),
            primary_binary: "crispasr.exe".into(),
            est_size_mb: 220,
            description: "NVIDIA GPU에서 Qwen3-TTS · Supertonic 3 · Cohere ASR을 CUDA로 가속합니다.".into(),
            zip_urls: vec![
                "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.59/crispasr-windows-x86_64-cuda.zip".into(),
            ],
            installed: false,
        },
        EnginePackInfo {
            pack_id: "crispasr_legacy_cpu".into(),
            display_name: "구형 CPU 호환팩 (non-AVX2 / SSE2 안전 빌드)".into(),
            engine_subdir: "crispasr-cpu-legacy".into(),
            target_device: "cpu_legacy".into(),
            primary_binary: "crispasr.exe".into(),
            est_size_mb: 28,
            description: "AVX2가 없는 구형 Intel/AMD PC에서도 크래시 없이 Supertonic 3 · Cohere ASR을 실행합니다.".into(),
            zip_urls: vec![
                "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.59/crispasr-windows-x86_64-cpu-legacy.zip".into(),
            ],
            installed: false,
        },
    ];

    packs
        .into_iter()
        .map(|mut p| {
            p.installed = engines_root
                .join(&p.engine_subdir)
                .join(&p.primary_binary)
                .exists();
            p
        })
        .collect()
}

/// 현재 PC 하드웨어 프로파일 및 연산 정책에 맞춰 자동 설치해야 할 필수 엔진 팩 ID 목록 결정
/// - 표준 CPU 전용 PC는 앱 번들(llama-cpu, crispasr-cpu, ffmpeg)에 이미 포함 → 빈 목록 반환
/// - 구형 non-AVX2 CPU → crispasr_legacy_cpu 자동 설치
/// - NVIDIA CUDA GPU (VRAM 4GB+ 또는 Cuda 정책) → llama_cuda + crispasr_cuda 자동 설치
/// - AMD/Intel Vulkan GPU (VRAM 4GB+ 또는 Vulkan 정책) → llama_vulkan + crispasr_vulkan 자동 설치
pub fn recommended_engine_pack_ids(
    profile: &ab_core::types::SystemProfile,
    policy: ab_core::types::ComputeDevicePolicy,
) -> Vec<String> {
    use ab_core::types::ComputeDevicePolicy;

    if !profile.has_avx2 {
        return vec!["crispasr_legacy_cpu".to_string()];
    }

    match policy {
        ComputeDevicePolicy::CpuOnly => Vec::new(),
        ComputeDevicePolicy::Cuda => {
            if profile.gpu.supports_cuda {
                vec!["llama_cuda".to_string(), "crispasr_cuda".to_string()]
            } else {
                Vec::new()
            }
        }
        ComputeDevicePolicy::Vulkan => {
            if profile.gpu.supports_vulkan {
                vec!["llama_vulkan".to_string(), "crispasr_vulkan".to_string()]
            } else {
                Vec::new()
            }
        }
        ComputeDevicePolicy::Auto => {
            if profile.gpu.vram_gb >= 4.0 && profile.gpu.supports_cuda {
                vec!["llama_cuda".to_string(), "crispasr_cuda".to_string()]
            } else if profile.gpu.vram_gb >= 4.0 && profile.gpu.supports_vulkan {
                vec!["llama_vulkan".to_string(), "crispasr_vulkan".to_string()]
            } else {
                Vec::new()
            }
        }
    }
}

/// GPU / 구형 CPU 엔진 가속팩 1클릭 다운로드 및 격리 폴더 압축 해제
pub async fn download_and_extract_engine_pack(
    client: &reqwest::Client,
    pack: &EnginePackInfo,
    engines_root: &Path,
    cancel: &CancellationToken,
    mut on_progress: impl FnMut(DownloadProgressEvent),
) -> Result<PathBuf> {
    let target_dir = engines_root.join(&pack.engine_subdir);
    tokio::fs::create_dir_all(&target_dir).await?;
    let tmp_dir = engines_root.join("_pack_tmp").join(&pack.pack_id);
    tokio::fs::create_dir_all(&tmp_dir).await?;

    let total_zips = pack.zip_urls.len();
    for (idx, url) in pack.zip_urls.iter().enumerate() {
        let zip_name = format!("part_{}.zip", idx + 1);
        let spec = DownloadFileSpec {
            relative_path: zip_name.clone(),
            role_tag: "engine_pack".into(),
            size_bytes: (pack.est_size_mb * 1_048_576) / (total_zips.max(1) as u64),
            sha256: "PIN_ON_RELEASE".into(),
            urls: vec![url.clone()],
        };
        let zip_path = download_file_resumable(
            client,
            &spec,
            &tmp_dir,
            cancel,
            |cur, tot| {
                on_progress(DownloadProgressEvent {
                    model_id: pack.pack_id.clone(),
                    file_index: idx + 1,
                    total_files: total_zips,
                    downloaded_bytes: cur,
                    total_bytes: tot,
                    speed_mbps: 0.0,
                    stage: "downloading".into(),
                });
            },
        )
        .await?;

        on_progress(DownloadProgressEvent {
            model_id: pack.pack_id.clone(),
            file_index: idx + 1,
            total_files: total_zips,
            downloaded_bytes: 1,
            total_bytes: 1,
            speed_mbps: 0.0,
            stage: "extracting".into(),
        });

        let td = target_dir.clone();
        let zp = zip_path.clone();
        tokio::task::spawn_blocking(move || extract_binaries_from_zip(&zp, &td)).await??;
        let _ = tokio::fs::remove_file(&zip_path).await;
    }

    let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
    on_progress(DownloadProgressEvent {
        model_id: pack.pack_id.clone(),
        file_index: total_zips,
        total_files: total_zips,
        downloaded_bytes: 1,
        total_bytes: 1,
        speed_mbps: 0.0,
        stage: "completed".into(),
    });
    Ok(target_dir)
}

/// ZIP 내부의 실행 파일(.exe)과 공존 DLL(.dll)만 안전하게 격리 엔진 디렉터리로 추출
pub fn extract_binaries_from_zip(zip_path: &Path, dest_dir: &Path) -> Result<usize> {
    std::fs::create_dir_all(dest_dir)?;
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file).context("엔진 가속팩 ZIP 열기 실패")?;
    let mut count = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let Some(fname) = Path::new(entry.name()).file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = fname.to_lowercase();
        let keep = lower.ends_with(".exe")
            || lower.ends_with(".dll")
            || lower.ends_with(".so")
            || lower.ends_with(".dylib");
        if !keep {
            continue;
        }
        let out_path = dest_dir.join(fname);
        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
        count += 1;
    }
    Ok(count)
}

pub async fn compute_file_sha256(path: &Path) -> Result<String> {
    let p = path.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<String> {
        let mut f = std::fs::File::open(&p)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex::encode(hasher.finalize()))
    })
    .await?
}

/// 커스텀 .gguf / .onnx 수동 등록 시 1초 드라이런 호환성 검증
pub fn dry_run_validate_custom_model(
    path: &Path,
    expected_role: &str,
    has_avx2: bool,
    runtime_dir: &Path,
) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "gguf" => {
            let mut f = std::fs::File::open(path)?;
            let mut header = [0u8; 8];
            f.read_exact(&mut header)
                .context("ERR_CUSTOM_MODEL_INVALID: GGUF 파일이 너무 작거나 손상되었습니다.")?;
            if &header[0..4] != b"GGUF" {
                bail!("ERR_CUSTOM_MODEL_INVALID: 올바른 GGUF 파일 헤더가 아닙니다.");
            }
            let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            if !(2..=4).contains(&version) {
                bail!(
                    "ERR_CUSTOM_MODEL_INVALID: 지원하지 않는 GGUF 버전(v{})입니다.",
                    version
                );
            }
            Ok(format!(
                "GGUF v{} 헤더 검증 통과 (역할: {})",
                version, expected_role
            ))
        }
        "onnx" => {
            let env = init_isolated_ort(runtime_dir, has_avx2)?;
            let session = ort::session::Session::builder(env)
                .map_err(|e| anyhow::anyhow!("ERR_CUSTOM_MODEL_INVALID: {}", e))?
                .with_intra_threads(1)
                .map_err(|e| anyhow::anyhow!("ERR_CUSTOM_MODEL_INVALID: {}", e))?
                .commit_from_file(path)
                .map_err(|e| {
                    anyhow::anyhow!("ERR_CUSTOM_MODEL_INVALID: ONNX 그래프 로드 실패 ({})", e)
                })?;
            let inputs: Vec<String> = session
                .inputs()
                .iter()
                .map(|i| i.name().to_string())
                .collect();
            let outputs: Vec<String> = session
                .outputs()
                .iter()
                .map(|o| o.name().to_string())
                .collect();
            Ok(format!(
                "ONNX 검증 통과 — inputs: {:?}, outputs: {:?}",
                inputs, outputs
            ))
        }
        _ => bail!("ERR_CUSTOM_MODEL_INVALID: .gguf 또는 .onnx 파일만 등록할 수 있습니다."),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    pub html_url: Option<String>,
    pub installer_download_url: Option<String>,
    pub installer_asset_name: Option<String>,
}

/// GitHub Releases API JSON에서 최신 버전·릴리스 노트·Windows x64 NSIS 설치파일 URL 추출
pub fn parse_github_release_json(val: &serde_json::Value) -> Result<GithubReleaseInfo> {
    let tag_name = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("GitHub Release 응답에 tag_name이 없습니다."))?;

    let version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let release_notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let published_at = val
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let html_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let mut installer_download_url: Option<String> = None;
    let mut installer_asset_name: Option<String> = None;
    if let Some(assets) = val.get("assets").and_then(|v| v.as_array()) {
        // 1순위: *_x64-setup.exe (NSIS 정식 설치 파일), 2순위: 임의 .exe
        let preferred = assets
            .iter()
            .find(|a| {
                a.get("name")
                    .and_then(|n| n.as_str())
                    .map_or(false, |n| n.to_lowercase().ends_with("x64-setup.exe"))
            })
            .or_else(|| {
                assets.iter().find(|a| {
                    a.get("name")
                        .and_then(|n| n.as_str())
                        .map_or(false, |n| n.to_lowercase().ends_with(".exe"))
                })
            });
        if let Some(asset) = preferred {
            installer_asset_name = asset
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            installer_download_url = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }
    }

    Ok(GithubReleaseInfo {
        version,
        tag_name,
        release_notes,
        published_at,
        html_url,
        installer_download_url,
        installer_asset_name,
    })
}

/// GitHub Releases 최신 릴리스 라이브 조회 (Tauri 서명 키 미설정 빌드에서도 즉시 동작)
pub async fn fetch_github_latest_release(repo_slug: &str) -> Result<GithubReleaseInfo> {
    let client = reqwest::Client::builder()
        .user_agent("VoxForge-RS/0.4")
        .connect_timeout(std::time::Duration::from_secs(12))
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let url = format!("https://api.github.com/repos/{}/releases/latest", repo_slug);
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("GitHub Releases API 연결 실패")?
        .error_for_status()
        .context("GitHub Releases API HTTP 오류")?;
    let val: serde_json::Value = resp.json().await?;
    parse_github_release_json(&val)
}

/// Windows NSIS 설치 파일(.exe) 스트리밍 다운로드 + PE("MZ") 매직 바이트 무결성 검증
pub async fn download_windows_installer_exe(
    url: &str,
    dest_exe_path: &Path,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    if let Some(parent) = dest_exe_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let client = build_http_client(None)?;
    let resp = client
        .get(url)
        .send()
        .await
        .context("설치 파일 다운로드 연결 실패")?
        .error_for_status()
        .context("설치 파일 HTTP 오류")?;

    let total_bytes = resp.content_length().unwrap_or(0);
    let part_path = make_part_path(dest_exe_path);
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&part_path)
        .await?;

    let mut stream = resp.bytes_stream();
    let mut downloaded = 0u64;
    let mut last_emit = Instant::now();
    while let Some(chunk) = stream.next().await {
        let data = chunk?;
        file.write_all(&data).await?;
        downloaded += data.len() as u64;
        if last_emit.elapsed().as_millis() >= 200 || (total_bytes > 0 && downloaded >= total_bytes)
        {
            last_emit = Instant::now();
            on_progress(downloaded, total_bytes.max(downloaded));
        }
    }
    file.flush().await?;
    drop(file);

    // Windows PE 실행 파일 매직 바이트("MZ") 최소 무결성 점검 (HTML 오류 페이지 실행 방지)
    let mut f = std::fs::File::open(&part_path)?;
    let mut magic = [0u8; 2];
    if f.read_exact(&mut magic).is_err() || &magic != b"MZ" {
        let _ = tokio::fs::remove_file(&part_path).await;
        bail!("다운로드한 설치 파일이 유효한 Windows 실행 파일(PE/MZ)이 아닙니다.");
    }

    tokio::fs::rename(&part_path, dest_exe_path).await?;
    on_progress(downloaded, total_bytes.max(downloaded));
    Ok(dest_exe_path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn part_path_prevents_onnx_and_onnx_data_collision() {
        let a = make_part_path(Path::new("/models/encoder.onnx"));
        let b = make_part_path(Path::new("/models/encoder.onnx_data"));
        assert_ne!(a, b);
        assert_eq!(a, PathBuf::from("/models/encoder.onnx.part"));
        assert_eq!(b, PathBuf::from("/models/encoder.onnx_data.part"));
    }

    #[test]
    fn gguf_dry_run_accepts_valid_and_rejects_bad_magic() {
        let tmp = std::env::temp_dir().join(format!("vof_dl_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let good = tmp.join("good.gguf");
        let mut bytes = Vec::from(*b"GGUF");
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 32]);
        std::fs::write(&good, bytes).unwrap();

        let ok = dry_run_validate_custom_model(&good, "LlmAnalysis", true, &tmp).unwrap();
        assert!(ok.contains("GGUF v3"));

        let bad = tmp.join("bad.gguf");
        std::fs::write(&bad, b"NOT_GGUF_HEADER").unwrap();
        assert!(dry_run_validate_custom_model(&bad, "LlmAnalysis", true, &tmp).is_err());

        // Non-AVX2 CPU rejects ONNX cleanly instead of crashing
        let fake_onnx = tmp.join("m.onnx");
        std::fs::write(&fake_onnx, b"fake").unwrap();
        let err = dry_run_validate_custom_model(&fake_onnx, "TtsMain", false, &tmp).unwrap_err();
        assert!(err.to_string().contains("ERR_NO_AVX2_LEGACY_CPU"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extracts_only_binaries_and_dlls_from_engine_pack_zip() {
        let tmp = std::env::temp_dir().join(format!("vof_pack_zip_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let zpath = tmp.join("pack.zip");
        {
            let f = std::fs::File::create(&zpath).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("nested/llama-server.exe", opts).unwrap();
            zw.write_all(b"MZ_FAKE").unwrap();
            zw.start_file("nested/ggml-vulkan.dll", opts).unwrap();
            zw.write_all(b"DLL_FAKE").unwrap();
            zw.start_file("nested/README.txt", opts).unwrap();
            zw.write_all(b"ignore me").unwrap();
            zw.finish().unwrap();
        }
        let dest = tmp.join("out");
        let n = extract_binaries_from_zip(&zpath, &dest).unwrap();
        assert_eq!(n, 2);
        assert!(dest.join("llama-server.exe").exists());
        assert!(dest.join("ggml-vulkan.dll").exists());
        assert!(!dest.join("README.txt").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn recommends_required_engine_packs_by_hardware() {
        use ab_core::types::{
            ActiveComputeDevice, ComputeDevicePolicy, GpuInfo, GpuVendor, HardwareTier,
            PipelineMode, RecommendedModels, SystemProfile,
        };
        let base = |has_avx2: bool, gpu: GpuInfo| SystemProfile {
            tier: HardwareTier::TierB,
            tier_label: "test".into(),
            physical_cores: 8,
            safe_inference_threads: 6,
            has_avx2,
            has_avx512: false,
            avx2_warning: !has_avx2,
            total_ram_gb: 16.0,
            available_ram_gb: 12.0,
            ram_bandwidth_gbps: 30.0,
            is_nvme: true,
            nvme_iops: 20_000,
            gpu,
            recommended_policy: ComputeDevicePolicy::Auto,
            active_device: ActiveComputeDevice::Cpu,
            pipeline_mode: PipelineMode::SplitPipeline,
            gpu_accel_pack_available: false,
            recommended_models: RecommendedModels {
                llm_id: "qwen35_9b_q4".into(),
                tts_id: "supertonic3_onnx".into(),
                asr_id: None,
            },
            drives: vec![],
            recommended_data_root: "".into(),
            hardware_fingerprint: "fp".into(),
        };

        let legacy = base(
            false,
            GpuInfo {
                vendor: GpuVendor::None,
                name: None,
                vram_gb: 0.0,
                supports_cuda: false,
                supports_vulkan: false,
            },
        );
        assert_eq!(
            recommended_engine_pack_ids(&legacy, ComputeDevicePolicy::Auto),
            vec!["crispasr_legacy_cpu"]
        );

        let cuda = base(
            true,
            GpuInfo {
                vendor: GpuVendor::Nvidia,
                name: Some("RTX 4060".into()),
                vram_gb: 8.0,
                supports_cuda: true,
                supports_vulkan: true,
            },
        );
        assert_eq!(
            recommended_engine_pack_ids(&cuda, ComputeDevicePolicy::Auto),
            vec!["llama_cuda", "crispasr_cuda"]
        );
        assert!(recommended_engine_pack_ids(&cuda, ComputeDevicePolicy::CpuOnly).is_empty());

        let vulkan = base(
            true,
            GpuInfo {
                vendor: GpuVendor::Amd,
                name: Some("RX 7600".into()),
                vram_gb: 8.0,
                supports_cuda: false,
                supports_vulkan: true,
            },
        );
        assert_eq!(
            recommended_engine_pack_ids(&vulkan, ComputeDevicePolicy::Auto),
            vec!["llama_vulkan", "crispasr_vulkan"]
        );
    }

    #[test]
    fn parses_github_release_and_picks_nsis_setup_exe() {
        let json = serde_json::json!({
            "tag_name": "v0.4.1",
            "body": "자동 업데이트 연동 개선",
            "published_at": "2026-12-13T01:00:00Z",
            "html_url": "https://github.com/elleena3/Vof/releases/tag/v0.4.1",
            "assets": [
                {
                    "name": "checksums.txt",
                    "browser_download_url": "https://example.com/checksums.txt"
                },
                {
                    "name": "VoxForge_0.4.1_x64-setup.exe",
                    "browser_download_url": "https://github.com/elleena3/Vof/releases/download/v0.4.1/VoxForge_0.4.1_x64-setup.exe"
                }
            ]
        });
        let rel = parse_github_release_json(&json).unwrap();
        assert_eq!(rel.version, "0.4.1");
        assert_eq!(
            rel.installer_asset_name.as_deref(),
            Some("VoxForge_0.4.1_x64-setup.exe")
        );
        assert!(rel
            .installer_download_url
            .as_deref()
            .unwrap()
            .ends_with("VoxForge_0.4.1_x64-setup.exe"));
    }
}
