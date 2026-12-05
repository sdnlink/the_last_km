use std::fs;

use auto_monitor_core::storage::{load_task, save_task};
use auto_monitor_core::{Module, ModuleStatus, RunStatus, Task};

fn task_one() -> Task {
    Task {
        id: "任务-一".into(),
        name: "巡检项目甲".into(),
        status: RunStatus::Running,
        modules: vec![
            Module {
                id: "模块-等待".into(),
                name: "等待中的步骤".into(),
                status: ModuleStatus::Pending,
            },
            Module {
                id: "模块-运行".into(),
                name: "正在执行的步骤".into(),
                status: ModuleStatus::Running,
            },
        ],
    }
}

fn task_two() -> Task {
    Task {
        id: "任务-二".into(),
        name: "巡检项目乙".into(),
        status: RunStatus::Failed,
        modules: vec![
            Module {
                id: "模块-成功".into(),
                name: "已完成的步骤".into(),
                status: ModuleStatus::Succeeded,
            },
            Module {
                id: "模块-失败".into(),
                name: "失败的步骤".into(),
                status: ModuleStatus::Failed,
            },
        ],
    }
}

#[test]
fn saves_independent_task_snapshots_and_reloads_exact_values() {
    let directory = std::env::temp_dir().join(format!(
        "auto-monitor-task-state-roundtrip-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let first_path = directory.join("first.json");
    let second_path = directory.join("second.json");
    let expected_first = task_one();
    let expected_second = task_two();

    for status in [
        RunStatus::Pending,
        RunStatus::Running,
        RunStatus::Succeeded,
        RunStatus::Failed,
    ] {
        let mut status_probe = task_one();
        status_probe.status = status;
        save_task(&first_path, &status_probe).unwrap();
        assert_eq!(load_task(&first_path).unwrap(), status_probe);
    }

    save_task(&first_path, &expected_first).unwrap();
    save_task(&second_path, &expected_second).unwrap();

    let first_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&first_path).unwrap()).unwrap();
    let second_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&second_path).unwrap()).unwrap();
    assert_eq!(first_json["id"], "任务-一");
    assert_eq!(first_json["name"], "巡检项目甲");
    assert_eq!(first_json["status"], "Running");
    assert_eq!(
        first_json["modules"],
        serde_json::json!([
            {"id": "模块-等待", "name": "等待中的步骤", "status": "Pending"},
            {"id": "模块-运行", "name": "正在执行的步骤", "status": "Running"}
        ])
    );
    assert_eq!(second_json["id"], "任务-二");
    assert_eq!(second_json["name"], "巡检项目乙");
    assert_eq!(second_json["status"], "Failed");
    assert_eq!(
        second_json["modules"],
        serde_json::json!([
            {"id": "模块-成功", "name": "已完成的步骤", "status": "Succeeded"},
            {"id": "模块-失败", "name": "失败的步骤", "status": "Failed"}
        ])
    );

    drop(expected_first);
    drop(expected_second);
    let restored_first = load_task(&first_path).unwrap();
    let restored_second = load_task(&second_path).unwrap();

    assert_eq!(restored_first, task_one());
    assert_eq!(restored_second, task_two());
    assert_eq!(restored_first.modules[0].id, "模块-等待");
    assert_eq!(restored_first.modules[1].id, "模块-运行");
    assert_ne!(restored_first.id, restored_second.id);

    fs::remove_dir_all(directory).unwrap();
}
