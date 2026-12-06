use auto_monitor_core::console_session::Session;
use serde_json::{json, Value};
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
    let root = root.canonicalize().unwrap();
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

#[test]
fn linked_runs_preserve_repository_receipts_and_report_missing_links() {
    use auto_monitor_core::legacy_import;
    let root = std::env::temp_dir().join(format!(
        "native-linked-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let _fixture = Fixture(root.clone());
    let main = root.join("main");
    let api = root.join("api");
    let old = root.join("old");
    let linked = root.join("linked");
    let data = root.join("data");
    for path in [&main, &api, &old, &linked] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(linked.join("proof.log"), "actual API result").unwrap();
    let protocol = json!({"candidate_id":"old-api-candidate","execution_receipts":[{"check_id":"api","stdout":"proof.log","status":"passed"}]});
    fs::write(linked.join("protocol-pipeline.json"), protocol.to_string()).unwrap();
    fs::write(linked.join("state.json"), json!({"status":"done","function_tasks":{"accepted":[{"task":{"id":"API"},"tree":"old-api-candidate"}]},"assignment_deliveries":[format!("CYCLE={}",old.display())]}).to_string()).unwrap();
    fs::write(old.join("state.json"), json!({
        "status":"stopped",
        "assignment_workspaces":[format!("backend={}",api.display())],
        "assignment_deliveries":[format!("API={}",linked.display()),format!("MISSING={}",root.join("missing").display())],
        "function_plan":{"tasks":[{"id":"API","file":"backend/service.rs"}]}
    }).to_string()).unwrap();
    let (id, saved) = legacy_import::snapshot(&old, &data).unwrap();
    assert_eq!(saved["linked_deliveries"].as_array().unwrap().len(), 2);
    let child_id = saved["linked_deliveries"][0]["legacy_id"].as_str().unwrap();
    assert!(legacy_import::read(&data, child_id)
        .unwrap()
        .get("linked_deliveries")
        .is_none());
    fs::remove_dir_all(&linked).unwrap();
    let loaded = legacy_import::read(&data, &id).unwrap();
    let associated = legacy_import::continuation_receipts(
        &loaded,
        &data,
        &std::collections::BTreeMap::from([("api".to_owned(), api)]),
        &main,
    );
    let receipt = &associated["linked_deliveries"][0];
    assert_eq!(receipt["repository"], "api");
    assert_eq!(receipt["protocol"], protocol);
    assert_eq!(receipt["accepted"][0]["tree"], "old-api-candidate");
    assert_eq!(receipt["native_acceptance"], false);
    let evidence = receipt["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["origin"] == "proof.log")
        .unwrap();
    assert_eq!(
        fs::read_to_string(evidence["file"].as_str().unwrap()).unwrap(),
        "actual API result"
    );
    assert_eq!(associated["linked_deliveries"][1]["missing"], true);
    assert_eq!(legacy_import::snapshot(&old, &data).unwrap().1, saved);
    let mut integration = loaded.clone();
    integration["state"]["function_plan"]["tasks"][0] =
        json!({"id":"API","targets":[{"file":"backend/service.rs"},{"file":"backend/model.rs"}]});
    let repositories = std::collections::BTreeMap::from([("api".to_owned(), root.join("api"))]);
    let mapped = legacy_import::continuation_receipts(&integration, &data, &repositories, &main);
    assert_eq!(mapped["linked_deliveries"][0]["repository"], "api");
    integration["state"]["function_plan"]["tasks"][0]["targets"][1]["file"] = json!("client.rs");
    let ambiguous = legacy_import::continuation_receipts(&integration, &data, &repositories, &main);
    assert!(ambiguous["linked_deliveries"][0]["repository"].is_null());
    let mut old_schema = loaded.clone();
    old_schema
        .as_object_mut()
        .unwrap()
        .remove("linked_deliveries");
    old_schema.as_object_mut().unwrap().remove("protocol");
    fs::write(
        data.join("native-legacy").join(&id).join("snapshot.json"),
        old_schema.to_string(),
    )
    .unwrap();
    let upgraded = legacy_import::prepare_continuation(&data, &id).unwrap();
    assert_eq!(upgraded["linked_deliveries"][0]["legacy_id"], child_id);
    assert_eq!(upgraded["linked_deliveries"][0]["missing"], Value::Null);
    let unmatched = legacy_import::continuation_receipts(
        &loaded,
        &data,
        &std::collections::BTreeMap::new(),
        &main,
    );
    assert!(unmatched["linked_deliveries"][0]["repository"].is_null());
}

fn continuation_fixture() -> (
    Fixture,
    PathBuf,
    PathBuf,
    auto_monitor_core::agent_workflow::AgentTask,
) {
    let root = std::env::temp_dir().join(format!(
        "native-legacy-inputs-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let old = root.join("old");
    let project = root.join("project");
    fs::create_dir_all(&old).unwrap();
    fs::create_dir_all(project.join(".git")).unwrap();
    let role = json!({"provider":"codex","program":std::env::current_exe().unwrap()});
    let agent = serde_json::from_value(
        json!({"requirement":"本次需求","cwd":project,"worker":role,"reviewer":role}),
    )
    .unwrap();
    (Fixture(root), old, project, agent)
}

#[test]
fn continuation_uses_protocol_queue_state_and_skips_completed_active_inputs() {
    use auto_monitor_core::legacy_import;
    let (fixture, old, _project, mut agent) = continuation_fixture();
    let data = fixture.0.join("data");
    let done = json!({"id":"done","text":"已交付需求","at":"2026-12-01T00:00:00Z"});
    let active = json!({"id":"active","text":"最后已完成的需求","at":"2026-12-02T00:00:00Z"});
    let mut queue_active = active.clone();
    // A completed input may already have been removed by legacy retention.
    queue_active["attachments"] = json!([{"id":"missing","path":"removed.txt"}]);
    let pending = json!({"id":"next","text":"尚未开始的需求","at":"2026-12-03T00:00:00Z"});
    fs::write(old.join("state.json"), json!({"status":"done","requirement":"原始需求","active_queued_requirement":done,"requirement_cycles":[]}).to_string()).unwrap();
    fs::write(old.join("protocol-pipeline.json"), json!({"routing":{"active_queued_requirement":active,"requirement_cycles":[{"handoff":{"queued_requirement":done}}]}}).to_string()).unwrap();
    fs::write(
        old.join("requirement-queue.json"),
        json!({"items":[done,queue_active,pending]}).to_string(),
    )
    .unwrap();
    let (_, saved) = legacy_import::snapshot(&old, &data).unwrap();
    let history = legacy_import::prepare_task(&saved, &data, &mut agent).unwrap();
    assert_eq!(history["queue"].as_array().unwrap().len(), 1);
    assert_eq!(history["queue"][0]["legacy_id"], "next");
    assert_eq!(history["completed_queue_ids"], json!(["active", "done"]));
    assert!(!agent.requirement.contains("最后已完成的需求"));
    assert!(agent.attachments.is_empty());
    let mut conflict = saved;
    conflict["inputs"]["active"]["text"] = json!("与原队列不一致的内容");
    assert!(legacy_import::prepare_task(&conflict, &data, &mut agent)
        .unwrap_err()
        .contains("当前需求与队列记录不一致"));
}

#[test]
fn continuation_restores_scanned_document_text_and_page_images_from_retained_evidence() {
    use auto_monitor_core::legacy_import;
    let (fixture, old, _project, mut agent) = continuation_fixture();
    let data = fixture.0.join("data");
    let original = old.join("scan.pdf");
    let extracted = old.join("extracted.txt");
    let page = old.join("page.png");
    fs::write(&original, b"%PDF-1.4 retained scan").unwrap();
    fs::write(&extracted, "旧版已提取的需求").unwrap();
    fs::write(&page, b"\x89PNG\r\n\x1a\npage").unwrap();
    fs::write(
        old.join("state.json"),
        json!({"status":"stopped","requirement":"原始需求"}).to_string(),
    )
    .unwrap();
    fs::write(old.join("requirement-attachments.json"), json!({"attachments":[{"id":"scan","path":original,"text_path":extracted,"image_paths":[page],"sha256":auto_monitor_core::execution_evidence::digest(b"%PDF-1.4 retained scan")}]}).to_string()).unwrap();
    let (id, saved) = legacy_import::snapshot(&old, &data).unwrap();
    // Exercise an import produced before input translation was introduced.
    let mut previous = saved;
    previous.as_object_mut().unwrap().remove("inputs");
    let snapshot = data.join("native-legacy").join(&id).join("snapshot.json");
    fs::write(&snapshot, previous.to_string()).unwrap();
    fs::remove_dir_all(&old).unwrap();
    let restored = legacy_import::prepare_continuation(&data, &id).unwrap();
    legacy_import::prepare_task(&restored, &data, &mut agent).unwrap();
    assert_eq!(agent.attachments.len(), 3);
    assert!(agent
        .attachments
        .iter()
        .any(|path| path.extension().unwrap() == "pdf"));
    assert!(agent
        .attachments
        .iter()
        .any(|path| path.extension().unwrap() == "png"));
    assert!(agent
        .attachments
        .iter()
        .any(|path| fs::read_to_string(path).ok().as_deref() == Some("旧版已提取的需求")));
    // Older snapshots must not trust a modified retained user-input manifest.
    fs::write(&snapshot, previous.to_string()).unwrap();
    fs::write(
        data.join("native-legacy")
            .join(&id)
            .join("original/requirement-attachments.json"),
        "{\"attachments\":[]}",
    )
    .unwrap();
    assert!(legacy_import::prepare_continuation(&data, &id)
        .unwrap_err()
        .contains("输入摘要不匹配"));
}
