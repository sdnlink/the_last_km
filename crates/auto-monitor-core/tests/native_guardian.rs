use auto_monitor_core::native_guardian::supervise;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn root() -> Fixture {
    let path = std::env::temp_dir().join(format!(
        "native-guard-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).unwrap();
    Fixture(path)
}
#[test]
#[ignore = "native guardian subprocess fixture"]
fn guard_child() {
    let args: Vec<_> = std::env::args().collect();
    let counter = PathBuf::from(args.last().unwrap());
    let count = fs::read_to_string(&counter)
        .unwrap_or_else(|_| "0".into())
        .parse::<u32>()
        .unwrap();
    fs::write(counter, (count + 1).to_string()).unwrap();
    if args.iter().any(|v| v == "crash") {
        #[cfg(unix)]
        {
            assert_eq!(unsafe { libc::kill(libc::getpid(), libc::SIGKILL) }, 0);
            // Signal delivery may be asynchronous on macOS; never race it with exit(7).
            loop {
                std::thread::park();
            }
        }
    }
    #[cfg(windows)]
    if args.iter().any(|v| v == "crash") {
        std::process::exit(0xC0000005u32 as i32);
    }
    if args.iter().any(|v| v == "wait") {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    std::process::exit(7);
}
fn arguments(fixture: &Fixture, mode: &str) -> Vec<String> {
    vec![
        "--ignored".into(),
        "--exact".into(),
        "guard_child".into(),
        "--nocapture".into(),
        "--quiet".into(),
        "--".into(),
        mode.into(),
        fixture.0.join("calls").to_string_lossy().into(),
    ]
}
#[test]
fn a_normal_error_exit_does_not_restart_or_erase_recovery_state() {
    let fixture = root();
    let args = arguments(&fixture, "normal");
    assert_eq!(
        supervise(
            &fixture.0.join("guard"),
            &std::env::current_exe().unwrap(),
            &args,
            3
        )
        .unwrap(),
        7
    );
    assert_eq!(fs::read_to_string(fixture.0.join("calls")).unwrap(), "1");
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.0.join("guard/guardian.json")).unwrap()).unwrap();
    assert_eq!(state["status"], "action_required");
    assert_eq!(state["restarts"], 0);
}
#[test]
#[cfg(any(unix, windows))]
fn abnormal_restarts_are_bounded_and_cumulative() {
    let fixture = root();
    let args = arguments(&fixture, "crash");
    let exe = std::env::current_exe().unwrap();
    assert!(supervise(&fixture.0.join("guard"), &exe, &args, 1).is_err());
    assert_eq!(fs::read_to_string(fixture.0.join("calls")).unwrap(), "2");
    assert_eq!(fs::read_to_string(fixture.0.join("calls")).unwrap(), "2");
    // Explicitly invoking the same guard must not reset its accumulated counter.
    assert!(supervise(&fixture.0.join("guard"), &exe, &args, 1).is_err());
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.0.join("guard/guardian.json")).unwrap()).unwrap();
    assert_eq!(state["restarts"], 1);
}

#[test]
fn stop_during_backoff_never_starts_another_child() {
    use auto_monitor_core::native_guardian::{supervise_with_options, GuardOptions};
    let fixture = root();
    let directory = fixture.0.join("guard");
    let exe = std::env::current_exe().unwrap();
    let args = arguments(&fixture, "crash");
    let work = directory.clone();
    let thread = std::thread::spawn(move || {
        supervise_with_options(
            &work,
            &exe,
            &args,
            3,
            GuardOptions {
                restart_delay_ms: 60000,
                stop_timeout_ms: 0,
            },
        )
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        if fs::read(directory.join("guardian.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .is_some_and(|v| v["status"] == "backoff")
        {
            break;
        }
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    fs::write(
        directory.join("guardian-control.json"),
        r#"{"action":"stop"}"#,
    )
    .unwrap();
    let start = std::time::Instant::now();
    assert_eq!(thread.join().unwrap().unwrap(), 0);
    assert!(start.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(fs::read_to_string(fixture.0.join("calls")).unwrap(), "1");
}
#[cfg(unix)]
#[test]
fn graceful_stop_allows_a_child_to_save_its_checkpoint() {
    use auto_monitor_core::native_guardian::{supervise_with_options, GuardOptions};
    let fixture = root();
    let directory = fixture.0.join("guard");
    let work = directory.clone();
    let marker = fixture.0.join("checkpoint");
    let ready = fixture.0.join("ready");
    let args=vec!["-c".into(),format!("trap 'echo saved > \"{}\"; exit 0' TERM; echo ready > \"{}\"; while :; do sleep 0.1; done",marker.display(),ready.display())];
    let thread = std::thread::spawn(move || {
        supervise_with_options(
            &work,
            std::path::Path::new("/bin/sh"),
            &args,
            3,
            GuardOptions {
                restart_delay_ms: 50,
                stop_timeout_ms: 3000,
            },
        )
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready.exists() {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    fs::write(
        directory.join("guardian-control.json"),
        r#"{"action":"stop"}"#,
    )
    .unwrap();
    assert_eq!(thread.join().unwrap().unwrap(), 0);
    assert_eq!(fs::read_to_string(marker).unwrap().trim(), "saved");
}
#[test]
fn force_stop_after_grace_period_is_bounded_and_does_not_restart() {
    use auto_monitor_core::native_guardian::{supervise_with_options, GuardOptions};
    let fixture = root();
    let directory = fixture.0.join("guard");
    let work = directory.clone();
    let args = arguments(&fixture, "wait");
    let exe = std::env::current_exe().unwrap();
    let thread = std::thread::spawn(move || {
        supervise_with_options(
            &work,
            &exe,
            &args,
            3,
            GuardOptions {
                restart_delay_ms: 50,
                stop_timeout_ms: 100,
            },
        )
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !fixture.0.join("calls").exists() {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    fs::write(
        directory.join("guardian-control.json"),
        r#"{"action":"stop"}"#,
    )
    .unwrap();
    thread.join().unwrap().unwrap();
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("guardian.json")).unwrap()).unwrap();
    assert_eq!(state["status"], "stopped");
    assert_eq!(state["restarts"], 0);
    assert_eq!(state["options"]["stop_timeout_ms"], 100);
}

#[test]
#[ignore = "native upgrade health subprocess"]
fn upgrade_health_child() {
    use std::io::{Read, Write};
    let address = std::env::args().next_back().unwrap();
    if std::env::args().any(|arg| arg == "output") {
        std::io::stdout()
            .write_all(&vec![b'x'; 3 * 1024 * 1024])
            .unwrap();
        writeln!(std::io::stdout(), "startup-tail").unwrap();
    }
    let server = std::net::TcpListener::bind(address).unwrap();
    for stream in server.incoming() {
        let mut stream = stream.unwrap();
        stream.set_nonblocking(false).unwrap();
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            if stream.read_exact(&mut byte).is_err() {
                break;
            }
            header.push(byte[0]);
        }
        let body=serde_json::json!({"status":"ready","pid":std::process::id(),"instance":std::env::var("AUTO_MONITOR_SERVICE_INSTANCE").unwrap()}).to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}
fn interrupted_upgrade(fixture: &Fixture) -> (PathBuf, PathBuf, PathBuf, Vec<String>) {
    use auto_monitor_core::execution_evidence::{digest, file_hash};
    let root = fixture.0.canonicalize().unwrap();
    let run = root.join("run");
    let guard = root.join("guard");
    std::fs::create_dir_all(run.join("activation-backup")).unwrap();
    std::fs::create_dir_all(guard.join("upgrades")).unwrap();
    let installed = root.join(if cfg!(windows) {
        "native-service.exe"
    } else {
        "native-service"
    });
    let backup = run.join("activation-backup/previous");
    std::fs::copy(std::env::current_exe().unwrap(), &backup).unwrap();
    std::fs::write(&installed, "interrupted installed candidate").unwrap();
    let hash = file_hash(&installed).unwrap();
    std::fs::write(run.join("activation.json"),serde_json::to_vec(&serde_json::json!({"status":"prepared","destination":installed,"sha256":hash,"previous":{"path":backup,"sha256":file_hash(&backup).unwrap()}})).unwrap()).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let request = serde_json::json!({"run":run,"payload":{"source":run.join("candidate"),"destination":installed},"sha256":hash,"health_address":address,"timeout_seconds":5});
    let id = digest(request.to_string().as_bytes());
    let receipt = guard.join("upgrades").join(format!("{id}.json"));
    std::fs::write(&receipt,serde_json::to_vec(&serde_json::json!({"id":id,"request":request,"phase":"probing","failure":"original failed upgrade"})).unwrap()).unwrap();
    std::fs::write(
        guard.join("guardian-upgrade.json"),
        serde_json::to_vec(&serde_json::json!({"id":id})).unwrap(),
    )
    .unwrap();
    let args = vec![
        "--ignored".into(),
        "--exact".into(),
        "upgrade_health_child".into(),
        "--nocapture".into(),
        "--quiet".into(),
        "--".into(),
        address.to_string(),
    ];
    (guard, installed, receipt, args)
}
#[test]
fn guardian_recovers_interrupted_replacement_and_retains_the_original_failure() {
    use auto_monitor_core::native_guardian::{supervise_with_options, GuardOptions};
    let fixture = root();
    let (directory, program, receipt, mut args) = interrupted_upgrade(&fixture);
    args.insert(args.len() - 1, "output".into());
    let (work, executable) = (directory.clone(), program.clone());
    let thread = std::thread::spawn(move || {
        supervise_with_options(
            &work,
            &executable,
            &args,
            3,
            GuardOptions {
                restart_delay_ms: 1,
                stop_timeout_ms: 0,
            },
        )
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let stdout = loop {
        let row: serde_json::Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
        if row["phase"] == "rolled_back" {
            assert_eq!(row["failure"], "original failed upgrade");
            assert!(row["recovery_reason"].is_string());
            assert!(row["health"]["pid"].is_number());
            break PathBuf::from(row["diagnostics"][0]["stdout"].as_str().unwrap());
        }
        assert!(std::time::Instant::now() < until, "{row}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(
        fs::read(&program).unwrap(),
        fs::read(std::env::current_exe().unwrap()).unwrap()
    );
    fs::write(
        directory.join("guardian-control.json"),
        r#"{"action":"stop"}"#,
    )
    .unwrap();
    thread.join().unwrap().unwrap();
    assert!(fs::metadata(&stdout).unwrap().len() <= 1024 * 1024);
    assert!(fs::read_to_string(&stdout)
        .unwrap()
        .contains("startup-tail"));

    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("guardian.json")).unwrap()).unwrap();
    assert_eq!(state["restarts"], 0);
}
#[test]
fn stop_before_recovery_launch_restores_the_file_and_starts_no_process() {
    let fixture = root();
    let (directory, program, receipt, args) = interrupted_upgrade(&fixture);
    fs::write(
        directory.join("guardian-control.json"),
        r#"{"action":"stop"}"#,
    )
    .unwrap();
    assert_eq!(supervise(&directory, &program, &args, 3).unwrap(), 0);
    assert_eq!(
        fs::read(&program).unwrap(),
        fs::read(std::env::current_exe().unwrap()).unwrap()
    );
    let row: serde_json::Value = serde_json::from_slice(&fs::read(receipt).unwrap()).unwrap();
    assert_eq!(row["phase"], "stopped");
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("guardian.json")).unwrap()).unwrap();
    assert!(state["child_pid"].is_null());
    assert_eq!(state["restarts"], 0);
}

#[test]
#[ignore = "managed GUI lifecycle subprocess"]
fn managed_lifecycle_child() {
    use auto_monitor_core::native_lifecycle::Lifecycle;
    let marker = PathBuf::from(std::env::args().next_back().unwrap());
    let lifecycle = Lifecycle::from_environment().unwrap().unwrap();
    lifecycle.register("desktop").unwrap();
    fs::write(&marker, "ready").unwrap();
    loop {
        if let Some(intent) = lifecycle.request().unwrap() {
            fs::write(&marker, "checkpoint saved").unwrap();
            lifecycle.acknowledge(intent, &Ok(())).unwrap();
            std::process::exit(0);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
#[test]
fn registered_desktop_saves_its_checkpoint_before_guardian_stops_the_process() {
    use auto_monitor_core::native_guardian::{supervise_with_options, GuardOptions};
    let fixture = root();
    let directory = fixture.0.join("guard");
    let work = directory.clone();
    let exe = std::env::current_exe().unwrap();
    let marker = fixture.0.join("checkpoint");
    let args = vec![
        "--ignored".into(),
        "--exact".into(),
        "managed_lifecycle_child".into(),
        "--nocapture".into(),
        "--quiet".into(),
        "--".into(),
        marker.to_string_lossy().into(),
    ];
    let thread = std::thread::spawn(move || {
        supervise_with_options(
            &work,
            &exe,
            &args,
            3,
            GuardOptions {
                restart_delay_ms: 1,
                stop_timeout_ms: 3000,
            },
        )
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !marker.exists() {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    fs::write(
        directory.join("guardian-control.json"),
        r#"{"action":"stop"}"#,
    )
    .unwrap();
    assert_eq!(thread.join().unwrap().unwrap(), 0);
    assert_eq!(fs::read_to_string(marker).unwrap(), "checkpoint saved");
    let exit: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("child-exit.json")).unwrap()).unwrap();
    assert_eq!(exit["saved"], true);
    assert_eq!(exit["action"], "stop");
}
