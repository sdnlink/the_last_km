use auto_monitor_core::{
    execution::{run_with_limits, ExecutionOptions, ExecutionRequest, ExecutionTimeouts},
    process_resources::ProcessLimits,
};
use std::{fs, io::Write, path::PathBuf, time::Duration};
fn request(mode: &str, root: &std::path::Path) -> ExecutionRequest {
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--exact",
            "resource_child",
            "--nocapture",
            "--quiet",
        ]
        .into_iter()
        .map(Into::into)
        .collect(),
        cwd: root.to_path_buf(),
        environment: vec![("RESOURCE_TEST_MODE".into(), mode.into())],
    }
}
static SEQUENCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn temporary() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "native-resource-{}-{}-{}",
        SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&p).unwrap();
    p
}
#[test]
#[ignore = "controlled resource child"]
fn resource_child() {
    let mode = std::env::var("RESOURCE_TEST_MODE").unwrap();
    match mode.as_str() {
        "allocate" => {
            let mut memory = Vec::<u8>::new();
            let result = memory.try_reserve_exact(512 * 1024 * 1024);
            println!("allocation_denied={}", result.is_err());
            assert!(result.is_err());
        }
        "write" => {
            let mut file = fs::File::create("bounded.bin").unwrap();
            let buffer = vec![0u8; 2 * 1024 * 1024];
            let result = file.write_all(&buffer);
            println!("write_denied={}", result.is_err());
        }
        "limits" => {
            #[cfg(unix)]
            unsafe {
                let mut memory = std::mem::zeroed::<libc::rlimit>();
                let mut file = memory;
                assert_eq!(libc::getrlimit(libc::RLIMIT_AS, &mut memory), 0);
                assert_eq!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut file), 0);
                println!("native_limits={} {}", memory.rlim_cur, file.rlim_cur);
                let output = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--ignored",
                        "--exact",
                        "resource_child",
                        "--nocapture",
                        "--quiet",
                    ])
                    .env("RESOURCE_TEST_MODE", "write")
                    .output()
                    .unwrap();
                assert!(
                    !output.status.success()
                        || String::from_utf8_lossy(&output.stdout).contains("write_denied=true")
                );
            }
        }
        "tree" => {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "resource_child",
                    "--nocapture",
                    "--quiet",
                ])
                .env("RESOURCE_TEST_MODE", "descendant")
                .spawn()
                .unwrap();
            for _ in 0..100 {
                if std::path::Path::new("descendant-ready").exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            println!("tree_ready");
            std::io::stdout().flush().unwrap();
            let _ = child.wait();
        }
        "descendant" => {
            fs::write("descendant-ready", "ready").unwrap();
            std::thread::sleep(Duration::from_secs(2));
            fs::write("escaped-child", "must not survive stop").unwrap();
        }
        _ => panic!("unexpected mode"),
    }
}
#[test]
#[cfg(not(target_os = "macos"))]
fn native_memory_limit_rejects_an_oversized_allocation() {
    let root = temporary();
    let result = run_with_limits(
        &request("allocate", &root),
        ExecutionOptions::from(ExecutionTimeouts {
            turn_timeout: Duration::from_secs(5),
            idle_timeout: Duration::ZERO,
        })
        .with_process_limits(ProcessLimits {
            memory_bytes: 256 * 1024 * 1024,
            file_bytes: 0,
        }),
        |_| {},
    )
    .unwrap();
    assert!(
        result.status.success(),
        "{:?} {}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("allocation_denied=true"));
    fs::remove_dir_all(root).unwrap();
}
#[test]
#[cfg(unix)]
fn file_limit_is_inherited_by_descendants_and_parent_limits_remain_unchanged() {
    let root = temporary();
    let mut before = unsafe { std::mem::zeroed::<libc::rlimit>() };
    unsafe {
        assert_eq!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut before), 0);
    }
    let result = run_with_limits(
        &request("limits", &root),
        ExecutionOptions::from(ExecutionTimeouts {
            turn_timeout: Duration::from_secs(5),
            idle_timeout: Duration::ZERO,
        })
        .with_process_limits(ProcessLimits {
            memory_bytes: 0,
            file_bytes: 1024 * 1024,
        }),
        |_| {},
    )
    .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout)
        .lines()
        .any(|line| line.starts_with("native_limits=") && line.ends_with(" 1048576")));
    assert!(fs::metadata(root.join("bounded.bin")).unwrap().len() <= 1024 * 1024);
    let mut after = before;
    unsafe {
        assert_eq!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut after), 0);
    }
    assert_eq!(
        (before.rlim_cur, before.rlim_max),
        (after.rlim_cur, after.rlim_max)
    );
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn stopping_a_role_terminates_its_descendants() {
    let root = temporary();
    let mut ready = false;
    let result = run_with_limits(
        &request("tree", &root),
        ExecutionTimeouts {
            turn_timeout: Duration::from_secs(5),
            idle_timeout: Duration::ZERO,
        }
        .with_stop_request(&|| root.join("descendant-ready").exists()),
        |event| {
            ready |= String::from_utf8_lossy(&event.bytes).contains("tree_ready");
        },
    )
    .unwrap();
    assert_eq!(result.interruption, Some("stop requested"));
    std::thread::sleep(Duration::from_millis(2200));
    assert!(!root.join("escaped-child").exists());
    let _ = ready;
    fs::remove_dir_all(root).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn unsupported_memory_limit_is_rejected_before_starting_a_child() {
    assert_eq!(
        ProcessLimits {
            memory_bytes: 1,
            file_bytes: 0
        }
        .validate()
        .unwrap_err()
        .kind(),
        std::io::ErrorKind::Unsupported
    );
    ProcessLimits {
        memory_bytes: 0,
        file_bytes: 1024,
    }
    .validate()
    .unwrap();
}
