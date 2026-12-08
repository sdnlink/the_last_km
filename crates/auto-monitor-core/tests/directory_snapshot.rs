use auto_monitor_core::console_session::{CreateTask, Session};
use serde_json::json;
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn ordinary_directory_skips_codebuddy_data_and_keeps_long_project_paths() {
    let fixture = Fixture(std::env::temp_dir().join(format!(
        "auto-monitor-directory-snapshot-{}",
        std::process::id()
    )));
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let codebuddy = fixture.0.join("codebuddy-data");
    fs::create_dir_all(codebuddy.join("file-history")).unwrap();
    fs::write(codebuddy.join(".skills-marketplace-update-state"), "{}").unwrap();

    let make_task = |cwd| -> CreateTask {
        let role = json!({"program": std::env::current_exe().unwrap()});
        serde_json::from_value(json!({
            "name": "普通目录快照测试",
            "agent": {"cwd": cwd, "requirement": "核对项目快照", "worker": role, "reviewer": role}
        }))
        .unwrap()
    };
    let error = session.create_task(make_task(&codebuddy)).unwrap_err();
    assert!(error.contains("请重新选择要开发的项目目录"), "{error}");
    assert!(session.list_tasks().is_empty());
    assert!(!data.join("native-runs/task-1").exists());

    let project = fixture.0.join("project");
    fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let long_path = PathBuf::from("a".repeat(100))
        .join("b".repeat(100))
        .join("c".repeat(100))
        .join("notes.txt");
    let file = project.join(&long_path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let contents = b"LF\nCRLF\r\n";
    fs::write(&file, contents).unwrap();
    let task = session.create_task(make_task(&project)).unwrap();
    let run = data.join("native-runs").join(task["id"].as_str().unwrap());
    let checkout = run.join("checkout").canonicalize().unwrap();
    assert_eq!(fs::read(checkout.join(long_path)).unwrap(), contents);
    assert!(!project.join(".git").exists());
}
