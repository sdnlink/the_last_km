use auto_monitor_core::console_session::Session;
use auto_monitor_core::{storage::save_task, Module, ModuleStatus, RunStatus, Task};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "tauri-task-loading-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn empty_and_missing_task_inputs() {
    let empty = Session::load(&[], vec![]).unwrap();
    assert!(empty.tasks().is_empty());
    assert!(empty.list_tasks().is_empty());
    let directory = TestDirectory::new();
    assert!(Session::load(&[directory.0.join("missing.json")], vec![]).is_err());
}

#[test]
fn task_order_unicode_status_and_invalid_snapshots() {
    let directory = TestDirectory::new();
    let paths = [directory.0.join("a.json"), directory.0.join("b.json")];
    let a = Task {
        id: "A".into(),
        name: "中文任务甲".into(),
        status: RunStatus::Running,
        modules: vec![Module {
            id: "ma".into(),
            name: "构建模块".into(),
            status: ModuleStatus::Running,
        }],
    };
    let b = Task {
        id: "B".into(),
        name: "中文任务乙".into(),
        status: RunStatus::Failed,
        modules: vec![Module {
            id: "mb".into(),
            name: "审核模块".into(),
            status: ModuleStatus::Failed,
        }],
    };
    save_task(&paths[0], &a).unwrap();
    save_task(&paths[1], &b).unwrap();
    let session = Session::load(&paths, vec![]).unwrap();
    assert_eq!(session.tasks(), &[a, b]);
    let listed = session.list_tasks();
    assert_eq!(
        listed
            .iter()
            .map(|task| task["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
    assert_eq!(listed[0]["name"], "中文任务甲");
    assert!(Session::load(&[paths[0].clone(), paths[0].clone()], vec![])
        .err()
        .unwrap()
        .contains("duplicate task"));
    fs::write(&paths[1], b"{broken").unwrap();
    assert!(Session::load(&[paths[1].clone()], vec![]).is_err());
}
