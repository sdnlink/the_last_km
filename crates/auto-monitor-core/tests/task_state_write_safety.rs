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

#[test]
fn interrupted_design_document_write_keeps_the_previous_bytes() {
    let dir = std::env::temp_dir().join(format!("design-write-safety-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("design.md");
    let original = "# 原详设\n".as_bytes();
    instrumented::save_text(&path, original).unwrap();
    instrumented::FAIL_REPLACE.with(|flag| flag.set(true));
    assert!(instrumented::save_text(&path, "# 新详设\n".as_bytes()).is_err());
    instrumented::FAIL_REPLACE.with(|flag| flag.set(false));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn windows_reader_sharing_conflicts_retry_only_replacement_and_keep_the_old_snapshot_on_timeout() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};
    let root = std::env::temp_dir().join(format!("snapshot-sharing-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("task.json");
    let old = Task {
        id: "old".into(),
        name: "原检查点".into(),
        status: RunStatus::Pending,
        modules: vec![],
    };
    let new = Task {
        id: "new".into(),
        name: "新检查点".into(),
        status: RunStatus::Succeeded,
        modules: vec![],
    };
    save_task(&path, &old).unwrap();
    // Reader deliberately omits FILE_SHARE_DELETE, matching a short-lived scanner.
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(reader);
    });
    save_task(&path, &new).unwrap();
    thread.join().unwrap();
    assert_eq!(load_task(&path).unwrap(), new);
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    let started = Instant::now();
    assert!(save_task(&path, &old).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(load_task(&path).unwrap(), new);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    drop(reader);
    save_task(&path, &old).unwrap();
    assert_eq!(load_task(path).unwrap(), old);
    fs::remove_dir_all(root).unwrap();
}
