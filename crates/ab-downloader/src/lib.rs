use ab_core::types::DownloadFileSpec;
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use reqwest::header::RANGE;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgressEvent {
    pub model_id: String,
    pub file_index: usize,
    pub total_files: usize,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_mbps: f64,
    pub stage: String,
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
        .connect_timeout(std::time::Duration::from_secs(15));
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

/// 멀티파일 HTTP Range 이어받기 + 미러 폴백 + 스트리밍 SHA-256 검증
pub async fn download_file_resumable(
    client: &reqwest::Client,
    spec: &DownloadFileSpec,
    dest_root: &Path,
    cancel: &CancellationToken,
    mut on_bytes: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let final_path = dest_root.join(&spec.relative_path);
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
            on_bytes(downloaded, spec.size_bytes.max(downloaded));
        }
        file.flush().await?;
        drop(file);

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
        }
        tokio::fs::rename(&part_path, &final_path).await?;
        return Ok(final_path);
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("모든 다운로드 미러 실패")))
        .context("ERR_DOWNLOAD_NETWORK")
}

pub async fn compute_file_sha256(path: &Path) -> Result<String> {
    let p = path.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<String> {
        use std::io::Read;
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
            use std::io::Read;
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
