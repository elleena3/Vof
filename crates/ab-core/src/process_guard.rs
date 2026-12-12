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
        verify_sidecar_alive(binary_path)?;
        Self::spawn_platform(binary_path, args, work_dir)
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
    ) -> Result<Self> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        let mut cmd = Command::new(binary_path);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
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
    ) -> Result<Self> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        use windows_sys::Win32::System::Threading::{
            CreateProcessW, ResumeThread, TerminateProcess, CREATE_NO_WINDOW, CREATE_SUSPENDED,
            PROCESS_INFORMATION, STARTUPINFOW,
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
                CREATE_SUSPENDED | CREATE_NO_WINDOW,
                null(),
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
