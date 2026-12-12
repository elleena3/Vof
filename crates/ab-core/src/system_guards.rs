use anyhow::{bail, Result};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// 1. OneDrive 동기화 경로 감지 (SQLite WAL 잠금 충돌 방지)
pub fn is_onedrive_managed_path(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_lowercase();
    if lower.contains("onedrive") {
        return true;
    }
    for env_key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Ok(od) = std::env::var(env_key) {
            if !od.is_empty() && lower.starts_with(&od.to_lowercase()) {
                return true;
            }
        }
    }
    false
}

/// OneDrive 제외 기본 데이터 루트 (%LOCALAPPDATA%\VoxForge 또는 ~/.local/share/voxforge)
pub fn default_safe_data_root() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.is_empty() {
                return PathBuf::from(local).join("VoxForge");
            }
        }
        PathBuf::from(r"C:\VoxForgeData")
    }
    #[cfg(not(windows))]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".local/share/voxforge");
        }
        PathBuf::from("/tmp/voxforge")
    }
}

/// 2. Defender 격리 감지: 사이드카 실행 직전 파일 생존 검증
pub fn verify_sidecar_alive(binary_path: &Path) -> Result<()> {
    if !binary_path.exists() {
        bail!(
            "ERR_DEFENDER_QUARANTINED: 엔진 파일({})을 찾을 수 없습니다. Windows 보안(Defender) 격리 여부를 확인해 주세요.",
            binary_path.display()
        );
    }
    Ok(())
}

/// Win32 오류코드 기반 Defender / C++ 런타임 누락 판별
pub fn classify_sidecar_spawn_error(err: &std::io::Error, binary_path: &Path) -> anyhow::Error {
    match err.raw_os_error() {
        Some(225) | Some(5) => anyhow::anyhow!(
            "ERR_DEFENDER_QUARANTINED: Windows 보안이 엔진({}) 실행을 차단했습니다 (OS 오류 {:?}).",
            binary_path.display(),
            err.raw_os_error()
        ),
        Some(126) | Some(-1073741515) => anyhow::anyhow!(
            "ERR_RUNTIME_DLL_MISSING: 필수 C++ 런타임 DLL이 누락되어 엔진({})을 실행할 수 없습니다.",
            binary_path.display()
        ),
        _ => anyhow::anyhow!("사이드카 실행 실패 ({}): {}", binary_path.display(), err),
    }
}

/// Defender 제외 폴더 등록용 1줄 PowerShell 명령 생성
pub fn defender_exclusion_powershell_cmd(install_dir: &Path, data_root: &Path) -> String {
    format!(
        "Add-MpPreference -ExclusionPath '{}', '{}'",
        install_dir.display(),
        data_root.display()
    )
}

/// 3. 노트북 전원·배터리 상태 조회 (20% 이하 시 자동 일시정지 트리거)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerStatus {
    pub on_ac_power: bool,
    pub battery_percent: Option<u8>,
}

pub fn query_power_status() -> PowerStatus {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut s) != 0 {
            return PowerStatus {
                on_ac_power: s.ACLineStatus == 1,
                battery_percent: if s.BatteryLifePercent <= 100 {
                    Some(s.BatteryLifePercent)
                } else {
                    None
                },
            };
        }
    }
    PowerStatus {
        on_ac_power: true,
        battery_percent: None,
    }
}

pub fn should_pause_for_battery(status: PowerStatus, threshold_pct: u8) -> bool {
    if status.on_ac_power {
        return false;
    }
    status
        .battery_percent
        .map(|pct| pct <= threshold_pct)
        .unwrap_or(false)
}

/// 4. 장시간 합성 중 Windows 자동 절전 방지 가드 (RAII)
pub struct SleepInhibitGuard;

impl SleepInhibitGuard {
    pub fn acquire() -> Self {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Power::{
                SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
            };
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        Self
    }
}

impl Drop for SleepInhibitGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// 5. 대상 프로세스(자식 엔진 포함) 메모리·스왑 압박 계측 (v2.1)
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessMemorySnapshot {
    pub working_set_mb: f64,
    pub private_usage_mb: f64,
    pub swap_backed_mb: f64,
}

#[cfg(windows)]
pub fn query_target_process_memory(process_handle: isize) -> ProcessMemorySnapshot {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        if K32GetProcessMemoryInfo(
            process_handle as *mut _,
            (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX) as *mut _,
            pmc.cb,
        ) != 0
        {
            let ws = pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
            let priv_mb = pmc.PrivateUsage as f64 / (1024.0 * 1024.0);
            return ProcessMemorySnapshot {
                working_set_mb: ws,
                private_usage_mb: priv_mb,
                swap_backed_mb: (priv_mb - ws).max(0.0),
            };
        }
    }
    ProcessMemorySnapshot::default()
}

#[cfg(not(windows))]
pub fn query_target_process_memory_by_pid(pid: u32) -> ProcessMemorySnapshot {
    // /proc/<pid>/status 에서 VmRSS / VmSwap 파싱
    let path = format!("/proc/{}/status", pid);
    let Ok(content) = std::fs::read_to_string(path) else {
        return ProcessMemorySnapshot::default();
    };
    let mut rss_kb = 0f64;
    let mut swap_kb = 0f64;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
        } else if let Some(rest) = line.strip_prefix("VmSwap:") {
            swap_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
        }
    }
    let ws = rss_kb / 1024.0;
    let sw = swap_kb / 1024.0;
    ProcessMemorySnapshot {
        working_set_mb: ws,
        private_usage_mb: ws + sw,
        swap_backed_mb: sw,
    }
}

/// 6. 로컬 HTTP 사이드카용 충돌 없는 동적 포트 할당
pub fn allocate_ephemeral_loopback_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

/// 로컬 사이드카 세션 Bearer 토큰 생성
pub fn generate_session_bearer_token() -> String {
    format!("vf_{}", Uuid::new_v4().simple())
}

/// 프로젝트 영구 삭제 대신 OS 휴지통 이동
pub fn trash_path_safe(path: &Path) -> Result<()> {
    if path.exists() {
        trash::delete(path)?;
    }
    Ok(())
}
