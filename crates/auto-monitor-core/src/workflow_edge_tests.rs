use super::*;
use project_pipeline::edge_tests::Project;

#[test]
fn exhausted_baseline_replan_preserves_failure_and_requires_current_stopped_binding() {
    let project = Project::new();
    let mut state = project.state();
    state.calls = 84;
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"spec_check","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":1000},"used":{"calls":84}},"receipts":{
            "/planning/proposal":{"spec":[],"acceptance_tests":[]},
            "/contract/spec-check":{"input_revision":state.binding.input_revision,"tree":state.binding.candidate_id,
                "passed":false,"attempts":3,"failures":["已完成文档被要求失败"]}}})).unwrap();
    let original = checkpoint.clone();
    let revision = report_correction::replan_revision(&state, &checkpoint).unwrap();
    state.active_since = Some(1);
    assert!(report_correction::replan_revision(&state, &checkpoint).is_none());
    state.active_since = None;
    for (field,value) in [("input_revision",json!("old")),("tree",json!("old-tree")),("attempts",json!(2)),("passed",json!(true))] {
        checkpoint = original.clone();
        checkpoint.receipts.get_mut(crate::workflow_contract::SPEC_CHECK).unwrap()[field] = value;
        assert!(report_correction::replan_revision(&state, &checkpoint).is_none(),"{field}");
    }
    checkpoint = original.clone();
    fs::create_dir_all(&state.checkpoint_directory).unwrap();
    crate::run_checkpoint::create_run(&state.checkpoint_directory, &checkpoint).unwrap();
    assert!(report_correction::replan(&project.0, &mut state, &json!({"revision":"stale","request":"仅修正基线归属"})).is_err());
    report_correction::replan(&project.0, &mut state, &json!({"revision":revision,"request":"保留已有文档绿灯，新增业务继续红灯"})).unwrap();
    let mut saved = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(saved.phase, RunPhase::Plan);
    assert_eq!(saved.budget, original.budget);
    assert_eq!(saved.receipts[crate::workflow_contract::SPEC_CHECK], original.receipts[crate::workflow_contract::SPEC_CHECK]);
    assert_eq!(saved.receipts[report_correction::SPEC_REPLAN]["original_baseline"], original.receipts[crate::workflow_contract::SPEC_CHECK]);
    saved.phase = RunPhase::SpecCheck;
    assert!(report_correction::replan_revision(&state, &saved).is_none(),"同绑定不能更换措辞再次重开");
    assert_eq!(state.calls, 84);
}

#[test]
fn spec_replan_retries_only_a_changed_contract_and_archives_the_failed_baseline() {
    for changed in [false,true] {
        let project=Project::new();
        fs::write(project.0.join("completed.md"),"已有文档").unwrap();
        project.git(&["add","completed.md"]);project.git(&["commit","-m","保存基线恢复测试数据"]);
        let directory=project.0.join("saved-run");
        let mut config=project.state().config;config.max_agent_calls=84;
        config.worker=serde_json::from_value(json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","args":["{context}","{report}"]})).unwrap();
        config.reviewer=config.worker.clone();config.checks.insert("baseline".into(),"test -s completed.md".into());
        initialize(&directory,"spec-recovery",config).unwrap();
        let mut state=read(&directory).unwrap();state.calls=84;
        let mut checkpoint=open_run(&state.checkpoint_directory,&state.binding).unwrap();
        checkpoint.phase=RunPhase::SpecCheck;
        let original_proposal=json!({"spec":[{"id":"R1","criterion_id":"main:1","requirement":"准备文档","acceptance":"文档可读", "check_ids":["baseline"],"red_checks":[{"check_id":"baseline","failure_marker":"DOCUMENT_MISSING"}]}],"acceptance_tests":[]});
        checkpoint.receipts.insert(crate::workflow_contract::PROPOSAL.into(),original_proposal.clone());
        let original_failure=json!({"input_revision":state.binding.input_revision,"tree":state.binding.candidate_id,"passed":false,"attempts":3,"failures":["已有文档不应重新要求失败"]});
        checkpoint.receipts.insert(crate::workflow_contract::SPEC_CHECK.into(),original_failure.clone());
        save_run(&state.checkpoint_directory,&checkpoint).unwrap();persist(&directory,&mut state).unwrap();
        let revision=report_correction::replan_revision(&state,&checkpoint).unwrap();
        report_correction::replan(&directory,&mut state,&json!({"revision":revision,"request":"修正已有成果的基线归属，新增检查保持红灯"})).unwrap();
        checkpoint=open_run(&state.checkpoint_directory,&state.binding).unwrap();checkpoint.phase=RunPhase::SpecCheck;
        let proposal=checkpoint.receipts.get_mut(crate::workflow_contract::PROPOSAL).unwrap();proposal["summary"]=json!("仅改摘要不构成新配置");
        if changed {proposal["spec"][0]["red_checks"]=json!([]);proposal["spec"][0]["green_checks"]=json!(["baseline"]);}
        save_run(&state.checkpoint_directory,&checkpoint).unwrap();
        run(&directory,&AtomicU8::new(0),|_,_|{}).unwrap();
        state=read(&directory).unwrap();checkpoint=open_run(&state.checkpoint_directory,&state.binding).unwrap();
        assert_eq!(state.calls,84,"不调用模型或Worker");
        if changed {
            assert_eq!(checkpoint.phase,RunPhase::Coverage,"{}",state.last_error);
            assert_eq!(checkpoint.receipts[crate::workflow_contract::SPEC_CHECK]["passed"],true);
            assert_eq!(checkpoint.receipts[crate::workflow_contract::SPEC_CHECK]["recovery_revision"],revision);
            assert!(checkpoint.receipts.iter().any(|(key,value)|key.starts_with("/contract/spec-check-history/")&&value==&original_failure));
        } else {
            assert_eq!(checkpoint.phase,RunPhase::SpecCheck);
            assert_eq!(checkpoint.receipts[crate::workflow_contract::SPEC_CHECK],original_failure);
            assert!(!directory.join("spec-check").exists());
        }
    }
}

#[test]
fn role_connection_mode_rejects_unknown_and_api_only_cli_modes() {
    let project=Project::new();let mut config=project.state().config;
    let role=json!({"program":std::env::current_exe().unwrap(),"provider":"codex"});
    config.worker=serde_json::from_value(role.clone()).unwrap();config.reviewer=serde_json::from_value(role).unwrap();
    for mode in ["","settings","cli"] {config.worker.connection_mode=mode.into();config.validate().unwrap();}
    config.worker.connection_mode="unregistered".into();
    assert!(config.validate().unwrap_err().contains("接入方式"));
    config.worker.connection_mode="cli".into();config.worker.provider="glm".into();
    assert!(config.validate().unwrap_err().contains("接入方式"));
}

#[test]
fn same_frozen_plan_continues_to_assignments_without_repeating_initial_red_checks() {
    let project = Project::new();
    fs::write(project.0.join("completed.md"), "已完成的文档候选\n").unwrap();
    project.git(&["add", "completed.md"]);
    project.git(&["commit", "-m", "准备已完成候选"]);
    let directory = project.0.join("saved-run");
    let mut config = project.state().config;
    config.worker = serde_json::from_value(json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","args":["{context}","{report}"]})).unwrap();
    config.reviewer = config.worker.clone();
    config.task_type = "code".into();
    config.max_agent_calls = 1;
    config.checks.insert("baseline".into(),
        "test -f completed.md || { echo DOCUMENT_MISSING; exit 7; }".into());
    config.checks.insert("syntax".into(), "git diff --check".into());
    initialize(&directory, "frozen-replan", config).unwrap();
    let mut state = read(&directory).unwrap();
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    let requirements = json!([
        {"id":"R1","criterion_id":"main:1","requirement":"交付文档","acceptance":"文档存在",
         "check_ids":["baseline"],"precheck_ids":["syntax"],"red_checks":[{"check_id":"baseline","failure_marker":"DOCUMENT_MISSING"}]},
        {"id":"R2","criterion_id":"req:1:1","requirement":"只读验证","acceptance":"重读文档",
         "check_ids":["baseline"]}
    ]);
    // A resumed run already froze this exact specification before implementation.
    crate::workflow_contract::freeze_requirements(&mut checkpoint,
        serde_json::from_value(requirements.clone()).unwrap(), vec![]).unwrap();
    let frozen_version = crate::workflow_contract::version(&checkpoint).clone();
    checkpoint.receipts.insert(crate::workflow_contract::REQUIRED.into(), json!(true));
    state.calls = 1;
    account_usage(&directory, &mut state, true).unwrap();
    checkpoint.budget.used = serde_json::from_value(state.used_budget()).unwrap();
    let original_budget = checkpoint.budget.clone();
    let mut report = turn::template(RunPhase::Plan, &state, &checkpoint);
    report["spec"] = requirements;
    state.pending = Some(report);
    state.pending_phase = Some(RunPhase::Plan);
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    persist(&directory, &mut state).unwrap();
    run(&directory, &AtomicU8::new(0), |_, _| {}).unwrap();
    let after = read(&directory).unwrap();
    let saved = open_run(&after.checkpoint_directory, &after.binding).unwrap();
    assert_eq!(saved.phase, RunPhase::PlanAssignments, "{}", after.last_error);
    assert_eq!(*crate::workflow_contract::version(&saved), frozen_version);
    assert_eq!(saved.budget, original_budget);
    assert_eq!(after.calls, 1, "消费捕获报告不新增模型调用");
    assert!(!directory.join("spec-check").exists(), "不对已实现候选重跑初始红灯");
}

#[test]
fn blocked_phase_progress_can_use_existing_replan_without_a_managed_escalation() {
    for phase in [RunPhase::Plan, RunPhase::PlanAssignments, RunPhase::Coverage] {
        let project = Project::new();
        let mut state = project.state();
        state.calls = 65;
        state.config.max_agent_calls = 1000;
        let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
            "binding":state.binding,"phase":phase,"tasks":[{"id":"T-3","depends_on":[]}],"accepted":[],
            "budget":{"authorized":{"calls":1000},"used":{"calls":65}},
            "receipts":{phase_progress::RECEIPT:{"input_revision":state.binding.input_revision,
                "awaiting_revised_plan":true,"blocked":"原规划修正耗尽"},
                "/managed/task/T-3":{"attempts":2,"rulings":1}}
        })).unwrap();
        let original = checkpoint.clone();
        let revision = report_correction::replan_revision(&state, &checkpoint).expect("明确停止的普通任务也须支持已有恢复入口");
        state.active_since = Some(123);
        assert!(report_correction::replan_revision(&state, &checkpoint).is_none());
        state.active_since = None;
        checkpoint.receipts.get_mut(phase_progress::RECEIPT).unwrap()["input_revision"] = json!("old");
        assert!(report_correction::replan_revision(&state, &checkpoint).is_none());
        checkpoint = original.clone();
        checkpoint.receipts.get_mut(phase_progress::RECEIPT).unwrap()["blocked"] = Value::Null;
        assert!(report_correction::replan_revision(&state, &checkpoint).is_none());
        checkpoint = original.clone();
        checkpoint.phase = RunPhase::Execute;
        assert!(report_correction::replan_revision(&state, &checkpoint).is_none());
        checkpoint = original.clone();
        fs::create_dir_all(&state.checkpoint_directory).unwrap();
        crate::run_checkpoint::create_run(&state.checkpoint_directory, &checkpoint).unwrap();
        let payload = json!({"revision":revision,"request":"逐字复用原冻结规格和验收脚本，仅修正遗漏"});
        report_correction::replan(&project.0, &mut state, &payload).unwrap();
        let after = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        assert_eq!(after.phase, RunPhase::Plan);
        assert_eq!(after.budget, original.budget);
        assert_eq!(after.tasks, original.tasks);
        assert_eq!(after.accepted, original.accepted);
        assert_eq!(after.receipts["/managed/task/T-3"], original.receipts["/managed/task/T-3"]);
        assert_eq!(after.receipts[phase_progress::RECEIPT]["blocked"], Value::Null);
        assert_eq!(after.receipts[report_correction::OPERATOR_REPLAN]["request"], payload["request"]);
        assert_eq!(state.calls, 65);
        assert!(project.0.join("report-corrections").is_dir());
    }
}

#[test]
fn ci_configuration_is_protected_even_before_files_exist() {
    let project = Project::new();
    let state = project.state();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"execute","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    let protected = verification::protected_paths(&state, &checkpoint).unwrap();
    for file in [".github/workflows/new.yml", ".gitlab-ci.yml", ".circleci/config.yml",
        "Jenkinsfile", ".buildkite/pipeline.yml", "azure-pipelines.yml", "bitbucket-pipelines.yml",
        ".auto-monitor-pipeline.json"] {
        assert!(protected.iter().any(|path| crate::native_isolation::path_is_protected(file, path)), "{file}");
    }
    assert!(!protected.iter().any(|path| crate::native_isolation::path_is_protected("src/main.rs", path)));
}

#[test]
fn automatic_acceptance_preserves_deferred_and_blocked_publication_outcomes() {
    assert!(delivery::Publication::Published
        .require_published()
        .unwrap());
    assert!(!delivery::Publication::Deferred.require_published().unwrap());
    assert_eq!(
        delivery::Publication::SourceBlocked("原工作区被占用，保留候选".into())
            .require_published()
            .unwrap_err(),
        "原工作区被占用，保留候选"
    );
}

#[test]
fn exhausted_environment_wait_requires_manual_recovery_but_storage_cleanup_remains_actionable() {
    let project = Project::new();
    let state = project.state();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"execute","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":10},"used":{"calls":0}},"receipts":{}
    }))
    .unwrap();
    for (kind, expected) in [
        ("configuration_changed", "manual_recovery"),
        ("storage_available", "external_wait"),
        ("shared_storage_available", "external_wait"),
        ("session_cleanup", "external_wait"),
    ] {
        let wait = json!({"status":"waiting","expected_calls":0,"resume_phase":"execute",
            "attempts":crate::native_wait::MAX_RESUMES,"probe":{"kind":kind}});
        let intervention = workflow_intervention(&state, &checkpoint, &Value::Null, &wait).unwrap();
        assert_eq!(intervention["kind"], expected, "{kind}");
    }
}
