use super::*;
use crate::agent_workflow::project_pipeline::edge_tests::Project;
use base64::Engine;

#[test]
fn integration_refuses_a_missing_source_ref_before_running_checks_or_saving_a_pass() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    let directory = project.0.join(".git/run");
    fs::create_dir(&directory).unwrap();
    state.checkpoint_directory = directory.clone();
    let tree = project.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();
    let commit = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"review","tasks":[{"id":"BUILD","depends_on":[]}],"accepted":[],
        "budget":{"authorized":{"calls":10},"used":{"calls":0}},
        "receipts":{ "/contract/verification":{"passed":true,"task_id":"BUILD","binding":state.binding,
            "spec_version":null,"tree":tree,"repository":"main"}}
    })).unwrap();
    let staged: delivery::Integration = serde_json::from_value(json!({
        "binding":state.binding,"repository":"main","task_id":"BUILD","spec_version":null,
        "source":"missing-source-ref","commit":commit,"tree":tree,"review":{},"result":null
    }))
    .unwrap();
    let error =
        integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap_err();
    assert!(error.contains("missing-source-ref"), "{error}");
    assert_eq!(project.git(&["rev-parse", "HEAD"]).trim(), commit);
    assert!(state.deliveries.is_empty());
    let attempts = fs::read_dir(directory.join("integration/000000")).unwrap();
    for attempt in attempts {
        assert!(!attempt.unwrap().path().join("result.json").exists());
    }
}

#[test]
fn powershell_materialization_preserves_unicode_and_encodes_the_script_path_as_data() {
    let root = std::env::temp_dir().join(format!(
        "am-script-中文 '$literal-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let test: workflow_contract::AcceptanceTest = serde_json::from_value(json!({
        "id":"unicode","shell":"powershell","source":"\u{feff}Write-Output '实际验收'"
    }))
    .unwrap();
    let (run, syntax) = materialize_test(&root, &test).unwrap();
    assert_eq!(
        fs::read(root.join("unicode.ps1")).unwrap(),
        "\u{feff}Write-Output '实际验收'".as_bytes()
    );
    let encoded = run
        .split("-EncodedCommand '")
        .nth(1)
        .unwrap()
        .split('\'')
        .next()
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let utf16: Vec<_> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let command = String::from_utf16(&utf16).unwrap();
    let path = base64::engine::general_purpose::STANDARD
        .encode(root.join("unicode.ps1").to_str().unwrap());
    assert!(command.contains(&format!("FromBase64String('{path}')")));
    assert!(!command.contains("$literal"));
    assert!(command.contains("exit $LASTEXITCODE"));
    assert!(syntax.contains(&format!("FromBase64String('{path}')")));
    assert!(syntax.contains("Parser]::ParseFile"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[cfg(unix)]
fn preparation_milestone_skips_future_app_gates_but_final_delivery_runs_them() {
    let project = Project::new();let mut state = project.state();state.project_policies.clear();
    state.config.task_type = "code".into();state.task_branch="main".into();
    state.config.checks.clear();
    let directory = project.0.join(".git/run");fs::create_dir(&directory).unwrap();
    state.checkpoint_directory = directory.clone();
    fs::write(project.0.join("docs.md"), "真实准备文档").unwrap();
    project.git(&["add", "docs.md"]);project.git(&["commit", "-m", "保存准备文档测试数据"]);
    let tree = project.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();
    state.binding.candidate_id=tree.clone();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"execute","tasks":[
            {"id":"PREP","depends_on":[],"delivery_scope":"module","criterion_ids":["main:1"],"check_ids":["A-1"]},
            {"id":"FINAL","depends_on":["PREP"],"delivery_scope":"requirement","criterion_ids":["main:1"],"check_ids":["A-2"]}],
        "accepted":[],"budget":{"authorized":{"calls":10},"used":{"calls":0}},"receipts":{}
    })).unwrap();
    let requirements = workflow_contract::draft(&json!({"spec":[
        {"id":"R1","criterion_id":"main:1","requirement":"准备文档","acceptance":"文档存在","check_ids":["A-1"]},
        {"id":"R2","criterion_id":"main:1","requirement":"实施 App","acceptance":"源码存在","check_ids":["A-2"]}]})).unwrap().unwrap();
    let tests = workflow_contract::acceptance_tests(&json!({"acceptance_tests":[
        {"id":"A-1","shell":"posix","source":"test -s docs.md\n"},
        {"id":"A-2","shell":"posix","source":"test -s app.swift\n"}]})).unwrap();
    workflow_contract::freeze_requirements(&mut checkpoint, requirements, tests).unwrap();
    state.deliveries.push(json!({"kind":"candidate","task_id":"PREP","repository":"main","tree":tree}));
    let result = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(result["passed"], true, "{result}");
    assert!(!result["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "A-2"));
    // Restore an old saved failure through the real coordinator, with no role call.
    let mut previous_binding=state.binding.clone();previous_binding.candidate_id="older-input-tree".into();
    let obsolete=json!({"binding":previous_binding,"task_id":"PREP","spec_version":workflow_contract::version(&checkpoint),
        "tree":tree,"passed":false,"checks":[{"check_id":"A-2","passed":false,"detail":"尚未进入 App 实施阶段"}]});
    workflow_contract::finish_verification(&mut checkpoint, obsolete).unwrap();
    let issue_key=format!("/contract/issues/{}/PREP",state.binding.input_revision);
    let issues=checkpoint.receipts.get_mut(&issue_key).unwrap()["issues"].as_object_mut().unwrap();
    let mut repeated=issues["gate:A-2"].clone();repeated["id"]=json!("gate:A-2:3");issues.insert("gate:A-2:3".into(),repeated);
    checkpoint.receipts.insert("PREP".into(),json!({"summary":"已保存的准备文档提交","execution_results":[]}));
    crate::run_checkpoint::create_run(&directory,&checkpoint).unwrap();
    persist(&directory,&mut state).unwrap();
    let control=AtomicU8::new(0);let mut migrated=false;
    let outcome=super::super::run(&directory,&control,|_,bytes|{
        let text=String::from_utf8_lossy(bytes);if text.contains("按当前里程碑范围复验") {migrated=true;}
        if text.contains("客观检查通过，候选交给 Reviewer") {control.store(1,std::sync::atomic::Ordering::Release);}
    }).unwrap();
    let reason=match &outcome {super::super::WorkflowOutcome::Waiting(reason)=>reason.as_str(),_=>"非等待状态"};
    assert!(matches!(outcome,super::super::WorkflowOutcome::Paused),"{reason}; {}",read(&directory).unwrap().last_error);assert!(migrated);
    checkpoint=crate::run_checkpoint::open_run(&directory,&state.binding).unwrap();
    assert_eq!(checkpoint.phase,RunPhase::Review);assert_eq!(read(&directory).unwrap().calls,0);
    assert_eq!(checkpoint.receipts[workflow_contract::GATE]["passed"],true);
    assert_eq!(checkpoint.receipts[&issue_key]["issues"]["gate:A-2:3"]["status"],"superseded");
    let staged: delivery::Integration = serde_json::from_value(json!({
        "binding":state.binding,"repository":"main","task_id":"PREP","spec_version":workflow_contract::version(&checkpoint),
        "source":"main","commit":project.git(&["rev-parse","HEAD"]).trim(),"tree":tree,"review":{},"result":null
    })).unwrap();
    let integrated = integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(integrated["passed"], true, "{integrated}");
    assert!(!integrated["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "A-2"));
    checkpoint.accepted.push("PREP".into());checkpoint.phase=RunPhase::Verify;
    state.deliveries.push(json!({"kind":"candidate","task_id":"FINAL","repository":"main","tree":tree}));
    let failed = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(failed["passed"], false);assert!(failed["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "A-2" && row["passed"] == false));
    fs::write(project.0.join("app.swift"), "struct App {}\n").unwrap();
    let final_tree = candidate_tree(&project.0, &directory.join("final-index")).unwrap();
    state.deliveries.push(json!({"kind":"candidate","task_id":"FINAL","repository":"main","tree":final_tree}));
    let passed = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(passed["passed"], true, "{passed}");
    assert!(passed["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "A-2" && row["passed"] == true));
    // A module may defer a future business gate, but cannot hide coverage for source it changes.
    let mut frozen = workflow_contract::frozen_requirements(&checkpoint).unwrap();
    frozen[1].check_ids.push("coverage".into());
    frozen[1].diff_coverage = Some(workflow_contract::DiffCoverage { check_id:"coverage".into(),paths:vec!["app.swift".into()],minimum_percent:100 });
    checkpoint.receipts.remove("/contract/spec"); // Independent coverage-policy scenario.
    workflow_contract::freeze_requirements(&mut checkpoint, frozen, vec![]).unwrap();
    checkpoint.accepted.clear();checkpoint.phase=RunPhase::Verify;
    state.config.checks.insert("coverage".into(), "/bin/sh -c true".into());
    state.config.checks.insert("A-1".into(), "/bin/sh -c 'test -s docs.md'".into());
    state.deliveries.push(json!({"kind":"candidate","task_id":"PREP","repository":"main","tree":final_tree}));
    let uncovered = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(uncovered["passed"],false);
    assert!(uncovered["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "coverage" && row["coverage_error"].as_str().is_some_and(|error|error.contains("缺少受控覆盖率"))));
}
