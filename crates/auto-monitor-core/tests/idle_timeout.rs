use auto_monitor_core::execution::{
    run_with_limits, ExecutionLimits, ExecutionRequest, OutputStream,
};
use std::io::{self, Write};
use std::thread;
use std::time::{Duration, Instant};

const FIXTURE_ENV: &str = "AUTO_MONITOR_IDLE_TIMEOUT_FIXTURE";
// Leave scheduler slack on loaded native CI hosts while keeping two writes on
// the same stream farther apart than IDLE. These are child test timings only.
const IDLE: Duration = Duration::from_millis(1650);
const INTERVAL: Duration = Duration::from_millis(960);
const SILENCE: Duration = Duration::from_millis(4500);

const WRITES: [(OutputStream, &[u8]); 5] = [
    (OutputStream::Stdout, b"out-1\0"),
    (OutputStream::Stderr, b"err-1\xff"),
    (OutputStream::Stdout, b"out-2\xfe"),
    (OutputStream::Stderr, b"err-2\0"),
    (OutputStream::Stdout, b"out-last\n"),
];
const EXPECTED_STDOUT: &[u8] = b"\nrunning 1 test\nout-1\0out-2\xfeout-last\n";
const EXPECTED_STDERR: &[u8] = b"err-1\xfferr-2\0";

fn emit(mut pipe: impl Write, bytes: &[u8]) {
    pipe.write_all(bytes).unwrap();
    pipe.flush().unwrap();
}

#[test]
#[ignore = "launched by the parent tests"]
fn idle_fixture() {
    if std::env::var_os(FIXTURE_ENV).is_none() {
        return;
    }
    for (index, (stream, bytes)) in WRITES.into_iter().enumerate() {
        if index != 0 {
            thread::sleep(INTERVAL);
        }
        match stream {
            OutputStream::Stdout => emit(io::stdout().lock(), bytes),
            OutputStream::Stderr => emit(io::stderr().lock(), bytes),
        }
    }
    thread::sleep(SILENCE);
    std::process::exit(7);
}

fn fixture() -> ExecutionRequest {
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--exact",
            "idle_fixture",
            "--ignored",
            "--nocapture",
            "--quiet",
        ]
        .into_iter()
        .map(Into::into)
        .collect(),
        cwd: std::env::current_dir().unwrap(),
        environment: vec![(FIXTURE_ENV.into(), "1".into())],
    }
}

#[test]
fn either_stream_resets_idle_timer_until_output_stops() {
    let started = Instant::now();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut last_output = started;
    let result = run_with_limits(
        &fixture(),
        ExecutionLimits::default().with_idle_timeout(IDLE),
        |event| {
            last_output = Instant::now();
            match event.stream {
                OutputStream::Stdout => stdout.extend(event.bytes),
                OutputStream::Stderr => stderr.extend(event.bytes),
            }
        },
    )
    .unwrap();
    let silent_for = last_output.elapsed();

    assert!(result.timed_out);
    assert_eq!(result.interruption, Some("no output"));
    assert!(!result.status.success());
    assert_ne!(result.status.code(), Some(7));
    assert_eq!(stdout, EXPECTED_STDOUT);
    assert_eq!(stderr, EXPECTED_STDERR);
    assert_eq!(result.stdout, stdout);
    assert_eq!(result.stderr, stderr);
    // Each stream alone has gaps longer than IDLE. During the alternating
    // writes the process must survive those gaps, then time out in silence.
    assert!(last_output.duration_since(started) >= 4 * INTERVAL);
    assert!(silent_for >= IDLE - Duration::from_millis(20));
    println!(
        "active={:?} silent_for={silent_for:?} status={} stdout_bytes={} stderr_bytes={}",
        last_output.duration_since(started),
        result.status,
        stdout.len(),
        stderr.len(),
    );
}

#[test]
fn zero_idle_timeout_allows_natural_exit_in_silence() {
    let result = run_with_limits(
        &fixture(),
        ExecutionLimits {
            turn_timeout: Duration::from_secs(15),
        }
        .with_idle_timeout(Duration::ZERO),
        |_| {},
    )
    .unwrap();

    assert!(!result.timed_out);
    assert_eq!(result.interruption, None);
    assert_eq!(result.status.code(), Some(7));
    assert_eq!(result.stdout, EXPECTED_STDOUT);
    assert_eq!(result.stderr, EXPECTED_STDERR);
}

#[test]
fn turn_timeout_still_applies_while_idle_timer_is_reset() {
    let result = run_with_limits(
        &fixture(),
        ExecutionLimits {
            turn_timeout: Duration::from_millis(3150),
        }
        .with_idle_timeout(IDLE),
        |_| {},
    )
    .unwrap();

    assert!(result.timed_out);
    assert_eq!(result.interruption, Some("turn limit"));
    assert!(!result.status.success());
    assert!(EXPECTED_STDOUT.starts_with(&result.stdout));
    assert!(EXPECTED_STDERR.starts_with(&result.stderr));
    assert!(result.stdout.starts_with(b"\nrunning 1 test\nout-1\0"));
    assert!(result.stderr.starts_with(b"err-1\xff"));
}
