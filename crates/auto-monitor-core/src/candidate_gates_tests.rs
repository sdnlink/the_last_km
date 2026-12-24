use super::*;
use crate::agent_workflow::project_pipeline::edge_tests::Project;

#[test]
fn legacy_preparation_recovers_first_controller_input_and_refuses_missing_or_stale_history() {
    let (project, state, mut checkpoint, _, candidate) = scenario();
    let root = project.0.join(".git/history");
    fs::create_dir_all(root.join("turns/000001")).unwrap();
    fs::create_dir_all(root.join("turns/000002")).unwrap();
    fs::create_dir_all(root.join("turns/000003")).unwrap();
    let input = checkpoint.receipts["/development/baseline"]["input_tree"].clone();
    checkpoint.receipts.get_mut("/development/baseline").unwrap().as_object_mut().unwrap().remove("input_tree");
    let legacy = checkpoint.clone();
    assert!(restore_baseline(&project.0.join("missing"), &state, &mut checkpoint).is_err());
    assert!(restore_baseline(&root, &state, &mut checkpoint).unwrap_err().contains("缺少首次"));
    let file = root.join("turns/000002/context.json");
    fs::create_dir(&file).unwrap();
    assert!(restore_baseline(&root, &state, &mut checkpoint).unwrap_err().contains("普通文件"));
    fs::remove_dir(&file).unwrap();
    save_json(&root.join("turns/000001/context.json"), &json!({"stage":"review"})).unwrap();
    let valid = json!({"stage":"execute","task":{"id":"DESIGN"},"repository_id":"main",
        "binding":state.binding,"input_tree":input,"report_template":{"spec_version":null}});
    for (pointer, value, message) in [("/report_template/spec_version",json!("stale"),"冻结版本"),
        ("/input_tree",json!("invalid"),"输入树"),
        ("/input_tree",json!("0".repeat(40)),"git")] {
        let mut invalid = valid.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        save_json(&file, &invalid).unwrap();
        assert!(restore_baseline(&root, &state, &mut checkpoint).is_err(), "{message}");
        assert_eq!(checkpoint, legacy);
    }
    let mut invalid = valid.clone();
    invalid["input_tree"] = json!(project.git(&["rev-parse", "HEAD"]).trim());
    save_json(&file, &invalid).unwrap();
    assert!(restore_baseline(&root, &state, &mut checkpoint).unwrap_err().contains("源码树"));
    save_json(&file, &valid).unwrap();
    let mut later = valid.clone();
    later["input_tree"] = json!(candidate);
    save_json(&root.join("turns/000003/context.json"), &later).unwrap();
    restore_baseline(&root, &state, &mut checkpoint).unwrap();
    assert_eq!(checkpoint.receipts["/development/baseline"]["input_tree"], input);
    assert!(checkpoint.receipts["/development/baseline"]["recovered_from"]["sha256"].is_string());
    let saved = checkpoint.clone();
    restore_baseline(&root, &state, &mut checkpoint).unwrap();
    assert_eq!(checkpoint, saved);
    checkpoint = legacy.clone();
    checkpoint.receipts.get_mut("/development/baseline").unwrap()["input_revision"] = json!("old");
    assert!(restore_baseline(&root, &state, &mut checkpoint).unwrap_err().contains("版本不一致"));
    checkpoint = legacy_preparation_without_baseline(&legacy);
    restore_baseline(&root, &state, &mut checkpoint).unwrap();
    checkpoint.tasks[0].contract.insert("development_stage".into(), json!("implementation"));
    restore_baseline(&root, &state, &mut checkpoint).unwrap();
}

fn legacy_preparation_without_baseline(checkpoint: &RunCheckpoint) -> RunCheckpoint {
    let mut state = checkpoint.clone();
    state.receipts.remove("/development/baseline");
    state
}

fn scenario() -> (Project, WorkflowState, RunCheckpoint, String, String) {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    state.config.development_kind = Some(DevelopmentKind::Refactor);
    state.project_policies.clear();
    let base = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    for index in 0..30 {
        fs::write(project.0.join(format!("module-{index}.rs")), "pub fn stub() {}\n\n").unwrap();
    }
    project.git(&["add", "."]);
    let input = project.git(&["write-tree"]).trim().to_owned();
    fs::write(project.0.join("design.json"), "{}\n").unwrap();
    project.git(&["add", "."]);
    let candidate = project.git(&["write-tree"]).trim().to_owned();
    let checkpoint = serde_json::from_value(json!({"binding":state.binding,"phase":"verify",
        "tasks":[{"id":"DESIGN","depends_on":[],"development_stage":"design_document",
            "file":"design.json","edit_files":["design.json"]}],"accepted":[],
        "budget":{"authorized":{"calls":1000},"used":{"calls":30}},
        "receipts":{"/worker/input-tree":input,"/development/baseline":{
            "task_id":"DESIGN","input_revision":state.binding.input_revision,"repository":"main","spec_version":null,"input_tree":input}}})).unwrap();
    (project, state, checkpoint, base, candidate)
}

#[test]
fn preparation_checks_own_delta_and_retains_cumulative_failures_until_implementation() {
    let (_project, state, checkpoint, base, candidate) = scenario();
    let before = checkpoint.clone();
    let task = checkpoint.next_pending().unwrap();
    let (checks_now, cumulative) = checks(&state, &checkpoint, task, &base, &candidate).unwrap();
    assert!(checks_now.iter().all(|row| row["passed"] == true));
    assert_eq!(checks_now[1]["files"], 1);
    assert_eq!(checks_now[0]["base"], checkpoint.receipts["/worker/input-tree"]);
    assert_eq!(checks_now[0]["scope"], "assignment");
    assert!(cumulative.iter().all(|row| row["passed"] == false));
    assert_eq!(cumulative[1]["files"], 31);
    assert_eq!(cumulative[0]["base"], base);
    assert!(cumulative[0]["detail"].as_str().unwrap().contains("new blank line at EOF"));
    assert_eq!(checkpoint, before, "检查不能消费次数或修改批准");
    for stage in ["implementation", "verification"] {
        let mut task = task.clone();
        task.contract.insert("development_stage".into(), json!(stage));
        let (active, deferred) = checks(&state, &checkpoint, &task, &base, &candidate).unwrap();
        assert!(deferred.is_empty());
        assert!(active.iter().all(|row| row["passed"] == false));
    }
}

#[test]
fn preparation_refuses_missing_stale_or_unauthorized_baselines_without_resampling() {
    let (project, state, checkpoint, base, candidate) = scenario();
    let task = checkpoint.next_pending().unwrap();
    for (field, value) in [("task_id", json!("OLD")), ("input_revision", json!("old")),
        ("spec_version", json!("old")), ("repository", json!("other"))] {
        let mut invalid = checkpoint.clone();
        invalid.receipts.get_mut("/development/baseline").unwrap()[field] = value;
        assert!(checks(&state, &invalid, task, &base, &candidate).unwrap_err().contains("原始基线"));
    }
    let mut invalid = checkpoint.clone();
    invalid.receipts.remove("/development/baseline");
    assert!(checks(&state, &invalid, task, &base, &candidate).is_err());
    invalid = checkpoint.clone();
    invalid.receipts.get_mut("/development/baseline").unwrap().as_object_mut().unwrap().remove("input_tree");
    assert!(checks(&state, &invalid, task, &base, &candidate).unwrap_err().contains("首次 Worker"));
    invalid.receipts.get_mut("/development/baseline").unwrap()["input_tree"] = json!("missing-tree");
    assert!(checks(&state, &invalid, task, &base, &candidate).is_err());
    fs::write(project.0.join("module-0.rs"), "pub fn changed() {}\n").unwrap();
    project.git(&["add", "."]);
    let changed = project.git(&["write-tree"]);
    assert!(checks(&state, &checkpoint, task, &base, changed.trim()).is_err());
    let mut retry = checkpoint.clone();
    retry.receipts.insert("/worker/input-tree".into(), json!(changed.trim()));
    assert!(checks(&state, &retry, task, &base, changed.trim()).is_err(), "返工不能把越权源码变成新基线");
    assert!(evaluate(&state, &checkpoint, "missing-tree", &candidate, "assignment").is_err());
}

#[test]
fn frozen_limits_apply_to_cumulative_delivery_and_binary_changes_cannot_evade_them() {
    let (project, mut state, mut checkpoint, base, candidate) = scenario();
    let report = json!({"execution_configuration":{"version":1,"change_size":{
        "max_files":40,"max_lines":200,"reason":"批准完整框架规模；空白检查仍须通过"}}});
    workflow_contract::configuration::approve(&mut checkpoint, &report).unwrap();
    let evaluated = evaluate(&state, &checkpoint, &base, &candidate, "cumulative").unwrap();
    assert_eq!(evaluated[0]["passed"], false);
    assert_eq!(evaluated[1]["passed"], true);
    assert_eq!(evaluated[1]["max_files"], 40);
    checkpoint.binding.input_revision = "new-input".into();
    assert_eq!(evaluate(&state, &checkpoint, &base, &candidate, "cumulative").unwrap()[1]["max_files"], 24);
    state.config.development_kind = Some(DevelopmentKind::Bugfix);
    assert_eq!(evaluate(&state, &checkpoint, &base, &candidate, "cumulative").unwrap()[1]["max_files"], 12);
    state.config.development_kind = Some(DevelopmentKind::Feature);
    assert_eq!(evaluate(&state, &checkpoint, &base, &candidate, "cumulative").unwrap().len(), 1);
    state.config.development_kind = Some(DevelopmentKind::Refactor);
    fs::write(project.0.join("binary"), [0, 1, 2]).unwrap();
    project.git(&["add", "."]);
    let binary = project.git(&["write-tree"]);
    let result = evaluate(&state, &checkpoint, &base, binary.trim(), "cumulative").unwrap();
    assert_eq!(result[1]["lines"], u64::MAX);
    assert_eq!(result[1]["passed"], false);
}
