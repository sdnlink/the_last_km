use auto_monitor_core::execution::{
    run_with_limits, ExecutionRequest, ExecutionTimeouts, OutputStream,
};
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MODE: &str = "AUTO_MONITOR_CANCEL_FIXTURE";
const EXPECTED_STDOUT: &[u8] = b"\nrunning 1 test\ncancel stdout:\xff\0";
const EXPECTED_STDERR: &[u8] = b"cancel stderr:\xfe";
const WATCHDOG_EXIT: i32 = 42;

#[test]
#[ignore = "launched by the parent tests"]
fn cancel_fixture() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    io::stdout().write_all(b"cancel stdout:\xff\0").unwrap();
    io::stdout().flush().unwrap();
    io::stderr().write_all(b"cancel stderr:\xfe").unwrap();
    io::stderr().flush().unwrap();
    if mode == "natural" {
        std::process::exit(7);
    }
    // Stay alive silently after writing both streams, with a distinct fallback exit.
    std::thread::sleep(Duration::from_secs(8));
    std::process::exit(WATCHDOG_EXIT);
}

fn fixture(mode: &str) -> ExecutionRequest {
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--exact",
            "cancel_fixture",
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
fn stop_request_ends_a_live_silent_child_and_retains_both_streams() {
    let stop = AtomicBool::new(false);
    let (ready, output_received) = mpsc::channel();
    let mut ready = Some(ready);
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let started = Instant::now();
    let (result, requested_at) = std::thread::scope(|scope| {
        let stop_flag = &stop;
        let controller = scope.spawn(move || {
            output_received
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            let requested_at = Instant::now();
            stop_flag.store(true, Ordering::Release);
            requested_at
        });
        let should_stop = || stop.load(Ordering::Acquire);
        let result = run_with_limits(
            &fixture("silent"),
            ExecutionTimeouts::default().with_stop_request(&should_stop),
            |event| {
                match event.stream {
                    OutputStream::Stdout => stdout.extend(event.bytes),
                    OutputStream::Stderr => stderr.extend(event.bytes),
                }
                if stdout == EXPECTED_STDOUT && stderr == EXPECTED_STDERR {
                    if let Some(ready) = ready.take() {
                        ready.send(()).unwrap();
                    }
                }
            },
        );
        (result.unwrap(), controller.join().unwrap())
    });
    let stop_latency = requested_at.elapsed();
    assert!(stop_latency < Duration::from_secs(2), "{stop_latency:?}");
    assert!(started.elapsed() < Duration::from_secs(7));
    assert!(!result.status.success());
    assert_ne!(result.status.code(), Some(WATCHDOG_EXIT));
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(result.status.signal(), Some(9));
    }
    assert_eq!(result.interruption, Some("stop requested"));
    assert!(!result.timed_out);
    assert_eq!(result.stdout, EXPECTED_STDOUT);
    assert_eq!(result.stderr, EXPECTED_STDERR);
    assert_eq!(result.stdout, stdout);
    assert_eq!(result.stderr, stderr);
    println!(
        "stop_latency={stop_latency:?} status={} reason={:?} timed_out={} stdout_bytes={} stderr_bytes={}",
        result.status, result.interruption, result.timed_out, stdout.len(), stderr.len()
    );
}

#[test]
fn an_inactive_stop_check_preserves_natural_exit_and_timeout_reasons() {
    let timeout = Duration::from_secs(1);
    for (mode, turn_timeout, idle_timeout, reason) in [
        ("natural", Duration::ZERO, Duration::ZERO, None),
        ("silent", timeout, Duration::ZERO, Some("turn limit")),
        ("silent", Duration::ZERO, timeout, Some("no output")),
    ] {
        let result = run_with_limits(
            &fixture(mode),
            ExecutionTimeouts {
                turn_timeout,
                idle_timeout,
            }
            .with_stop_request(&|| false),
            |_| {},
        )
        .unwrap();
        assert_eq!(result.interruption, reason);
        assert_eq!(result.timed_out, reason.is_some());
        if reason.is_none() {
            assert_eq!(result.status.code(), Some(7));
        } else {
            assert!(!result.status.success());
            assert_ne!(result.status.code(), Some(WATCHDOG_EXIT));
        }
        assert_eq!(result.stdout, EXPECTED_STDOUT);
        assert_eq!(result.stderr, EXPECTED_STDERR);
    }
}
