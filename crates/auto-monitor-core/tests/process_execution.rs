use auto_monitor_core::execution::{run_command, ExecutionError, ExecutionRequest};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;

// The quiet Rust test harness writes this before entering the selected fixture.
const HARNESS_PREFIX: &[u8] = b"\nrunning 1 test\n";

#[test]
#[ignore = "controlled subprocess entry; selected only by the parent tests"]
fn fixture_child() {
    let mode = std::env::var("AUTO_MONITOR_T4_FIXTURE").expect("parent must select fixture mode");
    if mode == "context" {
        let mut stdin = Vec::new();
        std::io::stdin().read_to_end(&mut stdin).unwrap();
        let report = serde_json::json!({
            "argv": std::env::args().skip(1).collect::<Vec<_>>(),
            "cwd": std::env::current_dir().unwrap(),
            "environment": std::env::var("AUTO_MONITOR_T4_VALUE").unwrap(),
            "stdin": stdin,
        });
        std::io::stdout()
            .write_all(&serde_json::to_vec(&report).unwrap())
            .unwrap();
        std::io::stdout().flush().unwrap();
        std::process::exit(0);
    }
    assert!(mode == "0" || mode == "7");
    std::io::stdout()
        .write_all(b"stdout: \xe4\xb8\xad\xe6\x96\x87\x00\xff\xfe\n")
        .unwrap();
    std::io::stderr()
        .write_all(b"stderr: \xe9\x94\x99\xe8\xaf\xaf\x80\x00\xfd\n")
        .unwrap();
    // Exceed pipe capacity on each stream to exercise concurrent draining.
    std::io::stdout()
        .write_all(&vec![b'O'; 256 * 1024])
        .unwrap();
    std::io::stderr()
        .write_all(&vec![b'E'; 256 * 1024])
        .unwrap();
    std::io::stdout().flush().unwrap();
    std::io::stderr().flush().unwrap();
    std::process::exit(mode.parse().unwrap());
}

fn directory(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("t4-{}-{label}-中文 space", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    path.canonicalize().unwrap()
}

fn request(mode: &str, cwd: PathBuf) -> ExecutionRequest {
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--exact",
            "fixture_child",
            "--nocapture",
            "--quiet",
            "--",
        ]
        .into_iter()
        .map(OsString::from)
        .collect(),
        cwd,
        environment: vec![("AUTO_MONITOR_T4_FIXTURE".into(), mode.into())],
    }
}

#[test]
fn preserves_zero_and_nonzero_status_and_raw_separate_streams() {
    for code in [0, 7] {
        let result = run_command(&request(&code.to_string(), directory("bytes"))).unwrap();
        assert_eq!(result.status.code(), Some(code));
        assert_eq!(result.status.success(), code == 0);
        let mut stdout = HARNESS_PREFIX.to_vec();
        stdout.extend_from_slice(b"stdout: \xe4\xb8\xad\xe6\x96\x87\x00\xff\xfe\n");
        stdout.extend(vec![b'O'; 256 * 1024]);
        let mut stderr = b"stderr: \xe9\x94\x99\xe8\xaf\xaf\x80\x00\xfd\n".to_vec();
        stderr.extend(vec![b'E'; 256 * 1024]);
        assert_eq!(result.stdout, stdout);
        assert_eq!(result.stderr, stderr);
    }
}

#[test]
fn passes_literal_arguments_cwd_and_environment_without_shell() {
    let cwd = directory("context");
    let mut input = request("context", cwd.clone());
    let extra = [
        "argument with spaces",
        "中文参数",
        "; touch SHELL_SIDE_EFFECT",
        "$(touch SHELL_SIDE_EFFECT)",
        "&|<>*?\"'",
    ];
    input.args.extend(extra.into_iter().map(OsString::from));
    input
        .environment
        .push(("AUTO_MONITOR_T4_VALUE".into(), "覆盖 中文 ; $HOME".into()));
    let result = run_command(&input).unwrap();
    assert_eq!(result.status.code(), Some(0));
    assert!(result.stderr.is_empty());
    assert!(result.stdout.starts_with(HARNESS_PREFIX));
    let mut actual: serde_json::Value =
        serde_json::from_slice(&result.stdout[HARNESS_PREFIX.len()..]).unwrap();
    actual["cwd"] = serde_json::json!(PathBuf::from(actual["cwd"].as_str().unwrap())
        .canonicalize()
        .unwrap());
    let expected_args = vec![
        "--ignored",
        "--exact",
        "fixture_child",
        "--nocapture",
        "--quiet",
        "--",
        "argument with spaces",
        "中文参数",
        "; touch SHELL_SIDE_EFFECT",
        "$(touch SHELL_SIDE_EFFECT)",
        "&|<>*?\"'",
    ];
    assert_eq!(
        actual,
        serde_json::json!({
            "argv": expected_args,
            "cwd": cwd,
            "environment": "覆盖 中文 ; $HOME",
            "stdin": [],
        })
    );
    assert!(!input.cwd.join("SHELL_SIDE_EFFECT").exists());
    assert_ne!(
        std::env::var("AUTO_MONITOR_T4_VALUE").ok().as_deref(),
        Some("覆盖 中文 ; $HOME")
    );
}

#[test]
fn missing_program_is_a_spawn_error() {
    let cwd = directory("missing");
    let mut input = request("0", cwd.clone());
    input.program = cwd.join("does-not-exist.exe");
    assert!(!input.program.exists());
    match run_command(&input) {
        Err(ExecutionError::Spawn(error)) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
        other => panic!("expected spawn error, got {other:?}"),
    }
}
