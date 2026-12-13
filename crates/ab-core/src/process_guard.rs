use crate::system_guards::{
    classify_sidecar_spawn_error, verify_sidecar_alive, ProcessMemorySnapshot,
};
use anyhow::Result;
use std::path::Path;

/// 부모 프로세스 비정상 종료 시 좀비 프로세스를 0건으로 차단하고
/// Windows에서는 검은 콘솔 창(CREATE_NO_WINDOW) 깜빡임을 원천 방지하는 사이드카 가드.
pub struct GuardedChild {
    #[cfg(windows)]
    process_handle: isize,
    #[cfg(windows)]
    job_handle: isize,
    #[cfg(windows)]
    pid: u32,
    #[cfg(not(windows))]
    child: std::process::Child,
}

impl GuardedChild {
    pub fn spawn(binary_path: &Path, args: &[String], work_dir: Option<&Path>) -> Result<Self> {
        Self::spawn_with_env(binary_path, args, work_dir, &[])
    }

    pub fn spawn_with_env(
        binary_path: &Path,
        args: &[String],
        work_dir: Option<&Path>,
        extra_env: &[(&str, &str)],
    ) -> Result<Self> {
        verify_sidecar_alive(binary_path)?;
        Self::spawn_platform(binary_path, args, work_dir, extra_env)
    }

    pub fn pid(&self) -> u32 {
        #[cfg(windows)]
        {
            self.pid
        }
        #[cfg(not(windows))]
        {
            self.child.id()
        }
    }

    /// 사이드카가 아직 살아 있는지 논블로킹 확인 (GPU OOM 즉시 크래시 조기 감지용)
    pub fn is_alive(&mut self) -> bool {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
            use windows_sys::Win32::System::Threading::WaitForSingleObject;
            WaitForSingleObject(self.process_handle as *mut _, 0) == WAIT_TIMEOUT
        }
        #[cfg(not(windows))]
        {
            matches!(self.child.try_wait(), Ok(None))
        }
    }

    /// 종료된 사이드카의 프로세스 종료 코드 반환 (진단용)
    pub fn exit_code(&mut self) -> Option<u32> {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Threading::GetExitCodeProcess;
            const STILL_ACTIVE: u32 = 259;
            let mut code: u32 = 0;
            if GetExitCodeProcess(self.process_handle as *mut _, &mut code) != 0
                && code != STILL_ACTIVE
            {
                return Some(code);
            }
            None
        }
        #[cfg(not(windows))]
        {
            self.child
                .try_wait()
                .ok()
                .flatten()
                .and_then(|s| s.code())
                .map(|c| c as u32)
        }
    }

    pub fn memory_snapshot(&self) -> ProcessMemorySnapshot {
        #[cfg(windows)]
        {
            crate::system_guards::query_target_process_memory(self.process_handle)
        }
        #[cfg(not(windows))]
        {
            crate::system_guards::query_target_process_memory_by_pid(self.child.id())
        }
    }

    #[cfg(not(windows))]
    fn spawn_platform(
        binary_path: &Path,
        args: &[String],
        work_dir: Option<&Path>,
        extra_env: &[(&str, &str)],
    ) -> Result<Self> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(binary_path);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        if let Some(dir) = work_dir {
            cmd.current_dir(dir);
        }
        #[cfg(target_os = "linux")]
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let child = cmd
            .spawn()
            .map_err(|e| classify_sidecar_spawn_error(&e, binary_path))?;
        Ok(Self { child })
    }

    #[cfg(windows)]
    fn spawn_platform(
        binary_path: &Path,
        args: &[String],
        work_dir: Option<&Path>,
        extra_env: &[(&str, &str)],
    ) -> Result<Self> {
        use std::collections::BTreeMap;
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::ptr::null;
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        use windows_sys::Win32::System::Threading::{
            CreateProcessW, ResumeThread, TerminateProcess, CREATE_NO_WINDOW, CREATE_SUSPENDED,
            CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
        };

        fn to_wide_null(s: &OsStr) -> Vec<u16> {
            s.encode_wide().chain(std::iter::once(0)).collect()
        }

        fn quote_win_arg(arg: &str) -> String {
            if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
                return arg.to_string();
            }
            let mut out = String::from("\"");
            let mut backslashes = 0usize;
            for ch in arg.chars() {
                if ch == '\\' {
                    backslashes += 1;
                } else if ch == '"' {
                    out.push_str(&"\\".repeat(backslashes * 2 + 1));
                    out.push('"');
                    backslashes = 0;
                } else {
                    out.push_str(&"\\".repeat(backslashes));
                    backslashes = 0;
                    out.push(ch);
                }
            }
            out.push_str(&"\\".repeat(backslashes * 2));
            out.push('"');
            out
        }

        let mut cmdline = quote_win_arg(&binary_path.to_string_lossy());
        for a in args {
            cmdline.push(' ');
            cmdline.push_str(&quote_win_arg(a));
        }
        let mut cmdline_w = to_wide_null(OsStr::new(&cmdline));
        let work_dir_w = work_dir.map(|d| to_wide_null(d.as_os_str()));

        // extra_env가 있을 때만 현재 환경 + 추가 변수를 Unicode 환경 블록으로 구성
        let env_block: Option<Vec<u16>> = if extra_env.is_empty() {
            None
        } else {
            let mut map: BTreeMap<String, String> = std::env::vars().collect();
            for (k, v) in extra_env {
                map.insert((*k).to_string(), (*v).to_string());
            }
            let mut block: Vec<u16> = Vec::new();
            for (k, v) in map {
                let entry = format!("{}={}", k, v);
                block.extend(OsStr::new(&entry).encode_wide());
                block.push(0);
            }
            block.push(0);
            Some(block)
        };

        let mut flags = CREATE_SUSPENDED | CREATE_NO_WINDOW;
        if env_block.is_some() {
            flags |= CREATE_UNICODE_ENVIRONMENT;
        }

        unsafe {
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();

            let ok = CreateProcessW(
                null(),
                cmdline_w.as_mut_ptr(),
                null(),
                null(),
                0,
                flags,
                env_block
                    .as_ref()
                    .map_or(null(), |b| b.as_ptr() as *const _),
                work_dir_w.as_ref().map_or(null(), |v| v.as_ptr()),
                &si,
                &mut pi,
            );
            if ok == 0 {
                let code = GetLastError() as i32;
                let io_err = std::io::Error::from_raw_os_error(code);
                return Err(classify_sidecar_spawn_error(&io_err, binary_path));
            }

            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                TerminateProcess(pi.hProcess, 1);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
                anyhow::bail!("CreateJobObjectW 실패");
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set_ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION) as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set_ok == 0 || AssignProcessToJobObject(job, pi.hProcess) == 0 {
                TerminateProcess(pi.hProcess, 1);
                CloseHandle(job);
                CloseHandle(pi.hThread);
                CloseHandle(pi.hProcess);
                anyhow::bail!("JobObject 바인딩 실패");
            }

            ResumeThread(pi.hThread);
            CloseHandle(pi.hThread);

            Ok(Self {
                process_handle: pi.hProcess as isize,
                job_handle: job as isize,
                pid: pi.dwProcessId,
            })
        }
    }
}

impl Drop for GuardedChild {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
            TerminateProcess(self.process_handle as *mut _, 1);
            WaitForSingleObject(self.process_handle as *mut _, 3000);
            CloseHandle(self.process_handle as *mut _);
            CloseHandle(self.job_handle as *mut _);
        }
        #[cfg(not(windows))]
        {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
