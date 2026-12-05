//! Bounded native process supervision. Normal/configuration exits are not restarted.
use crate::storage::save_json;

struct OwnedChild {
    child: std::process::Child,
    running: bool,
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
    process::{Command, Stdio},
    time::Duration,
};

#[derive(Serialize, Deserialize)]
struct GuardState {
    command: String,
    restarts: u64,
    status: String,
    child_pid: Option<u32>,
    last_exit: Option<i32>,
}

pub fn supervise(
    directory: &Path,
    program: &Path,
    args: &[String],
    max_restarts: u64,
) -> Result<i32, String> {
    if !program.is_absolute() || !program.is_file() || max_restarts > 100 {
        return Err("守护程序路径或重启次数无效".into());
    }
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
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
        }
    };
    if state.command != fingerprint {
        return Err("守护检查点绑定到其他启动命令，请使用新的守护目录".into());
    }
    if state.status == "restart_limit" && state.restarts >= max_restarts {
        return Err("守护累计重启额度已耗尽；请明确增加上限后继续".into());
    }
    #[cfg(target_os = "linux")]
    if state.status == "running" {
        if let Some(pid) = state.child_pid {
            if let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) {
                if stat.split(") ").nth(1).and_then(|s| s.chars().next()) != Some('Z') {
                    return Err("原守护启动的进程仍存在，已阻止重复启动".into());
                }
            }
        }
    }
    loop {
        if stopped(directory)? {
            state.status = "stopped".into();
            save_json(&path, &state).map_err(|e| e.to_string())?;
            return Ok(0);
        }
        let mut command = Command::new(program);
        crate::execution::restore_desktop_environment(&mut command);
        command.args(args).stdin(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = OwnedChild {
            child: command.spawn().map_err(|e| e.to_string())?,
            running: true,
        };
        state.child_pid = Some(child.id());
        state.status = "running".into();
        save_json(&path, &state).map_err(|e| e.to_string())?;
        let status = loop {
            if stopped(directory)? {
                #[cfg(unix)]
                {
                    unsafe extern "C" {
                        fn kill(pid: i32, signal: i32) -> i32;
                    }
                    unsafe {
                        kill(-(child.id() as i32), 9);
                    }
                }
                let _ = child.kill();
                let status = child.wait().map_err(|e| e.to_string())?;
                child.running = false;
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
        child.running = false;
        state.last_exit = status.code();
        if let Some(code) = status.code() {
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
        let backoff =
            Duration::from_millis((250u64.saturating_mul(1 << state.restarts.min(6))).min(10_000));
        std::thread::sleep(backoff);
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
    supervise(&directory, Path::new(program), &arguments, max)
}
