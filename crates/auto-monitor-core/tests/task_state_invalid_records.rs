use std::fs;
use std::io::ErrorKind;

use auto_monitor_core::storage::{load_task, StorageError};
use auto_monitor_core::{Module, ModuleStatus, RunStatus, Task};

#[test]
fn invalid_snapshots_fail_without_mutation_or_affecting_valid_tasks() {
    let directory = std::env::temp_dir().join(format!(
        "auto-monitor-invalid-records-{}",
        std::process::id()
    ));
    fs::create_dir(&directory).unwrap();
    let missing = directory.join("missing.json");
    match load_task(&missing).unwrap_err() {
        StorageError::Io(error) => assert_eq!(error.kind(), ErrorKind::NotFound),
        other => panic!("missing file must produce an I/O error: {other:?}"),
    }
    assert!(!missing.exists());

    let valid_bytes = r#"{"id":"task-valid","name":"有效任务","status":"Running","modules":[{"id":"module-b","name":"第二模块","status":"Failed"},{"id":"module-a","name":"第一模块","status":"Pending"}]}"#.as_bytes();
    let valid = directory.join("valid.json");
    fs::write(&valid, valid_bytes).unwrap();
    let expected = Task {
        id: "task-valid".into(),
        name: "有效任务".into(),
        status: RunStatus::Running,
        modules: vec![
            Module {
                id: "module-b".into(),
                name: "第二模块".into(),
                status: ModuleStatus::Failed,
            },
            Module {
                id: "module-a".into(),
                name: "第一模块".into(),
                status: ModuleStatus::Pending,
            },
        ],
    };
    let cases: [(&str, &[u8]); 7] = [
        ("truncated", br#"{"id":"cut","name":"unfinished"#),
        ("illegal", b"not JSON\xff\n"),
        (
            "missing-id",
            br#"{"name":"x","status":"Pending","modules":[]}"#,
        ),
        (
            "missing-name",
            br#"{"id":"x","status":"Pending","modules":[]}"#,
        ),
        ("missing-status", br#"{"id":"x","name":"x","modules":[]}"#),
        (
            "missing-modules",
            br#"{"id":"x","name":"x","status":"Pending"}"#,
        ),
        (
            "missing-module-status",
            br#"{"id":"x","name":"x","status":"Pending","modules":[{"id":"m","name":"m"}]}"#,
        ),
    ];
    for (name, bytes) in cases {
        let path = directory.join(format!("{name}.json"));
        fs::write(&path, bytes).unwrap();
        match load_task(&path).unwrap_err() {
            StorageError::Json(_) => {}
            other => panic!("{name} must produce a JSON error: {other:?}"),
        }
        assert_eq!(fs::read(&path).unwrap(), bytes, "{name} changed");
        assert_eq!(load_task(&valid).unwrap(), expected);
        assert_eq!(fs::read(&valid).unwrap(), valid_bytes);
    }
    assert!(!missing.exists());
    // Keep the input files in the execution directory for independent review.
}
