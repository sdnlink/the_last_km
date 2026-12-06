use auto_monitor_core::{
    console_session::{CreateTask, Session},
    native_retention,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
struct Root(PathBuf);
impl Root {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "native-retention-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture(root: &Path) -> (Session, String, PathBuf) {
    let session = Session::open(root, &[], vec![]).unwrap();
    let input:CreateTask=serde_json::from_value(json!({"name":"保留策略验证","modules":[{"name":"日志","program":std::env::current_exe().unwrap(),"cwd":root,"args":[]}],"retention":{"auto_prune":false,"keep_turns":1,"max_aggregate_log_mb":1}})).unwrap();
    let task = session.create_task(input).unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    drop(session);
    let record = root.join("native-tasks").join(format!("{id}.json"));
    let mut value: Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    value["attempts"] = json!({"module-1":3});
    fs::write(&record, serde_json::to_vec(&value).unwrap()).unwrap();
    let logs = root.join("native-logs").join(&id).join("module-1");
    fs::create_dir_all(&logs).unwrap();
    for n in 1..=3 {
        fs::write(
            logs.join(format!("{n}.stdout")),
            vec![b'a'; 2 * 1024 * 1024],
        )
        .unwrap();
    }
    fs::write(logs.join("unknown.bin"), "keep me").unwrap();
    (Session::open(root, &[], vec![]).unwrap(), id, logs)
}
#[test]
fn cleanup_uses_current_preview_retains_unknown_files_and_resets_pagination() {
    let root = Root::new();
    let (session, id, logs) = fixture(&root.0);
    let before = session
        .task_operation(
            &id,
            "read-log",
            json!({"module_id":"module-1","attempt":3,"stream":"stdout","limit":4}),
        )
        .unwrap();
    assert_eq!(before["discarded_bytes"], 0);
    let preview = session
        .task_operation(&id, "retention-preview", json!({}))
        .unwrap();
    assert_eq!(preview["selected_files"], 3);
    fs::write(logs.join("1.stdout"), "changed").unwrap();
    assert!(session
        .task_operation(
            &id,
            "retention-apply",
            json!({"revision":preview["revision"]})
        )
        .unwrap_err()
        .contains("预览已变化"));
    let preview = session
        .task_operation(&id, "retention-preview", json!({}))
        .unwrap();
    let result = session
        .task_operation(
            &id,
            "retention-apply",
            json!({"revision":preview["revision"]}),
        )
        .unwrap();
    assert_eq!(result["removed_files"], 3);
    assert!(!logs.join("1.stdout").exists());
    assert!(!logs.join("2.stdout").exists());
    assert_eq!(fs::metadata(logs.join("3.stdout")).unwrap().len(), 1048576);
    assert_eq!(
        fs::read_to_string(logs.join("unknown.bin")).unwrap(),
        "keep me"
    );
    let read=session.task_operation(&id,"read-log",json!({"module_id":"module-1","attempt":3,"stream":"stdout","offset":4,"discarded_bytes":0,"limit":8})).unwrap();
    assert_eq!(read["reset_required"], true);
    assert_eq!(read["offset"], 0);
    assert_eq!(read["discarded_bytes"], 1048576);
    assert!(session
        .task_operation(
            &id,
            "read-log",
            json!({"module_id":"module-1","attempt":1,"stream":"stdout"})
        )
        .unwrap_err()
        .contains("已按保留策略清理"));
    drop(session);
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let settings = session
        .task_operation(&id, "retention-settings", json!({}))
        .unwrap();
    assert_eq!(settings["policy"]["auto_prune"], false);
    assert_eq!(
        session
            .task_operation(&id, "retention-preview", json!({}))
            .unwrap()["selected_files"],
        0
    );
}
#[test]
fn policies_validate_numbers_bind_revisions_and_support_inheritance() {
    let root = Root::new();
    let (session, id, _) = fixture(&root.0);
    let initial = native_retention::settings(&root.0, &json!({})).unwrap();
    let next = native_retention::settings(
        &root.0,
        &json!({"revision":initial["revision"],"policy":{"keep_turns":4,"auto_prune":false}}),
    )
    .unwrap();
    assert!(native_retention::settings(
        &root.0,
        &json!({"revision":initial["revision"],"policy":{"keep_turns":2}})
    )
    .is_err());
    for policy in [
        json!({"keep_turns":-1}),
        json!({"min_age_days":1.5}),
        json!({"max_aggregate_log_mb":1025}),
        json!({"unknown":true}),
    ] {
        assert!(native_retention::settings(
            &root.0,
            &json!({"revision":next["revision"],"policy":policy})
        )
        .is_err());
    }
    let view = session
        .task_operation(&id, "retention-settings", json!({}))
        .unwrap();
    let inherited = session
        .task_operation(
            &id,
            "retention-settings",
            json!({"revision":view["revision"],"inherit":true}),
        )
        .unwrap();
    assert_eq!(inherited["policy"]["keep_turns"], 4);
    assert_eq!(inherited["inherited"], true);
    let disabled=session.task_operation(&id,"retention-settings",json!({"revision":inherited["revision"],"policy":{"keep_turns":0,"max_aggregate_log_mb":0}})).unwrap();
    assert_eq!(disabled["policy"]["keep_turns"], 0);
    assert_eq!(
        session
            .task_operation(&id, "retention-preview", json!({}))
            .unwrap()["selected_files"],
        0
    );
}
#[test]
fn archived_logs_require_age_and_retention_count_and_remain_restorable() {
    let root = Root::new();
    let (session, id, logs) = fixture(&root.0);
    session.task_operation(&id, "archive", json!({})).unwrap();
    assert_eq!(
        native_retention::preview(&root.0, &json!({"task_id":id})).unwrap()["selected_files"],
        0
    );
    let record = root.0.join("native-archive").join(format!("{id}.json"));
    let mut value: Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    value["task"]["status"] = json!("Succeeded");
    value["retention"]["keep_archived_tasks"] = json!(0);
    value["retention"]["archive_min_age_days"] = json!(0);
    fs::write(record, serde_json::to_vec(&value).unwrap()).unwrap();
    let preview = native_retention::preview(&root.0, &json!({"task_id":id})).unwrap();
    assert_eq!(preview["selected_files"], 3);
    session
        .service_operation(
            "retention-apply",
            json!({"task_id":id,"revision":preview["revision"]}),
        )
        .unwrap();
    session
        .service_operation("restore-task", json!({"task_id":id}))
        .unwrap();
    assert!(logs.join("unknown.bin").exists());
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
}
#[cfg(unix)]
#[test]
fn symlink_log_is_rejected_without_touching_its_target() {
    use std::os::unix::fs::symlink;
    let root = Root::new();
    let (session, id, logs) = fixture(&root.0);
    let outside = root.0.join("outside");
    fs::write(&outside, "protected").unwrap();
    fs::remove_file(logs.join("1.stdout")).unwrap();
    symlink(&outside, logs.join("1.stdout")).unwrap();
    assert!(session
        .task_operation(&id, "retention-preview", json!({}))
        .unwrap_err()
        .contains("符号链接"));
    assert_eq!(fs::read_to_string(outside).unwrap(), "protected");
}
#[test]
#[ignore = "real log-producing child used below"]
fn bounded_log_child() {
    let mut out = std::io::stdout().lock();
    out.write_all(&vec![b'x'; 3 * 1024 * 1024]).unwrap();
    out.write_all(b"retained-tail").unwrap();
    out.flush().unwrap();
}
#[test]
fn live_aggregate_limit_keeps_actual_tail_and_reports_discarded_prefix() {
    let root = Root::new();
    let session = Session::open(&root.0, &[], vec![]).unwrap();
    let input:CreateTask=serde_json::from_value(json!({"name":"有界聚合日志","retention":{"max_aggregate_log_mb":1},"modules":[{"name":"产生日志","program":std::env::current_exe().unwrap(),"cwd":root.0,"args":["--ignored","--exact","bounded_log_child","--nocapture","--quiet"]}]})).unwrap();
    let task = session.create_task(input).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
    let log = root
        .0
        .join("native-logs")
        .join(id)
        .join("module-1/1.stdout");
    let bytes = fs::read(log).unwrap();
    assert_eq!(bytes.len(), 1048576);
    assert!(String::from_utf8_lossy(&bytes).contains("retained-tail"));
    let history = session
        .task_operation(id, "log-history", json!({"module_id":"module-1"}))
        .unwrap();
    assert!(
        history["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["file"] == "1.stdout"
                && row["discarded_bytes"].as_u64().unwrap() > 2097152)
    );
}
