#![cfg(any(target_os = "linux", target_os = "macos"))]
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

#[test]
#[ignore = "filesystem isolation child, explicitly launched by its parent"]
fn isolated_filesystem_child() {
    let root = PathBuf::from(std::env::var_os("AUTO_MONITOR_ISOLATION_ROOT").unwrap());
    let workspace = root.join("worktree");
    let read_only = std::env::var("AUTO_MONITOR_ISOLATION_READ_ONLY").unwrap() == "true";
    #[cfg(target_os = "linux")]
    {
        let private = PathBuf::from("/tmp")
            .join(format!("codex-bwrap-synthetic-mount-targets-{}", unsafe {
                libc::geteuid()
            }));
        fs::create_dir(&private).unwrap();
        let registry = private.join("lock");
        fs::write(&registry, "private runtime state").unwrap();
        assert_eq!(
            fs::read_to_string(&registry).unwrap(),
            "private runtime state"
        );
        let marker = private.join(format!("auto-monitor-probe-{}", std::process::id()));
        fs::write(&marker, "isolated").unwrap();
        fs::write(
            root.join("execution/private-temporary-path"),
            marker.to_str().unwrap(),
        )
        .unwrap();
        if read_only {
            // Reproduce Codex's nested workspace-write sandbox: synthetic
            // protected mount targets cannot be created in a read-only cwd.
            let nested = |cwd: &std::path::Path| {
                std::process::Command::new("/usr/bin/bwrap")
                    .args(["--ro-bind", "/", "/", "--bind"])
                    .arg(cwd)
                    .arg(cwd)
                    .arg("--dir")
                    .arg(cwd.join(".agents"))
                    .args(["--chdir"])
                    .arg(cwd)
                    .args(["--", "/bin/pwd"])
                    .output()
                    .unwrap()
            };
            let source = nested(&workspace);
            assert!(!source.status.success());
            assert!(String::from_utf8_lossy(&source.stderr).contains("Read-only file system"));
            let execution = nested(&root.join("execution"));
            assert!(
                execution.status.success(),
                "{}",
                String::from_utf8_lossy(&execution.stderr)
            );
            assert!(!workspace.join(".agents").exists());
        }
    }
    assert_eq!(
        fs::read_to_string(workspace.join("source.txt")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::write(workspace.join("source.txt"), "changed").is_err(),
        read_only
    );
    let git_marker = workspace.join(".git");
    let git_target = if git_marker.is_dir() {
        git_marker.join("HEAD")
    } else {
        git_marker
    };
    assert!(fs::write(&git_target, "bad reference").is_err());
    let locked_file = workspace.join("locked.txt");
    let locked_directory = workspace.join("protected tests");
    assert!(fs::write(&locked_file, "bad file change").is_err());
    assert!(fs::remove_file(&locked_file).is_err());
    assert!(fs::rename(&locked_file, workspace.join("moved-file")).is_err());
    assert!(fs::write(locked_directory.join("case.txt"), "bad test change").is_err());
    assert!(fs::write(locked_directory.join("new-case.txt"), "new test").is_err());
    assert!(fs::rename(&locked_directory, workspace.join("moved-tests")).is_err());
    assert!(fs::write(workspace.join("test-alias/case.txt"), "bad alias change").is_err());
    let replacement = root.join("execution/replacement.txt");
    fs::write(&replacement, "replacement").unwrap();
    assert!(fs::rename(replacement, &locked_file).is_err());
    let mut protected_files = vec![
        git_target,
        root.join("peer/source.txt"),
        locked_file,
        locked_directory.join("case.txt"),
    ];
    if read_only {
        protected_files.push(workspace.join("source.txt"));
    }
    for (index, source) in protected_files.iter().enumerate() {
        let alias = root.join("execution").join(format!("hard-link-{index}"));
        if fs::hard_link(source, &alias).is_ok() {
            assert!(fs::write(alias, "bad hard-link change").is_err());
        }
    }
    assert!(fs::rename(workspace.join(".git"), workspace.join("moved-git")).is_err());
    assert!(fs::write(root.join("peer/source.txt"), "bad peer change").is_err());
    assert!(fs::write(root.join("outside.txt"), "bad outside change").is_err());
    assert!(fs::write(
        root.join("execution/peer-link/source.txt"),
        "bad symlink change"
    )
    .is_err());
    fs::write(root.join("execution/report.json"), "actual role result").unwrap();
    fs::write(root.join("cache/result.bin"), "shared build result").unwrap();
    let result = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg("printf forbidden > \"$AUTO_MONITOR_ISOLATION_ROOT/peer/child-write\"")
        .status()
        .unwrap();
    assert!(!result.success());
}

struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn role_isolation_preserves_execution_and_cache_writes_and_protects_source_and_git() {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    for (read_only, git_directory) in [(true, true), (true, false), (false, true), (false, false)] {
        let root = std::env::temp_dir().join(format!(
            "native-isolation-{}-{}-中文 \"quoted\" space",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _directory = Directory(root.clone());
        for directory in ["worktree", "peer", "execution", "cache"] {
            fs::create_dir_all(root.join(directory)).unwrap();
        }
        for file in ["worktree/source.txt", "peer/source.txt"] {
            fs::write(root.join(file), "original").unwrap();
        }
        fs::write(root.join("worktree/locked.txt"), "protected file").unwrap();
        fs::create_dir(root.join("worktree/protected tests")).unwrap();
        fs::write(
            root.join("worktree/protected tests/case.txt"),
            "protected test",
        )
        .unwrap();
        std::os::unix::fs::symlink(
            root.join("worktree/protected tests"),
            root.join("worktree/test-alias"),
        )
        .unwrap();
        let git_target = if git_directory {
            fs::create_dir(root.join("worktree/.git")).unwrap();
            root.join("worktree/.git/HEAD")
        } else {
            root.join("worktree/.git")
        };
        fs::write(&git_target, "original").unwrap();
        std::os::unix::fs::symlink(root.join("peer"), root.join("execution/peer-link")).unwrap();
        let mut request = ExecutionRequest {
            program: std::env::current_exe().unwrap(),
            args: [
                "--ignored",
                "--exact",
                "isolated_filesystem_child",
                "--nocapture",
            ]
            .into_iter()
            .map(Into::into)
            .collect(),
            cwd: root.join("worktree"),
            environment: vec![
                (
                    "AUTO_MONITOR_ISOLATION_ROOT".into(),
                    root.as_os_str().into(),
                ),
                (
                    "AUTO_MONITOR_ISOLATION_READ_ONLY".into(),
                    read_only.to_string().into(),
                ),
            ],
        };
        let _protection = isolate_role(
            &mut request,
            &root.join("execution"),
            Some(&root.join("cache")),
            read_only,
            &[
                "locked.txt".into(),
                "test-alias".into(),
                "not-created.txt".into(),
            ],
        )
        .unwrap();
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
        assert!(!result.timed_out);
        #[cfg(target_os = "linux")]
        {
            let private =
                fs::read_to_string(root.join("execution/private-temporary-path")).unwrap();
            assert!(
                !PathBuf::from(private).exists(),
                "角色临时文件不能写入宿主机 /tmp"
            );
        }
        assert_eq!(
            fs::read_to_string(root.join("worktree/locked.txt")).unwrap(),
            "protected file"
        );
        assert_eq!(
            fs::read_to_string(root.join("worktree/protected tests/case.txt")).unwrap(),
            "protected test"
        );
        assert!(!root.join("worktree/not-created.txt").exists());
        assert_eq!(
            fs::read_to_string(root.join("execution/report.json")).unwrap(),
            "actual role result"
        );
        assert_eq!(
            fs::read_to_string(root.join("cache/result.bin")).unwrap(),
            "shared build result"
        );
        assert_eq!(
            fs::read_to_string(root.join("worktree/source.txt")).unwrap(),
            if read_only { "original" } else { "changed" }
        );
        assert_eq!(fs::read_to_string(&git_target).unwrap(), "original");
        assert!(!root.join("peer/child-write").exists());
        assert!(!root.join("worktree/moved-git").exists());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn private_temporary_files_keep_external_script_arguments_readable() {
    let root = std::env::temp_dir().join(format!("native-tmp-{}", std::process::id()));
    let helper = std::env::temp_dir().join(format!("native-tmp-helper-{}", std::process::id()));
    let _root = Directory(root.clone());
    let _helper = Directory(helper.clone());
    for directory in [
        root.join("workspace/.git"),
        root.join("execution"),
        helper.clone(),
    ] {
        fs::create_dir_all(directory).unwrap();
    }
    let script = helper.join("check.sh");
    fs::write(&script, "printf 'runtime ready' > \"$1\"\n").unwrap();
    let output = root.join("execution/result.txt");
    let mut request = ExecutionRequest {
        program: "/bin/sh".into(),
        args: vec![script.into_os_string(), output.clone().into_os_string()],
        cwd: root.join("workspace"),
        environment: vec![],
    };
    let _guard = isolate_role(&mut request, &root.join("execution"), None, true, &[]).unwrap();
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
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read_to_string(output).unwrap(), "runtime ready");
}
