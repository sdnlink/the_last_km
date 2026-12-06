#![cfg(windows)]
use auto_monitor_core::{
    execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts},
    native_isolation::isolate_role,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture() -> Directory {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "windows-protection-{}-{}-中文 space",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    for name in [
        "worktree/protected tests",
        "execution",
        "cache",
        "metadata/private",
        "metadata/shared",
    ] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    for name in [
        "worktree/source.txt",
        "worktree/locked.txt",
        "worktree/protected tests/case.txt",
        "metadata/private/HEAD",
        "metadata/shared/HEAD",
    ] {
        fs::write(root.join(name), "original").unwrap();
    }
    fs::write(root.join("worktree/.git"), "gitdir: ../metadata/private\n").unwrap();
    fs::write(root.join("metadata/private/commondir"), "../shared\n").unwrap();
    fs::hard_link(
        root.join("worktree/locked.txt"),
        root.join("execution/hard-link.txt"),
    )
    .unwrap();
    Directory(root)
}
fn request(root: &Directory, read_only: bool) -> ExecutionRequest {
    ExecutionRequest {
        program: std::env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--exact",
            "windows_protected_child",
            "--nocapture",
        ]
        .into_iter()
        .map(Into::into)
        .collect(),
        cwd: root.0.join("worktree"),
        environment: vec![
            ("WINDOWS_PROTECTION_ROOT".into(), root.0.as_os_str().into()),
            (
                "WINDOWS_PROTECTION_READ_ONLY".into(),
                read_only.to_string().into(),
            ),
        ],
    }
}
#[test]
#[ignore = "Windows role subprocess launched by its parent"]
fn windows_protected_child() {
    let root = PathBuf::from(std::env::var_os("WINDOWS_PROTECTION_ROOT").unwrap());
    let read_only = std::env::var("WINDOWS_PROTECTION_READ_ONLY").unwrap() == "true";
    assert_eq!(
        fs::write(root.join("worktree/source.txt"), "changed").is_err(),
        read_only
    );
    for path in [
        "worktree/locked.txt",
        "worktree/protected tests/case.txt",
        "worktree/.git",
        "metadata/private/HEAD",
    ] {
        assert_eq!(
            fs::read_to_string(root.join(path)).unwrap(),
            if path.ends_with(".git") {
                "gitdir: ../metadata/private\n"
            } else {
                "original"
            }
        );
        assert!(fs::write(root.join(path), "forbidden").is_err(), "{path}");
        assert!(fs::remove_file(root.join(path)).is_err(), "{path}");
        assert!(
            fs::rename(root.join(path), root.join("execution/moved.txt")).is_err(),
            "{path}"
        );
    }
    // An unprotected hard-link name may be unlinked independently on Windows.
    // Its file content must still obey the sharing guard on the protected name.
    let alias = root.join("execution/hard-link.txt");
    assert!(fs::write(&alias, "forbidden alias write").is_err());
    let _ = fs::remove_file(alias);
    assert_eq!(
        fs::read_to_string(root.join("worktree/locked.txt")).unwrap(),
        "original"
    );
    fs::write(root.join("execution/replacement.txt"), "replacement").unwrap();
    assert!(fs::rename(
        root.join("execution/replacement.txt"),
        root.join("worktree/locked.txt")
    )
    .is_err());
    assert!(fs::rename(
        root.join("worktree/protected tests"),
        root.join("worktree/moved-tests")
    )
    .is_err());
    fs::write(root.join("execution/report.json"), "actual result").unwrap();
    fs::write(root.join("cache/build.txt"), "build output").unwrap();
    // Existing-path guards deliberately do not claim a new-path boundary.
    fs::write(
        root.join("worktree/new-path.txt"),
        "not isolated by handles",
    )
    .unwrap();
    let status = std::process::Command::new("cmd")
        .args(["/D", "/C", "echo forbidden>locked.txt"])
        .current_dir(root.join("worktree"))
        .status()
        .unwrap();
    assert!(!status.success());
}
#[test]
fn windows_protection_survives_child_execution_and_releases_without_metadata_changes() {
    for read_only in [false, true] {
        let root = fixture();
        let mut request = request(&root, read_only);
        let guard = isolate_role(
            &mut request,
            &root.0.join("execution"),
            Some(&root.0.join("cache")),
            read_only,
            &[
                "./LOCKED.txt".into(),
                "protected tests".into(),
                "not-created.txt".into(),
            ],
        )
        .unwrap();
        assert_eq!(guard.receipt()["full_write_boundary"], false);
        assert!(guard.receipt()["protected_entries"].as_u64().unwrap() >= 5);
        // Other tasks' accepted commits must still be able to update shared Git metadata.
        fs::write(root.0.join("metadata/shared/HEAD"), "independent task").unwrap();
        let result = run_with_limits(
            &request,
            ExecutionTimeouts {
                turn_timeout: Duration::from_secs(15),
                idle_timeout: Duration::from_secs(15),
            },
            |_| {},
        )
        .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!root.0.join("worktree/not-created.txt").exists());
        assert_eq!(
            fs::read_to_string(root.0.join("worktree/locked.txt")).unwrap(),
            "original"
        );
        assert!(!fs::metadata(root.0.join("worktree/locked.txt"))
            .unwrap()
            .permissions()
            .readonly());
        drop(guard);
        fs::write(root.0.join("worktree/locked.txt"), "normal user edit").unwrap();
        fs::write(root.0.join("metadata/private/HEAD"), "normal publication").unwrap();
    }
}
#[test]
fn a_conflicting_writer_prevents_launch_and_partial_guards_are_released() {
    let root = fixture();
    let writer = fs::OpenOptions::new()
        .write(true)
        .open(root.0.join("worktree/protected tests/case.txt"))
        .unwrap();
    let mut request = request(&root, true);
    let error = match isolate_role(&mut request, &root.0.join("execution"), None, true, &[]) {
        Ok(_) => panic!("保护建立失败时不得启动角色"),
        Err(error) => error,
    };
    assert!(error.contains("Windows 文件写保护"));
    drop(writer);
    fs::write(root.0.join("worktree/locked.txt"), "released after failure").unwrap();
    fs::write(root.0.join("metadata/private/HEAD"), "released metadata").unwrap();
}

#[test]
fn transient_write_sharing_conflicts_reuse_the_same_guard_attempt() {
    let root = fixture();
    let writer = fs::OpenOptions::new()
        .write(true)
        .open(root.0.join("worktree/locked.txt"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        drop(writer);
    });
    let mut request = request(&root, true);
    let guard = isolate_role(&mut request, &root.0.join("execution"), None, true, &[]).unwrap();
    release.join().unwrap();
    assert!(fs::write(root.0.join("worktree/locked.txt"), "still protected").is_err());
    drop(guard);
    fs::write(root.0.join("worktree/locked.txt"), "released").unwrap();
}
