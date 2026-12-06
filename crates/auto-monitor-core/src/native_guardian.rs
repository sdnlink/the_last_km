//! Bounded native process supervision. Normal/configuration exits are not restarted.
use crate::storage::save_json;

struct OwnedChild {
    child: std::process::Child,
    running: bool,
    guard: crate::process_resources::ProcessGuard,
}
impl std::ops::Deref for OwnedChild {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.child
    }
}
impl std::ops::DerefMut for OwnedChild {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.child
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.running {
            let _ = self.guard.terminate(&self.child);
            #[cfg(unix)]
            {
                unsafe extern "C" {
                    fn kill(pid: i32, signal: i32) -> i32;
                }
                unsafe {
                    kill(-(self.child.id() as i32), 9);
                }
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

#[derive(Serialize, Deserialize)]
struct GuardState {
    command: String,
    restarts: u64,
    status: String,
    child_pid: Option<u32>,
    last_exit: Option<i32>,
    #[serde(default)]
    child_identity: Option<String>,
    #[serde(default)]
    options: GuardOptions,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GuardOptions {
    pub restart_delay_ms: u64,
    pub stop_timeout_ms: u64,
}
impl Default for GuardOptions {
    fn default() -> Self {
        Self {
            restart_delay_ms: 500,
            stop_timeout_ms: 30000,
        }
    }
}
impl GuardOptions {
    fn validate(self) -> Result<(), String> {
        if self.restart_delay_ms > 60000 || self.stop_timeout_ms > 600000 {
            return Err("守护退避须为 0–60000 毫秒，停止宽限须为 0–600000 毫秒".into());
        }
        Ok(())
    }
}
fn abnormal(status: std::process::ExitStatus) -> bool {
    #[cfg(windows)]
    {
        status.code().is_some_and(|c| (c as u32) >= 0xC0000000)
    }
    #[cfg(not(windows))]
    {
        status.code().is_none()
    }
}
fn stop_child(
    child: &mut OwnedChild,
    timeout: Duration,
) -> Result<std::process::ExitStatus, String> {
    if !timeout.is_zero() {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGTERM);
        }
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::Console::GenerateConsoleCtrlEvent(
                windows_sys::Win32::System::Console::CTRL_BREAK_EVENT,
                child.id(),
            );
        }
        let until = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < until {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                child.running = false;
                let _ = child.guard.terminate(&child.child);
                #[cfg(unix)]
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = child.guard.terminate(&child.child);
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let status = child.wait().map_err(|e| e.to_string())?;
    child.running = false;
    Ok(status)
}

pub fn supervise(
    directory: &Path,
    program: &Path,
    args: &[String],
    max_restarts: u64,
) -> Result<i32, String> {
    supervise_with_options(
        directory,
        program,
        args,
        max_restarts,
        GuardOptions::default(),
    )
}
pub fn supervise_with_options(
    directory: &Path,
    program: &Path,
    args: &[String],
    max_restarts: u64,
    options: GuardOptions,
) -> Result<i32, String> {
    options.validate()?;
    if !program.is_absolute() || !program.is_file() || max_restarts > 100 {
        return Err("守护程序路径或重启次数无效".into());
    }
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let canonical_directory = directory.canonicalize().map_err(|e| e.to_string())?;
    let directory = canonical_directory.as_path();
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("guardian.lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "该原生守护实例已经运行")?;
    let fingerprint =
        crate::execution_evidence::digest(json!([program, args]).to_string().as_bytes());
    let path = directory.join("guardian.json");
    let mut state = if path.exists() {
        serde_json::from_slice::<GuardState>(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
    } else {
        GuardState {
            command: fingerprint.clone(),
            restarts: 0,
            status: "starting".into(),
            child_pid: None,
            last_exit: None,
            child_identity: None,
            options,
        }
    };
    if state.command != fingerprint {
        return Err("守护检查点绑定到其他启动命令，请使用新的守护目录".into());
    }
    if state.status == "restart_limit" && state.restarts >= max_restarts {
        return Err("守护累计重启额度已耗尽；请明确增加上限后继续".into());
    }
    if state.status == "running" {
        if let Some(pid) = state.child_pid {
            let identity = crate::native_resources::process_identity(directory, pid)?;
            if identity.is_some()
                && (state.child_identity.is_none() || identity == state.child_identity)
            {
                return Err("原守护启动的进程仍存在，已阻止重复启动".into());
            }
        }
    }
    state.options = options;
    loop {
        if stopped(directory)? {
            state.status = "stopped".into();
            save_json(&path, &state).map_err(|e| e.to_string())?;
            return Ok(0);
        }
        let mut command = crate::execution::background_command(program);
        crate::execution::restore_desktop_environment(&mut command);
        command.args(args).stdin(Stdio::null());
        crate::process_resources::prepare(&mut command, Default::default())
            .map_err(|e| e.to_string())?;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::{
                CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED,
            };
            command.creation_flags(CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut spawned = command.spawn().map_err(|e| e.to_string())?;
        let guard =
            match crate::process_resources::ProcessGuard::attach(&spawned, Default::default()) {
                Ok(guard) => guard,
                Err(error) => {
                    let _ = spawned.kill();
                    let _ = spawned.wait();
                    return Err(error.to_string());
                }
            };
        let mut child = OwnedChild {
            child: spawned,
            running: true,
            guard,
        };
        state.child_pid = Some(child.id());
        state.child_identity = crate::native_resources::process_identity(directory, child.id())?;
        state.status = "running".into();
        save_json(&path, &state).map_err(|e| e.to_string())?;
        let status = loop {
            if stopped(directory)? {
                let status =
                    stop_child(&mut child, Duration::from_millis(options.stop_timeout_ms))?;
                state.status = "stopped".into();
                state.child_pid = None;
                save_json(&path, &state).map_err(|e| e.to_string())?;
                return Ok(status.code().unwrap_or(0));
            }
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        state.child_pid = None;
        #[cfg(unix)]
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        child.running = false;
        state.last_exit = status.code();
        if !abnormal(status) {
            let code = status.code().unwrap_or(1);
            state.status = if code == 0 {
                "finished".into()
            } else {
                "action_required".into()
            };
            save_json(&path, &state).map_err(|e| e.to_string())?;
            return Ok(code);
        }
        if state.restarts >= max_restarts {
            state.status = "restart_limit".into();
            save_json(&path, &state).map_err(|e| e.to_string())?;
            return Err("原生进程意外退出，累计重启次数已到上限；保留任务检查点与累计预算".into());
        }
        state.restarts += 1;
        state.status = "backoff".into();
        save_json(&path, &state).map_err(|e| e.to_string())?;
        let backoff = Duration::from_millis(
            options
                .restart_delay_ms
                .saturating_mul(1u64 << state.restarts.saturating_sub(1).min(16))
                .min(60000),
        );
        let until = std::time::Instant::now() + backoff;
        while std::time::Instant::now() < until {
            if stopped(directory)? {
                break;
            }
            std::thread::sleep(
                Duration::from_millis(20)
                    .min(until.saturating_duration_since(std::time::Instant::now())),
            );
        }
    }
}
fn stopped(directory: &Path) -> Result<bool, String> {
    let path = directory.join("guardian-control.json");
    if !path.exists() {
        return Ok(false);
    }
    let value: Value = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    Ok(value["action"] == "stop")
}
pub fn cli(args: &[std::ffi::OsString]) -> Result<i32, String> {
    let separator = args
        .iter()
        .position(|a| a == "--")
        .ok_or("guard 用法：--state-dir <目录> [--max-restarts <次数>] -- <原生程序> [参数]")?;
    let mut directory = None;
    let mut max = 3;
    let mut options = GuardOptions::default();
    let mut index = 0;
    while index < separator {
        let value = args.get(index + 1).ok_or("缺少守护参数")?;
        match args[index].to_str() {
            Some("--state-dir") => directory = Some(PathBuf::from(value)),
            Some("--max-restarts") => {
                max = value
                    .to_str()
                    .ok_or("次数无效")?
                    .parse()
                    .map_err(|_| "次数无效")?
            }
            Some("--restart-delay-ms") => {
                options.restart_delay_ms = value
                    .to_str()
                    .ok_or("退避无效")?
                    .parse()
                    .map_err(|_| "退避无效")?
            }
            Some("--stop-timeout-ms") => {
                options.stop_timeout_ms = value
                    .to_str()
                    .ok_or("宽限无效")?
                    .parse()
                    .map_err(|_| "宽限无效")?
            }
            _ => return Err("未知守护参数".into()),
        }
        index += 2;
    }
    let directory = directory.ok_or("缺少 --state-dir")?;
    let program = args.get(separator + 1).ok_or("缺少被守护程序")?;
    let arguments = args[separator + 2..]
        .iter()
        .map(|v| v.to_str().map(String::from).ok_or("原生参数编码无效"))
        .collect::<Result<Vec<_>, _>>()?;
    supervise_with_options(&directory, Path::new(program), &arguments, max, options)
}
