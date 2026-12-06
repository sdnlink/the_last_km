use auto_monitor_core::{
    console_session::{CreateTask, ModuleEvent, Session},
    ModuleStatus, RunStatus,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "native-lifecycle-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "child process used by native lifecycle tests"]
fn native_command_fixture() {
    #[cfg(windows)]
    unsafe {
        assert!(
            windows_sys::Win32::System::Console::GetConsoleWindow().is_null(),
            "后台任务不能创建控制台窗口"
        );
    }
    fs::write("started", b"started").unwrap();
    io::stdout()
        .write_all(b"native \xe4\xb8\xad\xe6\x96\x87\xff")
        .unwrap();
    io::stdout().flush().unwrap();
    io::stderr().write_all(b"error \xfe").unwrap();
    io::stderr().flush().unwrap();
    let started = Instant::now();
    while Path::new("wait").exists() && !Path::new("release").exists() {
        assert!(started.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(10));
    }
    fs::write("finished", "finished").unwrap();
    std::process::exit(if Path::new("fail").exists() { 7 } else { 0 });
}

fn input(directories: &[&Path]) -> CreateTask {
    serde_json::from_value(json!({"name": "跨平台任务", "modules": directories.iter().enumerate().map(|(i, dir)| json!({
        "name": format!("模块{i}"), "program": std::env::current_exe().unwrap(), "cwd": dir,
        "args": ["--ignored", "--exact", "native_command_fixture", "--nocapture", "--quiet"]
    })).collect::<Vec<_>>()})).unwrap()
}

fn wait_for(path: &Path) {
    let start = Instant::now();
    while !path.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{} not created",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn external_continue_is_consumed_once_by_the_existing_console_session() {
    let root = Directory::new();
    let work = Directory::new();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let task = session.create_task(input(&[&work.0])).unwrap();
    let id = task["id"].as_str().unwrap();
    let _listener = session.control_listener(|_| {});
    Session::request_control(&root.0, id, "continue").unwrap();
    wait_for(&work.0.join("finished"));
    let until = Instant::now() + Duration::from_secs(5);
    while session.tasks()[0].status != RunStatus::Succeeded {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(session.list_tasks()[0]["modules"][0]["attempt"], 1);
    assert!(!root
        .0
        .join("native-control")
        .join(format!("{id}.resume"))
        .exists());
    Session::request_control(&root.0, id, "continue").unwrap();
    assert!(!root
        .0
        .join("native-control")
        .join(format!("{id}.json"))
        .exists());
}

#[test]
fn a_crashed_claim_is_restored_and_a_newer_stop_request_remains_effective() {
    let root = Directory::new();
    let work = Directory::new();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let task = session.create_task(input(&[&work.0])).unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    drop(session);
    fs::create_dir_all(root.0.join("native-control")).unwrap();
    let path = root.0.join("native-control").join(format!("{id}.json"));
    let claimed = path.with_extension("resume");
    fs::write(&claimed, "{\"action\":\"continue\"}").unwrap();
    fs::write(&path, "{\"action\":\"stop\"}").unwrap();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let _listener = session.control_listener(|_| {});
    assert!(!claimed.exists());
    assert_eq!(
        auto_monitor_core::control::read_control(&path).unwrap(),
        Some(auto_monitor_core::control::ControlAction::Stop)
    );
    assert!(!work.0.join("started").exists());
    Session::request_control(&root.0, &id, "continue").unwrap();
    wait_for(&work.0.join("finished"));
    let until = Instant::now() + Duration::from_secs(5);
    while session.tasks()[0].status != RunStatus::Succeeded {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn pause_reopen_resume_preserves_completed_work_and_binary_logs() {
    let root = Directory::new();
    let first = Directory::new();
    let second = Directory::new();
    fs::write(first.0.join("wait"), "").unwrap();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let task = session.create_task(input(&[&first.0, &second.0])).unwrap();
    let id = task["id"].as_str().unwrap();
    let (send, receive) = mpsc::channel();
    let run = session
        .start_task(id, move |update| {
            let _ = send.send(update);
        })
        .unwrap();
    wait_for(&first.0.join("started"));
    // Observe actual output before the process exits.
    while !matches!(
        receive.recv_timeout(Duration::from_secs(5)).unwrap().event,
        ModuleEvent::Output { .. }
    ) {}
    assert!(!first.0.join("finished").exists());
    assert!(!second.0.join("started").exists());
    assert!(session.start_task(id, |_| {}).is_err());
    session.control_task(id, "pause").unwrap();
    assert_eq!(session.tasks()[0].status, RunStatus::Pausing);
    fs::write(first.0.join("release"), "").unwrap();
    run.join().unwrap();
    assert_eq!(session.tasks()[0].status, RunStatus::Paused);
    assert_eq!(
        session.tasks()[0].modules[0].status,
        ModuleStatus::Succeeded
    );
    assert!(!second.0.join("started").exists());
    let logs = session.module_logs(id, "module-1").unwrap();
    assert_eq!(logs["stderr"], json!(b"error \xfe"));
    let out: Vec<u8> = serde_json::from_value(logs["stdout"].clone()).unwrap();
    assert!(out.ends_with(b"native \xe4\xb8\xad\xe6\x96\x87\xff"));
    let id = id.to_owned();
    drop(session);
    let reopened = Session::open(&root.0, &[], vec![]).unwrap();
    assert_eq!(reopened.module_logs(&id, "module-1").unwrap(), logs);
    reopened.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(reopened.tasks()[0].status, RunStatus::Succeeded);
    assert!(second.0.join("finished").exists());
    assert_eq!(reopened.list_tasks()[0]["modules"][0]["attempt"], 1);
    assert!(reopened.start_task(&id, |_| {}).is_err());
}

#[test]
fn failed_command_stops_sequence_and_explicit_retry_retains_attempts() {
    let root = Directory::new();
    let first = Directory::new();
    let second = Directory::new();
    fs::write(first.0.join("fail"), "").unwrap();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let task = session.create_task(input(&[&first.0, &second.0])).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.tasks()[0].status, RunStatus::Failed);
    assert!(!second.0.join("started").exists());
    fs::remove_file(first.0.join("fail")).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.tasks()[0].status, RunStatus::Succeeded);
    assert!(root
        .0
        .join("native-logs")
        .join(id)
        .join("module-1/1.stdout")
        .exists());
    assert!(root
        .0
        .join("native-logs")
        .join(id)
        .join("module-1/2.stdout")
        .exists());
}

#[test]
fn stop_ends_silent_child_and_requires_explicit_restart() {
    let root = Directory::new();
    let first = Directory::new();
    fs::write(first.0.join("wait"), "").unwrap();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let task = session.create_task(input(&[&first.0])).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = session.start_task(id, |_| {}).unwrap();
    wait_for(&first.0.join("started"));
    session.control_task(id, "stop").unwrap();
    run.join().unwrap();
    assert_eq!(session.tasks()[0].status, RunStatus::Stopped);
    assert_eq!(session.tasks()[0].modules[0].status, ModuleStatus::Stopped);
    assert!(!first.0.join("finished").exists());
}

#[test]
fn exclusive_directory_lock_is_released_and_crash_state_is_not_executed() {
    let root = Directory::new();
    let work = Directory::new();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let task = session.create_task(input(&[&work.0])).unwrap();
    assert!(Session::open(&root.0, &[], vec![]).is_err());
    drop(session);
    let path = root
        .0
        .join("native-tasks")
        .join(format!("{}.json", task["id"].as_str().unwrap()));
    let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    record["task"]["status"] = json!("Running");
    record["task"]["modules"][0]["status"] = json!("Running");
    fs::write(path, record.to_string()).unwrap();
    let reopened = Session::open(&root.0, &[], vec![]).unwrap();
    assert_eq!(reopened.tasks()[0].status, RunStatus::Interrupted);
    assert_eq!(
        reopened.tasks()[0].modules[0].status,
        ModuleStatus::Interrupted
    );
    assert!(!work.0.join("started").exists());
}

#[test]
fn log_storage_failure_is_visible_and_does_not_launch_the_command() {
    let root = Directory::new();
    let work = Directory::new();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let task = session.create_task(input(&[&work.0])).unwrap();
    let id = task["id"].as_str().unwrap();
    fs::write(root.0.join("native-logs"), "not a directory").unwrap();
    let (send, receive) = mpsc::channel();
    let observed = session.clone();
    let run = session
        .start_task(id, move |update| {
            // Event consumers may inspect current state without reentering a held mutex.
            let _ = observed.list_tasks();
            send.send(update).unwrap();
        })
        .unwrap();
    let update = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        update.event,
        ModuleEvent::Finished { success: false, .. }
    ));
    run.join().unwrap();
    assert_eq!(session.tasks()[0].status, RunStatus::Failed);
    assert_eq!(session.tasks()[0].modules[0].status, ModuleStatus::Failed);
    assert!(session.list_tasks()[0]["modules"][0]["detail"]
        .as_str()
        .is_some_and(|s| !s.is_empty()));
    assert!(!work.0.join("started").exists());
}

#[test]
fn streamed_logs_can_be_written_without_retaining_a_second_full_copy() {
    use auto_monitor_core::execution::{
        run_with_limits, ExecutionRequest, ExecutionTimeouts, OutputStream,
    };
    let work = Directory::new();
    let stop = || false;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let result = run_with_limits(
        &ExecutionRequest {
            program: std::env::current_exe().unwrap(),
            args: [
                "--ignored",
                "--exact",
                "native_command_fixture",
                "--nocapture",
                "--quiet",
            ]
            .into_iter()
            .map(Into::into)
            .collect(),
            cwd: work.0.clone(),
            environment: vec![],
        },
        ExecutionTimeouts::default()
            .with_stop_request(&stop)
            .without_capture(),
        |event| match event.stream {
            OutputStream::Stdout => stdout.extend(event.bytes),
            OutputStream::Stderr => stderr.extend(event.bytes),
        },
    )
    .unwrap();
    assert!(result.status.success());
    assert!(stdout.ends_with(b"native \xe4\xb8\xad\xe6\x96\x87\xff"));
    assert_eq!(stderr, b"error \xfe");
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}
