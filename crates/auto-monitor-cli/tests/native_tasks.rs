use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
const BIN: &str = env!("CARGO_BIN_EXE_auto-monitor-cli");
#[test]
fn continue_without_an_open_console_actually_runs_the_pending_task() {
    let dir = Directory::new();
    let input = dir.0.join("input.json");
    fs::write(&input,json!({"name":"独立恢复","modules":[{"name":"版本检查","program":BIN,"cwd":dir.0,"args":["--version"]}]}).to_string()).unwrap();
    let created = dir
        .command("create")
        .arg("--file")
        .arg(input)
        .output()
        .unwrap();
    assert!(created.status.success());
    let task: Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = task["id"].as_str().unwrap();
    let continued = Command::new(BIN)
        .args(["continue", "--data-dir"])
        .arg(dir.0.join("data"))
        .args(["--task", id])
        .output()
        .unwrap();
    assert!(
        continued.status.success(),
        "{}",
        String::from_utf8_lossy(&continued.stderr)
    );
    let rows: Value = serde_json::from_slice(&continued.stdout).unwrap();
    assert_eq!(rows[0]["status"], "Succeeded");
    let repeated = dir
        .command("continue")
        .args(["--task", id])
        .output()
        .unwrap();
    assert!(repeated.status.success());
    let rows: Value = serde_json::from_slice(&repeated.stdout).unwrap();
    assert_eq!(rows[0]["modules"][0]["attempt"], 1);
}
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "native-cli-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn command(&self, action: &str) -> Command {
        let mut command = Command::new(BIN);
        command
            .args(["tasks", action, "--data-dir"])
            .arg(self.0.join("data"));
        command
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn native_task_cli_creates_executes_reopens_and_reads_logs() {
    let dir = Directory::new();
    let input = dir.0.join("input.json");
    fs::write(&input, json!({"name":"原生命令", "modules":[{"name":"版本检查", "program":BIN,"cwd":dir.0,"args":["--version"]}]}).to_string()).unwrap();
    let created = dir
        .command("create")
        .arg("--file")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let created: Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created["id"].as_str().unwrap();
    let run = dir.command("run").args(["--task", id]).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout).contains("auto-monitor-cli 0.1.0"));
    let listed = dir.command("list").output().unwrap();
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed[0]["status"], "Succeeded");
    let logs = dir
        .command("logs")
        .args(["--task", id, "--module", "module-1"])
        .output()
        .unwrap();
    let logs: Value = serde_json::from_slice(&logs.stdout).unwrap();
    let bytes: Vec<u8> = serde_json::from_value(logs["stdout"].clone()).unwrap();
    assert_eq!(bytes, run.stdout);
    // Already completed commands never execute again through task resume.
    assert!(!dir
        .command("run")
        .args(["--task", id])
        .output()
        .unwrap()
        .status
        .success());
}
#[test]
fn invalid_native_options_do_not_create_a_store() {
    let dir = Directory::new();
    for action in ["create", "run", "logs", "invalid"] {
        assert!(!dir.command(action).output().unwrap().status.success());
    }
    assert!(!dir.0.join("data").exists());
    assert!(!dir
        .command("list")
        .args(["--task", "x"])
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn native_watch_filters_the_selected_task_without_acquiring_a_write_lock() {
    let dir = Directory::new();
    let input = dir.0.join("input.json");
    fs::write(&input,json!({"name":"观察任务","modules":[{"name":"版本","program":BIN,"cwd":dir.0,"args":["--version"]}]}).to_string()).unwrap();
    for _ in 0..2 {
        assert!(dir
            .command("create")
            .arg("--file")
            .arg(&input)
            .output()
            .unwrap()
            .status
            .success());
    }
    let _open_session =
        auto_monitor_core::console_session::Session::open(&dir.0.join("data"), &[], vec![])
            .unwrap();
    for action in ["status", "watch"] {
        let mut command = Command::new(BIN);
        command
            .args([action, "--data-dir"])
            .arg(dir.0.join("data"))
            .args(["--task", "task-2"]);
        if action == "watch" {
            command.args(["--iterations", "2", "--interval-ms", "100"]);
        }
        let result = command.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let tasks: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(tasks.as_array().unwrap().len(), 1);
        assert_eq!(tasks[0]["id"], "task-2");
    }
    let invalid = Command::new(BIN)
        .args(["watch", "--data-dir"])
        .arg(dir.0.join("data"))
        .args(["--task", "missing", "--iterations", "1"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("任务不存在"));
}
