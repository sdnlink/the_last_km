use std::process::Command;

#[test]
fn invalid_invocations_fail() {
    for args in [vec!["run"], vec!["run", "--unknown"], vec!["bogus"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_auto-monitor-cli"))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn help_works() {
    let output = Command::new(env!("CARGO_BIN_EXE_auto-monitor-cli"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .contains("run --task"));
}

#[test]
#[ignore]
fn child_fixture() {
    use std::io::Write;
    if std::env::var_os("T9_FIXTURE").is_none() {
        return;
    }
    let root = std::env::current_dir().unwrap().canonicalize().unwrap();
    assert_eq!(
        root,
        std::path::PathBuf::from(std::env::var_os("T9_CWD").unwrap())
    );
    assert_eq!(
        std::env::args().next_back().unwrap(),
        "space 中文 ; $(touch side-effect) &"
    );
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(10));
        std::process::exit(99);
    });
    std::io::stdout()
        .write_all(b"\xe4\xb8\xad\xe6\x96\x87\xffOUT")
        .unwrap();
    std::io::stdout().flush().unwrap();
    std::io::stderr()
        .write_all(b"ERR\xfe\xe6\x97\xa5\xe5\xbf\x97")
        .unwrap();
    std::io::stderr().flush().unwrap();
    while !root.join("release").exists() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::fs::write(root.join("finished"), b"done").unwrap();
    std::process::exit(std::env::var("T9_CODE").unwrap().parse().unwrap());
}

#[test]
fn real_cli_streams_before_exit() {
    use std::{io::Read, process::Stdio, time::Duration};
    for code in [0, 7] {
        let root = std::env::temp_dir().join(format!("t9-{}-{code}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_auto-monitor-cli"))
            .args(["run", "--task", "任务", "--module", "模块", "--cwd"])
            .arg(&root)
            .arg("--")
            .arg(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "child_fixture",
                "--nocapture",
                "space 中文 ; $(touch side-effect) &",
            ])
            .env("T9_FIXTURE", "1")
            .env("T9_CWD", &root)
            .env("T9_LITERAL", "space 中文 ; $(touch side-effect) &")
            .env("T9_CODE", code.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        for (stream, mut pipe) in [
            (
                0,
                Box::new(child.stdout.take().unwrap()) as Box<dyn Read + Send>,
            ),
            (
                1,
                Box::new(child.stderr.take().unwrap()) as Box<dyn Read + Send>,
            ),
        ] {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut b = [0; 1024];
                loop {
                    let n = pipe.read(&mut b).unwrap();
                    if n == 0 {
                        break;
                    }
                    tx.send((stream, b[..n].to_vec())).unwrap();
                }
            });
        }
        drop(tx);
        let mut out = Vec::new();
        let mut err = Vec::new();
        while !out.ends_with(b"\xffOUT") || err != b"ERR\xfe\xe6\x97\xa5\xe5\xbf\x97" {
            let (s, b) = rx
                .recv_timeout(Duration::from_secs(12))
                .unwrap_or_else(|error| {
                    panic!(
                        "执行流提前结束：{error}; stdout={}; stderr={}",
                        String::from_utf8_lossy(&out),
                        String::from_utf8_lossy(&err)
                    )
                });
            if s == 0 {
                out.extend(b)
            } else {
                err.extend(b)
            }
        }
        assert!(!root.join("release").exists());
        assert!(!root.join("finished").exists());
        assert!(child.try_wait().unwrap().is_none());
        std::fs::write(root.join("release"), b"go").unwrap();
        for (s, b) in rx {
            if s == 0 {
                out.extend(b)
            } else {
                err.extend(b)
            }
        }
        assert_eq!(child.wait().unwrap().code(), Some(code));
        assert_eq!(out, b"\nrunning 1 test\n\xe4\xb8\xad\xe6\x96\x87\xffOUT");
        assert_eq!(err, b"ERR\xfe\xe6\x97\xa5\xe5\xbf\x97");
        assert!(!root.join("side-effect").exists());
    }
}

#[test]
fn missing_options_and_program_fail() {
    let cases = [
        (
            vec!["run", "--module", "m", "--cwd", ".", "--", "missing"],
            "Missing --task",
        ),
        (
            vec!["run", "--task", "t", "--cwd", ".", "--", "missing"],
            "Missing --module",
        ),
        (
            vec!["run", "--task", "t", "--module", "m", "--", "missing"],
            "Missing --cwd",
        ),
        (
            vec!["run", "--task", "t", "--module", "m", "--cwd", ".", "--"],
            "Missing program",
        ),
        (
            vec![
                "run",
                "--task",
                "t",
                "--module",
                "m",
                "--cwd",
                ".",
                "--",
                "/nonexistent-t9-program",
            ],
            "start",
        ),
    ];
    for (args, diagnostic) in cases {
        let o = Command::new(env!("CARGO_BIN_EXE_auto-monitor-cli"))
            .args(args)
            .output()
            .unwrap();
        assert!(!o.status.success());
        assert!(o.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&o.stderr)
                .to_lowercase()
                .contains(&diagnostic.to_lowercase()),
            "{:?}",
            o
        );
    }
}
