use auto_monitor_core::execution::{run_with_input, ExecutionError, ExecutionRequest};
use std::io::{self, Write};
use std::time::{Duration, Instant};

const STREAM_SIZE: usize = 2 * 1024 * 1024;
const EOF: &[u8] = b"\x00EOF\xff";

#[test]
#[ignore = "controlled subprocess selected explicitly by parent"]
fn input_fixture() {
    #[cfg(windows)]
    unsafe {
        assert!(
            windows_sys::Win32::System::Console::GetConsoleWindow().is_null(),
            "重定向输入的后台进程不能弹出控制台"
        );
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(15));
        std::process::exit(99);
    });

    if std::env::var_os("PINPUT_CLOSE_EARLY").is_some() {
        io::stderr().write_all(b"input rejected").unwrap();
        std::process::exit(9);
    }

    std::thread::scope(|scope| {
        let stderr = scope.spawn(|| {
            let mut err = io::stderr().lock();
            err.write_all(&vec![0xb2; STREAM_SIZE]).unwrap();
            err.flush().unwrap();
        });
        let mut out = io::stdout().lock();
        out.write_all(&vec![0xa1; STREAM_SIZE]).unwrap();
        out.flush().unwrap();
        // Both pipes must be drained before this child will read any input.
        stderr.join().unwrap();
        io::copy(&mut io::stdin().lock(), &mut out).unwrap();
        out.write_all(EOF).unwrap();
        out.flush().unwrap();
    });
    std::process::exit(7);
}

fn request() -> ExecutionRequest {
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--exact",
            "input_fixture",
            "--nocapture",
            "--quiet",
        ]
        .into_iter()
        .map(Into::into)
        .collect(),
        cwd: std::env::current_dir().unwrap(),
        environment: vec![],
    }
}

#[test]
fn large_utf8_input_and_empty_input_reach_eof_with_complete_separate_streams() {
    let large = "输入🦀\n\0".repeat(262_144).into_bytes();
    for input in [large.as_slice(), b""] {
        let start = Instant::now();
        let result = run_with_input(&request(), input).unwrap();
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(15), "elapsed {elapsed:?}");
        assert_eq!(result.status.code(), Some(7));

        let mut expected = b"\nrunning 1 test\n".to_vec();
        expected.resize(expected.len() + STREAM_SIZE, 0xa1);
        expected.extend_from_slice(input);
        expected.extend_from_slice(EOF);
        assert_eq!(result.stdout.len(), expected.len());
        assert!(result.stdout == expected, "stdout bytes differ");
        assert_eq!(result.stderr.len(), STREAM_SIZE);
        assert!(result.stderr.iter().all(|byte| *byte == 0xb2));
        println!(
            "stdin={} bytes, stdout={} bytes, stderr={} bytes, exit=7, elapsed={elapsed:?}",
            input.len(),
            result.stdout.len(),
            result.stderr.len()
        );
    }
}

#[test]
fn an_early_exit_preserves_the_child_diagnostic_and_status() {
    let mut request = request();
    request.environment = vec![("PINPUT_CLOSE_EARLY".into(), "1".into())];
    let result = run_with_input(&request, &vec![b'x'; STREAM_SIZE]).unwrap();
    assert_eq!(result.status.code(), Some(9));
    assert_eq!(result.stdout, b"\nrunning 1 test\n");
    assert_eq!(result.stderr, b"input rejected");
}

#[test]
fn missing_program_remains_a_spawn_error() {
    let mut request = request();
    request.program = request.program.join("no-such-program.exe");
    assert!(matches!(
        run_with_input(&request, b"payload"),
        Err(ExecutionError::Spawn(_))
    ));
}

#[test]
fn bounded_execution_can_feed_large_input_while_draining_both_output_pipes() {
    use auto_monitor_core::execution::{run_with_limits, ExecutionTimeouts};
    let input = "原生角色提示\n".repeat(100_000).into_bytes();
    let stop = || false;
    let result = run_with_limits(
        &request(),
        ExecutionTimeouts {
            turn_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(5),
        }
        .with_stop_request(&stop)
        .with_input(Some(&input)),
        |_| {},
    )
    .unwrap();
    assert_eq!(result.status.code(), Some(7));
    assert!(result.interruption.is_none());
    assert!(result.stdout.ends_with(EOF));
    assert!(result.stdout.windows(input.len()).any(|part| part == input));
    assert_eq!(result.stderr.len(), STREAM_SIZE);
}
