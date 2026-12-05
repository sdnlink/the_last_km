use auto_monitor_core::execution::{
    run_command_streaming, ExecutionError, ExecutionRequest, OutputStream,
};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const OUT: &[u8] = b"stdout:\xe4\xb8\xad\xe6\x96\x87\xff\x00no newline";
const ERR: &[u8] = b"stderr:\xe9\x94\x99\xe8\xaf\xaf\x80\xfeno newline";
const SIZE: usize = 1024 * 1024;

#[test]
#[ignore = "controlled subprocess selected explicitly by parent"]
fn streaming_fixture() {
    // Bound failures even when a broken reader blocks either writer on a full pipe.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(12));
        std::process::exit(99);
    });
    let mode = std::env::var("T5_MODE").unwrap();
    if mode == "handshake" {
        std::io::stdout().write_all(OUT).unwrap();
        std::io::stdout().flush().unwrap();
        std::io::stderr().write_all(ERR).unwrap();
        std::io::stderr().flush().unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        while !std::path::Path::new("release").exists() {
            assert!(
                Instant::now() < deadline,
                "parent did not release live fixture"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        std::fs::write("finished", b"released").unwrap();
    } else {
        assert_eq!(mode, "large");
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::io::stdout().write_all(&vec![0xa5; SIZE]).unwrap();
                std::io::stdout().flush().unwrap();
            });
            scope.spawn(|| {
                std::io::stderr().write_all(&vec![0x5a; SIZE]).unwrap();
                std::io::stderr().flush().unwrap();
            });
        });
    }
    std::process::exit(7);
}

fn request(mode: &str) -> ExecutionRequest {
    let cwd = std::env::temp_dir().join(format!("t5-{}-{mode}", std::process::id()));
    std::fs::create_dir_all(&cwd).unwrap();
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--exact",
            "streaming_fixture",
            "--nocapture",
            "--quiet",
        ]
        .into_iter()
        .map(Into::into)
        .collect(),
        cwd: cwd.canonicalize().unwrap(),
        environment: vec![("T5_MODE".into(), mode.into())],
    }
}

#[test]
fn callback_releases_live_child_and_preserves_raw_bytes_and_exit_seven() {
    let input = request("handshake");
    for name in ["release", "finished"] {
        let path = input.cwd.join(name);
        if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
    }
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut observed_live = false;
    let result = run_command_streaming(&input, |event| {
        assert!(!event.bytes.is_empty());
        match event.stream {
            OutputStream::Stdout => stdout.extend(event.bytes),
            OutputStream::Stderr => stderr.extend(event.bytes),
        }
        if !observed_live && stdout.ends_with(OUT) && stderr == ERR {
            assert!(!input.cwd.join("release").exists());
            assert!(!input.cwd.join("finished").exists());
            observed_live = true;
            std::fs::write(input.cwd.join("release"), b"callback observed both streams").unwrap();
        }
    })
    .unwrap();
    assert!(observed_live, "output must arrive before child can finish");
    assert_eq!(
        std::fs::read(input.cwd.join("finished")).unwrap(),
        b"released"
    );
    let mut expected = b"\nrunning 1 test\n".to_vec();
    expected.extend_from_slice(OUT);
    assert_eq!(stdout, expected);
    assert_eq!(stderr, ERR);
    assert_eq!(result.stdout, expected);
    assert_eq!(result.stderr, ERR);
    assert_eq!(result.status.code(), Some(7));
    println!(
        "live callback handshake observed; fixture={}",
        input.cwd.display()
    );
}

#[test]
fn concurrent_large_streams_finish_with_complete_ordered_bytes() {
    let input = request("large");
    let start = Instant::now();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let result = run_command_streaming(&input, |event| {
        assert!(!event.bytes.is_empty());
        match event.stream {
            OutputStream::Stdout => stdout.extend(event.bytes),
            OutputStream::Stderr => stderr.extend(event.bytes),
        }
    })
    .unwrap();
    assert!(start.elapsed() < Duration::from_secs(12));
    assert_eq!(result.status.code(), Some(7));
    let mut expected = b"\nrunning 1 test\n".to_vec();
    expected.extend(vec![0xa5; SIZE]);
    assert_eq!(stdout, expected);
    assert_eq!(stderr, vec![0x5a; SIZE]);
    assert_eq!(result.stdout, stdout);
    assert_eq!(result.stderr, stderr);
}

#[test]
fn missing_program_emits_no_events_and_returns_spawn_error() {
    let mut input = request("missing");
    input.program = PathBuf::from(&input.cwd).join("no-such-program.exe");
    let mut calls = 0;
    let result = run_command_streaming(&input, |_| calls += 1);
    assert_eq!(calls, 0);
    match result {
        Err(ExecutionError::Spawn(error)) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
        other => panic!("expected launch error, got {other:?}"),
    }
}
