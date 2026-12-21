#[path = "../src/session.rs"]
mod session;

use std::{
    fs,
    io::{self, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use session::{ModuleEvent, Session};

#[test]
#[ignore = "spawned explicitly by the session test"]
fn module_fixture() {
    let a = std::path::Path::new("alpha").exists();
    fs::write("started", std::process::id().to_string()).unwrap();
    let (out, err) = if a {
        ("甲：正常输出", "甲：错误流")
    } else {
        ("乙：正常输出", "乙：错误流")
    };
    io::stdout().write_all(out.as_bytes()).unwrap();
    io::stdout().write_all(&[0xff]).unwrap();
    io::stdout().flush().unwrap();
    io::stderr().write_all(err.as_bytes()).unwrap();
    io::stderr().flush().unwrap();
    let deadline = Instant::now() + Duration::from_secs(12);
    while !std::path::Path::new("release").exists() {
        if Instant::now() >= deadline {
            std::process::exit(99);
        }
        thread::sleep(Duration::from_millis(10));
    }
    fs::write("finished", "released").unwrap();
    std::process::exit(if a { 0 } else { 7 });
}

#[test]
fn registered_modules_stream_both_tasks_before_release() {
    let root = std::env::temp_dir().join(format!("desktop-session-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let ids = [("a", "m1"), ("b", "m2")];
    let dirs = [root.join("a"), root.join("b")];
    let paths = [root.join("a.json"), root.join("b.json")];
    let fixture = std::env::current_exe().unwrap();
    fs::write(&paths[0], r#"{"id":"a","name":"项目甲","status":"Pending","modules":[{"id":"m1","name":"模块甲","status":"Pending"}]}"#).unwrap();
    fs::write(&paths[1], r#"{"id":"b","name":"项目乙","status":"Failed","modules":[{"id":"m2","name":"模块乙","status":"Failed"}]}"#).unwrap();
    let configs: Vec<_> = (0..2)
        .map(|i| {
            fs::create_dir(&dirs[i]).unwrap();
            serde_json::from_value(serde_json::json!({
                "task_id": ids[i].0, "module_id": ids[i].1,
                "program": fixture, "cwd": dirs[i],
                "args": ["--ignored", "--exact", "module_fixture", "--quiet", "--nocapture"]
            }))
            .unwrap()
        })
        .collect();
    fs::write(dirs[0].join("alpha"), "").unwrap();
    let session = Session::load(&paths, configs).unwrap();
    assert_eq!(
        session
            .tasks()
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["项目甲", "项目乙"]
    );
    let (sender, receiver) = mpsc::channel();
    for (task, module, diagnostic) in [
        ("missing", "m1", "unknown task: missing"),
        ("a", "missing", "unknown module: a / missing"),
    ] {
        assert_eq!(
            session
                .start_module(task, module, |_| panic!("unexpected event"))
                .unwrap_err(),
            diagnostic
        );
    }
    assert_eq!(
        dirs.iter()
            .filter(|dir| dir.join("started").exists())
            .count(),
        0
    );

    let handles: Vec<_> = ids
        .iter()
        .map(|(task, module)| {
            assert!(session.runnable(task, module));
            let sender = sender.clone();
            session
                .start_module(task, module, move |event| sender.send(event).unwrap())
                .unwrap()
        })
        .collect();

    let expected_out = [
        [b"\nrunning 1 test\n", "甲：正常输出".as_bytes(), &[0xff]].concat(),
        [b"\nrunning 1 test\n", "乙：正常输出".as_bytes(), &[0xff]].concat(),
    ];
    let expected_err = ["甲：错误流".as_bytes(), "乙：错误流".as_bytes()];
    let mut streams = [[Vec::new(), Vec::new()], [Vec::new(), Vec::new()]];
    while !(0..2).all(|i| streams[i][0] == expected_out[i] && streams[i][1] == expected_err[i]) {
        let update = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        let i = ids
            .iter()
            .position(|(id, _)| *id == update.task_id)
            .unwrap();
        assert_eq!(update.module_id, ids[i].1);
        assert!(!dirs[i].join("release").exists());
        assert!(!dirs[i].join("finished").exists());
        match update.event {
            ModuleEvent::Started | ModuleEvent::TaskStateChanged => (),
            ModuleEvent::Output {
                stream: "stdout",
                bytes,
            } => streams[i][0].extend(bytes),
            ModuleEvent::Output {
                stream: "stderr",
                bytes,
            } => streams[i][1].extend(bytes),
            other => panic!("unexpected live event: {other:?}"),
        }
    }

    assert!(session
        .start_module("a", "m1", |_| {})
        .unwrap_err()
        .contains("already running"));
    for dir in &dirs {
        assert!(dir.join("started").is_file());
        assert!(!dir.join("finished").exists());
        fs::write(dir.join("release"), "both streams observed live").unwrap();
    }
    let mut finished = [false; 2];
    for _ in 0..2 {
        let update = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        let i = ids
            .iter()
            .position(|(id, _)| *id == update.task_id)
            .unwrap();
        assert_eq!(update.module_id, ids[i].1);
        assert!(!finished[i]);
        finished[i] = true;
        let ModuleEvent::Finished { success, detail } = update.event else {
            panic!("expected finish, got {:?}", update.event);
        };
        assert_eq!(success, i == 0);
        assert!(detail.ends_with(if i == 0 { '0' } else { '7' }), "{detail}");
        assert_eq!(
            fs::read_to_string(dirs[i].join("finished")).unwrap(),
            "released"
        );
    }
    for handle in handles {
        handle.join().unwrap();
    }
    fs::remove_dir_all(root).unwrap();
}
