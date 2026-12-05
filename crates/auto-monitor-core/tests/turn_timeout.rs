use auto_monitor_core::execution::{
    run_with_limits, ExecutionLimits, ExecutionRequest, OutputStream,
};
use std::io::{self, Write};
use std::time::{Duration, Instant};

const MODE: &str = "AUTO_MONITOR_TURN_TIMEOUT_FIXTURE";

#[test]
#[ignore = "launched by the parent tests"]
fn turn_fixture() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    if mode == "natural" {
        io::stdout().write_all(b"normal stdout").unwrap();
        io::stdout().flush().unwrap();
        io::stderr().write_all(b"normal stderr").unwrap();
        std::process::exit(7);
    }

    let watchdog = Instant::now();
    for _ in 0..1000 {
        if watchdog.elapsed() >= Duration::from_secs(8) {
            break;
        }
        io::stdout().write_all(b"out:\xff\0").unwrap();
        io::stdout().flush().unwrap();
        io::stderr().write_all(b"err:\xfe\n").unwrap();
        io::stderr().flush().unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
    std::process::exit(42);
}

fn fixture(mode: &str) -> ExecutionRequest {
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--exact",
            "turn_fixture",
            "--ignored",
            "--nocapture",
            "--quiet",
        ]
        .into_iter()
        .map(Into::into)
        .collect(),
        cwd: std::env::current_dir().unwrap(),
        environment: vec![(MODE.into(), mode.into())],
    }
}

#[test]
fn continuous_output_cannot_extend_the_turn() {
    let timeout = Duration::from_millis(650);
    let started = Instant::now();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let result = run_with_limits(
        &fixture("continuous"),
        ExecutionLimits {
            turn_timeout: timeout,
        },
        |event| match event.stream {
            OutputStream::Stdout => stdout.extend(event.bytes),
            OutputStream::Stderr => stderr.extend(event.bytes),
        },
    )
    .unwrap();
    let elapsed = started.elapsed();

    assert!(
        elapsed >= timeout && elapsed < Duration::from_secs(4),
        "{elapsed:?}"
    );
    assert!(result.timed_out);
    assert_eq!(result.interruption, Some("turn limit"));
    assert!(!result.status.success());
    assert_ne!(
        result.status.code(),
        Some(42),
        "fixture reached its own deadline"
    );
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(result.status.signal(), Some(9));
    }
    assert_eq!(result.stdout, stdout);
    assert_eq!(result.stderr, stderr);
    let payload = stdout.strip_prefix(b"\nrunning 1 test\n").unwrap();
    assert!(payload.len() >= 5 * 6 && stderr.len() >= 5 * 6);
    assert!(b"out:\xff\0".repeat(1000).starts_with(payload));
    assert!(b"err:\xfe\n".repeat(1000).starts_with(&stderr));
    println!(
        "elapsed={elapsed:?} status={} stdout_bytes={} stderr_bytes={}",
        result.status,
        stdout.len(),
        stderr.len()
    );
}

#[test]
fn natural_exit_preserves_status_and_output() {
    for turn_timeout in [Duration::ZERO, Duration::from_secs(4)] {
        let result = run_with_limits(
            &fixture("natural"),
            ExecutionLimits { turn_timeout },
            |_| {},
        )
        .unwrap();
        assert!(!result.timed_out);
        assert_eq!(result.interruption, None);
        assert_eq!(result.status.code(), Some(7));
        assert_eq!(result.stdout, b"\nrunning 1 test\nnormal stdout");
        assert_eq!(result.stderr, b"normal stderr");
    }
}
