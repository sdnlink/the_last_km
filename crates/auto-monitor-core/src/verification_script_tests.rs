use super::*;
use crate::agent_workflow::project_pipeline::edge_tests::Project;
use base64::Engine;

#[test]
fn same_frozen_version_preserves_design_scope_and_prior_worker_detail() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    state.config.checks.insert("source".into(), "test -f app.rs".into());
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"plan","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":20},"used":{"calls":5}},"receipts":{}
    })).unwrap();
    let mut draft = json!({"action":"dispatch","spec":[
        {"id":"R1","criterion_id":"main:1","requirement":"交付源码",
         "acceptance":"核对源码","check_ids":["source"]},
        {"id":"R2","criterion_id":"req:1:1","requirement":"验收源码",
         "acceptance":"独立核对源码","check_ids":["source"]}
    ]});
    freeze_draft(&state, &mut checkpoint, &draft).unwrap();
    let old_version = workflow_contract::version(&checkpoint).clone();
    let detail = json!({"solution":"采用现有入口","verification":"核对源码",
        "files_touched":{"main":["app.rs"]}});
    checkpoint.receipts.get_mut(workflow_contract::WORK_PLAN).unwrap()["worker_details"]["T-1"] = detail.clone();
    checkpoint.receipts.get_mut(workflow_contract::WORK_PLAN).unwrap()["require_file_scope"] = json!(true);
    let budget = checkpoint.budget.clone();
    freeze_draft(&state, &mut checkpoint, &draft).unwrap();
    assert_eq!(*workflow_contract::version(&checkpoint), old_version);
    let plan = workflow_contract::planning_spec(&checkpoint).unwrap();
    assert_eq!(plan["worker_details"]["T-1"], detail);
    assert_eq!(plan["require_file_scope"], true);
    assert_eq!(checkpoint.budget, budget);
    draft["spec"][0]["requirement"] = json!("交付新版源码");
    let before = checkpoint.clone();
    assert!(freeze_draft(&state, &mut checkpoint, &draft)
        .unwrap_err().contains("须经 Referee 批准"));
    assert_eq!(checkpoint, before);
}

#[test]
#[cfg(unix)]
fn existing_feature_baseline_is_green_but_new_behavior_and_bugfix_still_require_red() {
    let project = Project::new();
    fs::write(project.0.join("docs.md"), "已完成的准备文档").unwrap();
    project.git(&["add","docs.md"]);project.git(&["commit","-m","保存已有文档测试数据"]);
    let mut state = project.state();state.config.task_type="code".into();state.config.development_kind=Some(DevelopmentKind::Feature);state.project_policies.clear();
    let directory=project.0.join(".git/run");fs::create_dir(&directory).unwrap();
    let mut checkpoint: RunCheckpoint=serde_json::from_value(json!({"binding":state.binding,"phase":"plan","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}})).unwrap();
    let mut proposal=json!({"action":"dispatch","spec":[
        {"id":"R10","criterion_id":"main:1","requirement":"交付准备文档","acceptance":"文档存在且可读","check_ids":["A-10"],"precheck_ids":["A-10:syntax"],"red_checks":[{"check_id":"A-10","failure_marker":"DOCUMENT_MISSING"}]}],
        "acceptance_tests":[{"id":"A-10","source":"test -s docs.md || { echo DOCUMENT_MISSING; exit 1; }\n"}]});
    workflow_contract::freeze_requirements(&mut checkpoint, workflow_contract::draft(&proposal).unwrap().unwrap(), workflow_contract::acceptance_tests(&proposal).unwrap()).unwrap();
    proposal["spec"][0]["red_checks"]=json!([]);proposal["spec"][0]["green_checks"]=json!(["A-10"]);
    validate_draft(&state,&checkpoint,&proposal).unwrap();
    for field in ["requirement","acceptance","id"] {
        let mut changed=proposal.clone();changed["spec"][0][field]=json!(if field=="id" {"R12"} else {"尚未实施的新业务"});
        assert!(validate_draft(&state,&checkpoint,&changed).is_err(),"{field}");
    }
    let mut changed=proposal.clone();changed["acceptance_tests"][0]["source"]=json!("true\n");
    assert!(validate_draft(&state,&checkpoint,&changed).is_err());
    state.config.development_kind=Some(DevelopmentKind::Bugfix);
    proposal["bug"]=json!({"observed":"实际失败","expected":"应通过","reproduction":"已有步骤","environment":"本机","evidence":"真实日志"});
    assert!(validate_draft(&state,&checkpoint,&proposal).is_err());
    state.config.development_kind=Some(DevelopmentKind::Feature);
    proposal["spec"].as_array_mut().unwrap().push(json!({"id":"R11","criterion_id":"main:1","requirement":"实现App","acceptance":"App入口存在", "check_ids":["A-11"],"precheck_ids":["A-11:syntax"],"red_checks":[{"check_id":"A-11","failure_marker":"APP_MISSING"}]}));
    proposal["acceptance_tests"].as_array_mut().unwrap().push(json!({"id":"A-11","source":"test -s app.swift || { echo APP_MISSING; exit 1; }\n"}));
    validate_draft(&state,&checkpoint,&proposal).unwrap();
    checkpoint.phase=RunPhase::SpecCheck;checkpoint.receipts.insert(workflow_contract::PROPOSAL.into(),proposal);
    let before=checkpoint.clone();
    let result=spec_check(&directory,&state,&checkpoint,&AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(result["passed"],true,"{result}");
    assert_eq!(result["checks"]["A-10"]["exit_code"],0);
    assert_eq!(result["checks"]["A-11"]["exit_code"],1);
    assert_eq!(checkpoint,before);
}

#[test]
#[cfg(unix)]
fn approved_collectors_enable_profiles_even_when_not_in_original_task_configuration() {
    let project=Project::new();let mut state=project.state();
    state.config.build_environment.insert("LLVM_PROFILE_FILE".into(),String::new());
    state.config.coverage_collectors.insert("legacy".into(),crate::coverage_collection::LlvmCollector{
        profdata:std::env::current_exe().unwrap(),cov:std::env::current_exe().unwrap(),binaries:vec!["test-binary".into()]});
    let root=project.0.join(".git/check");fs::create_dir_all(root.join("scratch")).unwrap();
    let checkpoint:RunCheckpoint=serde_json::from_value(json!({"binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{"/contract/coverage-collectors":{"coverage":{}}}})).unwrap();
    let control=AtomicU8::new(0);
    let mut runner=CheckRunner::new(&root,&state,&checkpoint,&control,&project.0,&root,None);
    let result=runner.run("coverage","test -n \"$LLVM_PROFILE_FILE\"",1).unwrap().unwrap();
    assert_eq!(result["passed"],true,"{result}");assert!(result["coverage_profiles"].is_string());
    let result=runner.run("ordinary","test -z \"${LLVM_PROFILE_FILE:-}\"",1).unwrap().unwrap();
    assert_eq!(result["passed"],true,"{result}");assert!(result["coverage_profiles"].is_null());
    let result=runner.run("legacy","test -n \"$LLVM_PROFILE_FILE\"",1).unwrap().unwrap();
    assert_eq!(result["passed"],true,"{result}");assert!(result["coverage_profiles"].is_string());
}

#[test]
#[cfg(unix)]
fn controller_supplies_the_exact_publication_base_to_isolated_checks() {
    let project = Project::new();
    let mut state = project.state();
    state.config.build_environment.insert(
        "AUTO_MONITOR_PUBLICATION_BASE".into(),
        "unused-configured-base".into(),
    );
    let root = project.0.join(".git/check-base");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let checkpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    let control = AtomicU8::new(0);
    let head = project.git(&["rev-parse", "HEAD"]);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &project.0, &root, None);
    runner.candidate_base = Some(head.trim());
    let result = runner
        .run("scan-secrets", "test \"$AUTO_MONITOR_PUBLICATION_BASE\" = \"$(git rev-parse HEAD)\"", 1)
        .unwrap()
        .unwrap();
    assert_eq!(result["passed"], true, "{result}");
}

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
