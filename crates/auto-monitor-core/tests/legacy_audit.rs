use auto_monitor_core::{console_session::Session, execution_evidence::digest};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn git(root: &Path, args: &[&str], input: Option<&str>) -> String {
    let mut process = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        process
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    } else {
        drop(process.stdin.take());
    }
    let output = process.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}
fn setup() -> (Fixture, PathBuf, PathBuf, Session, String, String) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!(
        "native-legacy-audit-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&root).unwrap();
    let fixture = Fixture(root.canonicalize().unwrap());
    let project = fixture.0.join("project");
    fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-b", "main"], None);
    git(&project, &["config", "user.name", "审计迁移测试"], None);
    git(&project, &["config", "user.email", "test@localhost"], None);
    fs::write(project.join("README.md"), "original").unwrap();
    git(&project, &["add", "."], None);
    git(&project, &["commit", "-m", "初始化历史审计项目"], None);
    let origin = fixture.0.join("old-run");
    fs::create_dir(&origin).unwrap();
    let key = digest(origin.to_string_lossy().as_bytes())[..20].to_owned();
    let record = format!(".auto-monitor/history/{key}/001-worker.json");
    let content = json!({"version":1,"run":key,"role":"worker","round":1,"result":{"summary":"旧版已执行内容断言","status":"done"}});
    let blob = git(
        &project,
        &["hash-object", "-w", "--stdin"],
        Some(&content.to_string()),
    );
    let private = origin.join("index");
    #[cfg(windows)]
    let private = PathBuf::from(private.to_string_lossy().trim_start_matches(r"\\?\"));
    let git_index = |args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(&project)
            .env("GIT_INDEX_FILE", &private)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git_index(&["read-tree", "--empty"]);
    git_index(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("100644,{blob},{record}"),
    ]);
    let tree = git_index(&["write-tree"]);
    let commit = git(
        &project,
        &["commit-tree", &tree, "-m", "记录旧版真实结论"],
        None,
    );
    let reference = format!("refs/heads/auto-moniter/{key}");
    git(&project, &["update-ref", &reference, &commit], None);
    let checkpoint =
        json!({"commit":commit,"ref":reference,"record":record,"round":1,"role":"worker"});
    let history = json!({"project":project,"ref":reference,"head":commit,"initial":commit,"last_worker":checkpoint,"last_record":checkpoint});
    let state = json!({"cwd":project,"status":"done","git_history":history,"rounds":[{"git_checkpoint":checkpoint}],"usage":{"agent_calls":12}});
    fs::write(origin.join("git-history.json"), history.to_string()).unwrap();
    fs::write(origin.join("state.json"), state.to_string()).unwrap();
    fs::write(origin.join("requirement.md"), "保留历史交付").unwrap();
    fs::write(
        origin.join("report.json"),
        json!({"status":"done","rounds":1,"summary":"历史交付结束","stop_reason":"done"})
            .to_string(),
    )
    .unwrap();
    fs::write(origin.join("supervisor.lock"), "").unwrap();
    let session = Session::open(&fixture.0.join("data"), &[], vec![]).unwrap();
    let imported = session
        .service_operation("legacy-import", json!({"path":origin}))
        .unwrap();
    let id = imported["id"].as_str().unwrap().to_owned();
    (fixture, project, origin, session, id, reference)
}
#[test]
fn imported_python_audit_migrates_archives_restores_and_reads_git_conclusions_without_python_or_checkpoint_changes(
) {
    let (fixture, project, origin, session, id, old) = setup();
    let checkpoint = fs::read(origin.join("state.json")).unwrap();
    let metadata = fs::read(origin.join("git-history.json")).unwrap();
    let source = git(&project, &["rev-parse", "HEAD"], None);
    let index = fs::read(project.join(".git/index")).unwrap();
    let progress = session
        .task_operation(&id, "business-progress", json!({}))
        .unwrap();
    assert_eq!(progress["native_acceptance"], false);
    assert_eq!(progress["assignments"].as_array().unwrap().len(), 1);
    let record = progress["assignments"][0]["delivery_id"].clone();
    let detail = session
        .task_operation(&id, "git-record", json!({"delivery_id":record}))
        .unwrap();
    assert_eq!(detail["audit"]["status"], "historical_verified");
    assert_eq!(
        detail["audit"]["content"]["worker"]["summary"],
        "旧版已执行内容断言"
    );
    assert_eq!(detail["native_acceptance"], false);
    for operation in ["migrate", "cleanup", "restore"] {
        let preview = session
            .task_operation(&id, "audit-history", json!({"operation":operation}))
            .unwrap();
        assert_eq!(preview["repositories"][0]["selected"], true, "{preview}");
        let result = session
            .task_operation(
                &id,
                "audit-history",
                json!({"operation":operation,"apply":true,"revision":preview["revision"]}),
            )
            .unwrap();
        assert!(result["errors"].as_array().unwrap().is_empty(), "{result}");
        if operation == "cleanup" {
            assert!(session
                .task_operation(&id, "git-record", json!({"delivery_id":record}))
                .unwrap_err()
                .contains("归档"));
        }
    }
    let current = old.replace("refs/heads/auto-moniter/", "refs/auto-moniter/");
    assert!(!Command::new("git")
        .arg("-C")
        .arg(&project)
        .args(["rev-parse", "--verify", "--quiet", &old])
        .output()
        .unwrap()
        .status
        .success());
    assert!(!git(&project, &["rev-parse", &current], None).is_empty());
    assert_eq!(
        session
            .task_operation(&id, "git-record", json!({"delivery_id":record}))
            .unwrap()["audit"]["status"],
        "historical_verified"
    );
    assert_eq!(fs::read(origin.join("state.json")).unwrap(), checkpoint);
    assert_eq!(fs::read(origin.join("git-history.json")).unwrap(), metadata);
    assert_eq!(git(&project, &["rev-parse", "HEAD"], None), source);
    assert_eq!(fs::read(project.join(".git/index")).unwrap(), index);
    assert!(fixture
        .0
        .join("data/native-legacy")
        .join(id)
        .join("audit-maintenance.json")
        .is_file());
}
#[test]
fn legacy_audit_keeps_active_changed_and_foreign_records_and_requires_a_current_preview() {
    let (_fixture, _project, origin, session, id, _) = setup();
    let lock = fs::File::open(origin.join("supervisor.lock")).unwrap();
    lock.try_lock().unwrap();
    let preview = session
        .task_operation(&id, "audit-history", json!({"operation":"migrate"}))
        .unwrap();
    assert_eq!(preview["repositories"][0]["selected"], false);
    drop(lock);
    let preview = session
        .task_operation(&id, "audit-history", json!({"operation":"migrate"}))
        .unwrap();
    assert_eq!(preview["repositories"][0]["selected"], true);
    assert!(session
        .task_operation(
            &id,
            "audit-history",
            json!({"operation":"migrate","apply":true,"revision":"old"})
        )
        .is_err());
    assert!(session
        .task_operation(&id, "git-record", json!({"delivery_id":"foreign"}))
        .is_err());
    let path = origin.join("state.json");
    let mut state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["status"] = json!("running");
    fs::write(&path, state.to_string()).unwrap();
    let preview = session
        .task_operation(&id, "audit-history", json!({"operation":"migrate"}))
        .unwrap();
    assert_eq!(preview["repositories"][0]["selected"], false);
    assert!(preview["repositories"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("导入后变化"));
}

#[test]
fn historical_git_details_report_actual_current_branch_membership() {
    let (_fixture, project, _origin, session, id, reference) = setup();
    let progress = session
        .task_operation(&id, "business-progress", json!({}))
        .unwrap();
    let selection = json!({"delivery_id":progress["assignments"][0]["delivery_id"]});
    let before = session
        .task_operation(&id, "git-record", selection.clone())
        .unwrap();
    assert_eq!(before["source_branch"], "main");
    assert_eq!(before["present_in_source"], false);
    let head = git(&project, &["rev-parse", &reference], None);
    git(
        &project,
        &["checkout", "-b", "historical-view", &head],
        None,
    );
    let after = session
        .task_operation(&id, "git-record", selection)
        .unwrap();
    assert_eq!(after["source_branch"], "historical-view");
    assert_eq!(after["present_in_source"], true);
    assert_eq!(after["native_acceptance"], false);
}
