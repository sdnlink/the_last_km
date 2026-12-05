pub use auto_monitor_core::Task;
#[path = "../src/storage.rs"]
mod instrumented;
use auto_monitor_core::storage::{load_task, save_task};
use auto_monitor_core::RunStatus;
use std::fs;
#[test]
fn replacement_and_commit_failure_preserve_snapshots() {
    let dir = std::env::temp_dir().join(format!("write-safety-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("task.json");
    let other = dir.join("other.json");
    let a = Task {
        id: "A".into(),
        name: "原任务".into(),
        status: RunStatus::Pending,
        modules: vec![],
    };
    let b = Task {
        id: "B".into(),
        name: "新任务".into(),
        status: RunStatus::Succeeded,
        modules: vec![],
    };
    save_task(&path, &a).unwrap();
    save_task(&other, &a).unwrap();
    let original = "{\"id\":\"A\",\"name\":\"原任务\",\"status\":\"Pending\",\"modules\":[]}\n"
        .as_bytes()
        .to_vec();
    assert_eq!(fs::read(&path).unwrap(), original);
    instrumented::FAIL_REPLACE.with(|f| f.set(true));
    let error = instrumented::save_task(&path, &b).unwrap_err();
    assert!(matches!(error, instrumented::StorageError::Io(_)));
    println!(
        "actual OS replacement rejected a child path of the synced regular temporary file: {error}"
    );
    instrumented::FAIL_REPLACE.with(|f| f.set(false));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(instrumented::load_task(&path).unwrap(), a);
    assert_eq!(fs::read(&other).unwrap(), original);
    assert_eq!(load_task(&other).unwrap(), a);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    save_task(&path, &b).unwrap();
    assert_eq!(load_task(&path).unwrap(), b);
    let disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        disk,
        serde_json::json!({"id":"B","name":"新任务","status":"Succeeded","modules":[]})
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    fs::remove_dir_all(dir).unwrap();
}
