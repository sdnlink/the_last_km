use auto_monitor_core::console_session::Session;
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn importing_old_checkpoints_preserves_history_without_native_acceptance() {
    let root = std::env::temp_dir().join(format!(
        "native-legacy-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    let fixture = Fixture(root.clone());
    let old = root.join("old");
    fs::create_dir(&old).unwrap();
    let original = json!({"status":"stopped","usage":{"agent_calls":41,"elapsed_s":300.5},"function_tasks":{"accepted":[{"task":{"id":"OLD"},"accepted_at":"2026-12-05T00:00:00Z"}]}});
    fs::write(old.join("state.json"), original.to_string()).unwrap();
    fs::write(old.join("requirement.md"), "原始需求正文").unwrap();
    fs::write(old.join("001-reviewer.log"), "original acceptance log").unwrap();
    fs::create_dir(old.join("turns")).unwrap();
    fs::write(
        old.join("turns/observed.log"),
        "original execution evidence",
    )
    .unwrap();
    let mut original = original;
    original["execution_results"] =
        json!([{"stdout":"turns/observed.log","artifacts":["missing-output.png"]}]);
    fs::write(old.join("state.json"), original.to_string()).unwrap();
    let data = root.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let receipt = session
        .service_operation("legacy-import", json!({"path":old}))
        .unwrap();
    let id = receipt["id"].as_str().unwrap();
    let detail = session.task_operation(id, "detail", json!({})).unwrap();
    assert_eq!(detail["state"], original);
    assert_eq!(detail["native_acceptance"], false);
    assert!(session
        .task_operation(id, "delivery-manifest", json!({}))
        .is_err());
    let copied = detail["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["origin"] == "turns/observed.log")
        .unwrap();
    assert_eq!(
        fs::read_to_string(copied["file"].as_str().unwrap()).unwrap(),
        "original execution evidence"
    );
    assert_eq!(copied["native_acceptance"], false);
    assert!(detail["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["origin"] == "missing-output.png" && row["missing"] == true));
    assert_eq!(session.list_tasks()[0]["kind"], "legacy");
    assert_eq!(session.list_tasks()[0]["status"], "Stopped");
    assert!(session.start_task(id, |_| {}).is_err());
    assert_eq!(
        fs::read_to_string(
            data.join("native-legacy")
                .join(id)
                .join("original/001-reviewer.log")
        )
        .unwrap(),
        "original acceptance log"
    );
    assert_eq!(
        session
            .service_operation("legacy-import", json!({"path":old}))
            .unwrap()["id"],
        id
    );
    assert_eq!(session.list_tasks().len(), 1);
    drop(session);
    assert_eq!(
        Session::open(&data, &[], vec![]).unwrap().list_tasks()[0]["kind"],
        "legacy"
    );
    drop(fixture);
}
