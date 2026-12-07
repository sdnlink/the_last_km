//! Bounded native process supervision. Normal/configuration exits are not restarted.
use crate::{
    native_lifecycle::{self, ExitIntent},
    native_service_upgrade as upgrade,
    storage::save_json,
};

struct OwnedChild {
    child: std::process::Child,
    running: bool,
    guard: crate::process_resources::ProcessGuard,
    readers: Vec<std::thread::JoinHandle<Result<(), String>>>,
    lifecycle: (PathBuf, String),
    handoff_saved: Option<bool>,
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
        if !self.readers.is_empty() {
            let _ = self.guard.terminate(&self.child);
            #[cfg(unix)]
            unsafe {
                libc::kill(-(self.child.id() as i32), libc::SIGKILL);
            }
            let _ = finish_logs(self);
        }
    }
}
fn finish_logs(child: &mut OwnedChild) -> Result<(), String> {
    for thread in child.readers.drain(..) {
        thread.join().map_err(|_| "服务诊断读取线程异常退出")??;
    }
    Ok(())
}
fn collect_output(
    mut input: impl std::io::Read + Send + 'static,
    mut log: crate::native_retention::LogFile,
) -> std::thread::JoinHandle<Result<(), String>> {
    std::thread::spawn(move || {
        use std::io::Write;
        let mut buffer = [0; 8192];
        loop {
            let count = input.read(&mut buffer).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            log.write_all(&buffer[..count]).map_err(|e| e.to_string())?;
        }
        log.sync_all().map_err(|e| e.to_string())
    })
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
    #[serde(default)]
    program: PathBuf,
    #[serde(default)]
    controller_program: PathBuf,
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
    intent: ExitIntent,
) -> Result<std::process::ExitStatus, String> {
    let cooperative = native_lifecycle::request_child(
        &child.lifecycle.0,
        child.id(),
        &child.lifecycle.1,
        intent,
    )?;
    if !timeout.is_zero() {
        #[cfg(unix)]
        if !cooperative {
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGTERM);
            }
        }
        #[cfg(windows)]
        if !cooperative {
            unsafe {
                windows_sys::Win32::System::Console::GenerateConsoleCtrlEvent(
                    windows_sys::Win32::System::Console::CTRL_BREAK_EVENT,
                    child.id(),
                );
            }
        }
        let until = std::time::Instant::now() + timeout;
        while std::time::Instant::now() < until {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                child.handoff_saved = cooperative.then(|| {
                    native_lifecycle::saved(
                        &child.lifecycle.0,
                        child.id(),
                        &child.lifecycle.1,
                        intent,
                    )
                });
                child.running = false;
                let _ = child.guard.terminate(&child.child);
                #[cfg(unix)]
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                finish_logs(child)?;
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    child.handoff_saved = cooperative.then_some(false);
    let _ = child.guard.terminate(&child.child);
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let status = child.wait().map_err(|e| e.to_string())?;
    child.running = false;
    finish_logs(child)?;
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
            program: program.into(),
            controller_program: std::env::current_exe().map_err(|e| e.to_string())?,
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
    if state.child_pid.is_some() {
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
    state.program = program.into();
    state.controller_program = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut pending = upgrade::active(directory)?.filter(|row| !upgrade::terminal(row));
    if let Some(record) = pending.as_mut() {
        if record["phase"] != "queued" {
            record["recovery_reason"] = json!("Guardian 在升级期间中断，恢复旧程序后再接续");
            upgrade::restore(directory, record)?;
        }
    }

    loop {
        if stopped(directory)? {
            if let Some(record) = pending.as_mut() {
                if record["phase"] != "queued" {
                    upgrade::restore(directory, record)?;
                }
                upgrade::phase(directory, record, "stopped")?;
            }
            state.child_pid = None;
            state.status = "stopped".into();
            save_json(&path, &state).map_err(|e| e.to_string())?;
            return Ok(0);
        }
        if let Some(record) = pending.as_mut() {
            if record["phase"] == "queued" {
                if let Err(error) = upgrade::install(directory, record, program) {
                    record["failure"] = json!(error);
                    upgrade::restore(directory, record)?;
                }
            }
        }
        let instance = upgrade::instance(directory);
        let outputs = pending
            .as_mut()
            .map(|record| upgrade::diagnostics(directory, record, &instance))
            .transpose()?;
        let mut child = match spawn_child(program, args, directory, &instance, outputs) {
            Ok(child) => child,
            Err(error) => {
                if let Some(record) = pending.as_mut() {
                    if record["phase"] == "rollback_probing" {
                        record["recovery_error"] = json!(error);
                    } else {
                        record["failure"] = json!(error);
                    }
                    if record["phase"] == "probing" || record["phase"] == "installing" {
                        upgrade::restore(directory, record)?;
                        continue;
                    }
                    upgrade::phase(directory, record, "recovery_failed")?;
                }
                return Err(error);
            }
        };
        let started = std::time::Instant::now();
        state.child_pid = Some(child.id());
        state.child_identity = crate::native_resources::process_identity(directory, child.id())?;
        state.status = "running".into();
        save_json(&path, &state).map_err(|e| e.to_string())?;
        let status = loop {
            if stopped(directory)? {
                let status = stop_child(
                    &mut child,
                    Duration::from_millis(options.stop_timeout_ms),
                    ExitIntent::Stop,
                )?;
                if let Some(record) = pending.as_mut() {
                    if !upgrade::terminal(record) {
                        if record["phase"] != "queued" {
                            upgrade::restore(directory, record)?;
                        }
                        upgrade::phase(directory, record, "stopped")?;
                    }
                }
                state.status = "stopped".into();
                state.child_pid = None;
                save_json(&path, &state).map_err(|e| e.to_string())?;
                return Ok(status.code().unwrap_or(0));
            }
            if let Some(record) = pending.as_mut() {
                let rollback = record["phase"] == "rollback_probing";
                if started.elapsed() >= Duration::from_millis(500)
                    && child.try_wait().map_err(|e| e.to_string())?.is_none()
                    && upgrade::healthy(record, child.id(), &instance)
                {
                    if !rollback {
                        upgrade::verify_installed(record, program)?;
                    }
                    record["health"] =
                        json!({"pid":child.id(),"instance":instance,"observed_at":upgrade::now()});
                    upgrade::phase(
                        directory,
                        record,
                        if rollback { "rolled_back" } else { "ready" },
                    )?;
                    pending = None;
                } else if started.elapsed() >= upgrade::timeout(record)
                    || child.try_wait().map_err(|e| e.to_string())?.is_some()
                {
                    let observed = child.try_wait().map_err(|e| e.to_string())?;
                    let key = if rollback {
                        "recovery_exit"
                    } else {
                        "startup_exit"
                    };
                    record[key] = json!({"code":observed.and_then(|status|status.code()),"status":observed.map(|status|status.to_string()),"health_timeout":observed.is_none()});
                    stop_child(&mut child, Duration::ZERO, ExitIntent::Stop)?;
                    state.child_pid = None;
                    state.status = "upgrading".into();
                    save_json(&path, &state).map_err(|e| e.to_string())?;
                    if rollback {
                        record["recovery_error"] = json!("旧程序恢复后的进程或 HTTP 健康核验失败");
                        upgrade::phase(directory, record, "recovery_failed")?;
                        return Err("旧程序恢复后仍未通过健康核验，已停止重试并保留证据".into());
                    }
                    record["failure"] = json!("新程序未通过对应子进程的 HTTP 健康核验");
                    upgrade::restore(directory, record)?;
                    break None;
                }
            } else if let Some(mut record) =
                upgrade::active(directory)?.filter(|row| !upgrade::terminal(row))
            {
                upgrade::phase(directory, &mut record, "stopping")?;
                stop_child(
                    &mut child,
                    Duration::from_millis(options.stop_timeout_ms),
                    ExitIntent::Restart,
                )?;
                state.child_pid = None;
                state.status = "upgrading".into();
                save_json(&path, &state).map_err(|e| e.to_string())?;
                let installation = if child.handoff_saved == Some(false) {
                    Err("原程序未确认检查点已保存，保留原程序并恢复启动".into())
                } else {
                    upgrade::install(directory, &mut record, program)
                };
                if let Err(error) = installation {
                    record["failure"] = json!(error);
                    upgrade::restore(directory, &mut record)?;
                }
                pending = Some(record);
                break None;
            }
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break Some(status);
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let Some(status) = status else {
            continue;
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
fn spawn_child(
    program: &Path,
    args: &[String],
    directory: &Path,
    instance: &str,
    outputs: Option<(
        crate::native_retention::LogFile,
        crate::native_retention::LogFile,
    )>,
) -> Result<OwnedChild, String> {
    let mut command = crate::execution::background_command(program);
    crate::execution::restore_desktop_environment(&mut command);
    command
        .args(args)
        .stdin(Stdio::null())
        .env("AUTO_MONITOR_SERVICE_INSTANCE", instance)
        .env("AUTO_MONITOR_SERVICE_CONTROL_DIR", directory);
    if outputs.is_some() {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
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
    let guard = match crate::process_resources::ProcessGuard::attach(&spawned, Default::default()) {
        Ok(guard) => guard,
        Err(error) => {
            let _ = spawned.kill();
            let _ = spawned.wait();
            return Err(error.to_string());
        }
    };
    let mut readers = vec![];
    if let Some((stdout, stderr)) = outputs {
        readers.push(collect_output(
            spawned.stdout.take().ok_or("服务 stdout 缺失")?,
            stdout,
        ));
        readers.push(collect_output(
            spawned.stderr.take().ok_or("服务 stderr 缺失")?,
            stderr,
        ));
    }
    Ok(OwnedChild {
        child: spawned,
        running: true,
        guard,
        readers,
        lifecycle: (directory.into(), instance.into()),
        handoff_saved: None,
    })
}
pub(crate) fn stopped(directory: &Path) -> Result<bool, String> {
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
