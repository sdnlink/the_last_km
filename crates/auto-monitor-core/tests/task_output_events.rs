use auto_monitor_core::events::{run_task_streaming, TaskOutputEvent};
use auto_monitor_core::execution::{ExecutionError, ExecutionRequest, OutputStream};
use std::io::Write;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn payload(index: usize, stream: OutputStream) -> Vec<u8> {
    match (index, stream) {
        (0, OutputStream::Stdout) => b"task-a:\xe4\xb8\xad\xff\x00fragment".to_vec(),
        (0, OutputStream::Stderr) => b"module-a:\xe6\x96\x87\x80tail".to_vec(),
        (1, OutputStream::Stdout) => b"task-b:\xe6\x96\x87\xfe\x00fragment".to_vec(),
        (1, OutputStream::Stderr) => b"module-b:\xe4\xb8\xad\x81tail".to_vec(),
        _ => unreachable!(),
    }
}

#[test]
#[ignore = "controlled subprocess selected explicitly by parent"]
fn task_fixture() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(12));
        std::process::exit(99);
    });
    let index: usize = std::env::var("T6_INDEX").unwrap().parse().unwrap();
    // Independent literal fixture values, rather than the parent's expectations.
    let (out, err): (&[u8], &[u8]) = if index == 0 {
        (
            b"task-a:\xe4\xb8\xad\xff\x00fragment",
            b"module-a:\xe6\x96\x87\x80tail",
        )
    } else {
        (
            b"task-b:\xe6\x96\x87\xfe\x00fragment",
            b"module-b:\xe4\xb8\xad\x81tail",
        )
    };
    std::io::stdout().write_all(out).unwrap();
    std::io::stdout().flush().unwrap();
    std::io::stderr().write_all(err).unwrap();
    std::io::stderr().flush().unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    while !std::path::Path::new("release").exists() {
        assert!(Instant::now() < deadline, "parent did not release fixture");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::write("finished", b"released").unwrap();
    std::process::exit(if index == 0 { 0 } else { 7 });
}

fn request(index: usize) -> ExecutionRequest {
    let cwd = std::env::temp_dir().join(format!("t6-{}-{index}", std::process::id()));
    std::fs::create_dir_all(&cwd).unwrap();
    for name in ["release", "finished"] {
        let path = cwd.join(name);
        if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
    }
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--exact",
            "task_fixture",
            "--nocapture",
            "--quiet",
        ]
        .into_iter()
        .map(Into::into)
        .collect(),
        cwd: cwd.canonicalize().unwrap(),
        environment: vec![("T6_INDEX".into(), index.to_string().into())],
    }
}

#[test]
fn concurrent_tasks_deliver_live_identified_lossless_output() {
    let inputs = [request(0), request(1)];
    let ids = [("task-甲", "module-alpha"), ("task-乙", "module-beta")];
    std::thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel::<TaskOutputEvent>();
        let handles: Vec<_> = inputs
            .iter()
            .zip(ids)
            .map(|(input, (task, module))| {
                let sender = sender.clone();
                scope.spawn(move || {
                    run_task_streaming(task, module, input, |event| {
                        sender.send(event).unwrap();
                    })
                    .unwrap()
                })
            })
            .collect();
        drop(sender);
        let mut collected = [[Vec::new(), Vec::new()], [Vec::new(), Vec::new()]];
        let mut live = [false; 2];
        loop {
            match receiver.recv_timeout(Duration::from_secs(15)) {
                Ok(event) => {
                    let index = ids
                        .iter()
                        .position(|(task, _)| *task == event.task_id)
                        .expect("unknown task");
                    assert_eq!(event.module_id, ids[index].1);
                    assert!(!event.bytes.is_empty());
                    if !live[index] {
                        assert!(!inputs[index].cwd.join("release").exists());
                        assert!(!inputs[index].cwd.join("finished").exists());
                        live[index] = true;
                    }
                    let stream = match event.stream {
                        OutputStream::Stdout => 0,
                        OutputStream::Stderr => 1,
                    };
                    collected[index][stream].extend(event.bytes);
                    // Wait for both tasks and both streams before releasing either.
                    if (0..2).all(|i| {
                        collected[i][0].ends_with(&payload(i, OutputStream::Stdout))
                            && collected[i][1] == payload(i, OutputStream::Stderr)
                    }) {
                        for input in &inputs {
                            if !input.cwd.join("release").exists() {
                                assert!(!input.cwd.join("finished").exists());
                                std::fs::write(input.cwd.join("release"), b"observed live")
                                    .unwrap();
                            }
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(error) => panic!("bounded event wait: {error}"),
            }
        }
        assert_eq!(live, [true, true]);
        for (i, handle) in handles.into_iter().enumerate() {
            let result = handle.join().unwrap();
            let mut expected_out = b"\nrunning 1 test\n".to_vec();
            expected_out.extend(payload(i, OutputStream::Stdout));
            assert_eq!(collected[i][0], expected_out);
            assert_eq!(collected[i][1], payload(i, OutputStream::Stderr));
            assert_eq!(result.stdout, expected_out);
            assert_eq!(result.stderr, payload(i, OutputStream::Stderr));
            assert_eq!(result.status.code(), Some(if i == 0 { 0 } else { 7 }));
            assert_eq!(
                std::fs::read(inputs[i].cwd.join("finished")).unwrap(),
                b"released"
            );
            println!("live task {} fixture={}", ids[i].0, inputs[i].cwd.display());
        }
    });
}

#[test]
fn missing_program_preserves_spawn_error_without_events() {
    let mut input = request(2);
    input.program = input.cwd.join("missing-program.exe");
    let mut calls = 0;
    let result = run_task_streaming("missing-task", "missing-module", &input, |_| calls += 1);
    assert_eq!(calls, 0);
    match result {
        Err(ExecutionError::Spawn(error)) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
        other => panic!("expected original spawn error, got {other:?}"),
    }
}
