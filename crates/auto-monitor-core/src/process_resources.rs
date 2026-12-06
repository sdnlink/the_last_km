//! Native child limits. No shell, Python wrapper, or changes to the parent's limits.
use std::{
    io,
    process::{Child, Command},
};

#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessLimits {
    pub memory_bytes: u64,
    pub file_bytes: u64,
}
impl ProcessLimits {
    pub fn validate(self) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        if self.memory_bytes > 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "macOS 尚不支持进程内存硬上限；请设为 0，单文件上限仍可使用",
            ));
        }
        #[cfg(windows)]
        if self.file_bytes > 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Windows 尚不支持单文件硬上限；请设为 0",
            ));
        }
        #[cfg(not(any(unix, windows)))]
        if self.memory_bytes > 0 || self.file_bytes > 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "当前系统尚不支持进程资源硬上限",
            ));
        }
        Ok(())
    }
}
pub(crate) fn prepare(command: &mut Command, limits: ProcessLimits) -> io::Result<()> {
    limits.validate()?;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Only async-signal-safe syscalls run between fork and exec.
        unsafe {
            command.pre_exec(move || {
                for (kind, value) in [
                    (libc::RLIMIT_AS, limits.memory_bytes),
                    (libc::RLIMIT_FSIZE, limits.file_bytes),
                ] {
                    if value == 0 {
                        continue;
                    }
                    let mut old = std::mem::zeroed::<libc::rlimit>();
                    if libc::getrlimit(kind, &mut old) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    let requested = value as libc::rlim_t;
                    let bound = if old.rlim_max == libc::RLIM_INFINITY {
                        requested
                    } else {
                        requested.min(old.rlim_max)
                    };
                    let next = libc::rlimit {
                        rlim_cur: bound,
                        rlim_max: bound,
                    };
                    if libc::setrlimit(kind, &next) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(
            windows_sys::Win32::System::Threading::CREATE_SUSPENDED
                | windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
        );
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) struct ProcessGuard;
#[cfg(not(windows))]
impl ProcessGuard {
    pub(crate) fn attach(_child: &Child, _limits: ProcessLimits) -> io::Result<Self> {
        Ok(Self)
    }
    pub(crate) fn terminate(&self, _child: &Child) -> io::Result<()> {
        Ok(())
    }
}
#[cfg(windows)]
pub(crate) struct ProcessGuard(windows_sys::Win32::Foundation::HANDLE);
// Job handles are owned, non-inheritable kernel handles and may move to their owner thread.
#[cfg(windows)]
unsafe impl Send for ProcessGuard {}
#[cfg(windows)]
impl Drop for ProcessGuard {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}
#[cfg(windows)]
impl ProcessGuard {
    pub(crate) fn attach(child: &Child, limits: ProcessLimits) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{
            Foundation::*,
            System::{Diagnostics::ToolHelp::*, JobObjects::*, Threading::*},
        };
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(handle);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if limits.memory_bytes > 0 {
                info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
                info.ProcessMemoryLimit = usize::try_from(limits.memory_bytes).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidInput, "进程内存上限超过本机范围")
                })?;
            }
            if SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
            ) == 0
                || AssignProcessToJobObject(handle, child.as_raw_handle()) == 0
            {
                return Err(io::Error::last_os_error());
            }
            // The child has never run. Assign it before resuming so descendants cannot escape the Job.
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut entry = THREADENTRY32 {
                dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            let mut found = Thread32First(snapshot, &mut entry) != 0;
            let mut resumed = false;
            while found {
                if entry.th32OwnerProcessID == child.id() {
                    let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                    if !thread.is_null() {
                        resumed = ResumeThread(thread) != u32::MAX;
                        CloseHandle(thread);
                    }
                    break;
                }
                found = Thread32Next(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            if !resumed {
                return Err(io::Error::other("无法恢复已登记到 Job 的子进程"));
            }
            Ok(job)
        }
    }
    pub(crate) fn terminate(&self, _child: &Child) -> io::Result<()> {
        if unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0, 1) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}
