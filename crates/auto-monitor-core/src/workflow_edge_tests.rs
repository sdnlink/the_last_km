use super::*;
use project_pipeline::edge_tests::Project;

#[cfg(unix)]
#[test]
fn incompatible_spec_script_captures_the_original_plan_phase_before_repair() {
    let project = Project::new();
    let mut state = project.state();
    state.project_policies.clear();
    state.config.worker.program = "/bin/false".into();
    state.config.reviewer.program = "/bin/false".into();
    state.config.worker.provider = "adapter".into();
    state.config.reviewer.provider = "adapter".into();
    state.config.max_agent_calls = 1;
    state.failed_stage = Some(RunPhase::Execute);
    let proposal = json!({"spec":[{"id":"R1","criterion_id":"main:1","requirement":"交付文本",
        "acceptance":"读取交付内容","check_ids":["A-1"],"precheck_ids":["A-1:syntax"],
        "red_checks":[{"check_id":"A-1","failure_marker":"missing"}]}],
        "acceptance_tests":[{"id":"A-1","shell":"powershell","source":"exit 7"}]});
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"spec_check","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":1},"used":{"calls":0}},
        "receipts":{(crate::workflow_contract::PROPOSAL):proposal}
    })).unwrap();
    fs::create_dir_all(&state.checkpoint_directory).unwrap();
    create_run(&state.checkpoint_directory, &checkpoint).unwrap();
    persist(&project.0, &mut state).unwrap();
    let _ = run(&project.0, &AtomicU8::new(0), |_, _| {});
    let after = read(&project.0).unwrap();
    assert_eq!(after.invalid_report, Some(proposal));
    assert_eq!(after.invalid_report_phase, Some(RunPhase::Plan));
    assert_eq!(after.failed_stage, Some(RunPhase::Execute));
    assert_eq!(report_correction::draft(&project.0, &after).unwrap()["stage"], "plan");
}

#[test]
fn invalid_report_origin_survives_reopen_and_keeps_pending_and_waiting_sources_separate() {
    let project = Project::new();
    let mut state = project.state();
    state.failed_stage = Some(RunPhase::Execute);
    state.calls = 11;
    state.elapsed_seconds = 42.0;
    state.report_repairs = 2;
    state.last_error = "原规划校验失败".into();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"plan_assignments","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":20},"used":{"calls":11}},"receipts":{}
    })).unwrap();
    fs::create_dir_all(&state.checkpoint_directory).unwrap();
    create_run(&state.checkpoint_directory, &checkpoint).unwrap();
    assert_eq!(report_correction::draft(&project.0, &state).unwrap()["available"], false);
    let report = turn::template(RunPhase::PlanAssignments, &state, &checkpoint);
    state.pending = Some(report.clone());
    state.pending_phase = Some(RunPhase::PlanAssignments);
    report_correction::capture_invalid(&mut state, RunPhase::PlanAssignments, report.clone());
    persist(&project.0, &mut state).unwrap();
    let mut state = read(&project.0).unwrap();
    assert_eq!(state.invalid_report_phase, Some(RunPhase::PlanAssignments));
    assert!(state.pending.is_none() && state.pending_phase.is_none());
    assert_eq!(state.calls, 11);
    assert_eq!(state.elapsed_seconds, 42.0);
    assert_eq!(state.report_repairs, 2);
    assert_eq!(state.failed_stage, Some(RunPhase::Execute));
    assert_eq!(state.last_error, "原规划校验失败");
    let origin = report_correction::draft(&project.0, &state).unwrap();
    assert_eq!(origin["stage"], "plan_assignments");
    checkpoint.phase = RunPhase::Coverage;
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    assert_eq!(report_correction::draft(&project.0, &state).unwrap()["revision"], origin["revision"]);
    let review = turn::template(RunPhase::Coverage, &state, &checkpoint);
    state.pending = Some(review.clone());state.pending_phase = Some(RunPhase::Coverage);
    let selected = report_correction::draft(&project.0, &state).unwrap();
    assert_eq!(selected["stage"], "coverage");
    assert_eq!(selected["report"], review);
    assert_ne!(selected["revision"], origin["revision"]);
    state.pending = None;state.pending_phase = Some(RunPhase::Review);
    assert_eq!(report_correction::draft(&project.0, &state).unwrap()["stage"], "plan_assignments");
    state.invalid_report_phase = None;
    assert_eq!(report_correction::draft(&project.0, &state).unwrap()["stage"], "coverage");
    checkpoint.phase = RunPhase::Waiting;
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    assert!(report_correction::draft(&project.0, &state).unwrap_err().contains("无法确认"));
    let mut wait = json!({"version":1,"binding":state.binding,"key":"saved","condition":"等待修正",
        "probe":{"kind":"configuration_changed"},"resume_phase":"plan_assignments","role_wait":false,
        "status":"waiting","expected_calls":11,"attempts":0,"probes":0,"next_probe_at":0,
        "last_probe_at":null,"config_digest":"original","last_observation":null,"last_error":""});
    save_json(&project.0.join("recovery-wait.json"), &wait).unwrap();
    assert_eq!(report_correction::draft(&project.0, &state).unwrap()["stage"], "plan_assignments");
    wait["resume_phase"] = json!("waiting");
    save_json(&project.0.join("recovery-wait.json"), &wait).unwrap();
    assert!(report_correction::draft(&project.0, &state).is_err());
    wait["resume_phase"] = json!("plan_assignments");
    wait["binding"]["candidate_id"] = json!("other");
    save_json(&project.0.join("recovery-wait.json"), &wait).unwrap();
    assert!(report_correction::draft(&project.0, &state).is_err());
    state.invalid_report_phase = Some(RunPhase::PlanAssignments);
    assert_eq!(report_correction::draft(&project.0, &state).unwrap()["stage"], "plan_assignments");
    assert_eq!(state.invalid_report, Some(report));
}

#[test]
fn legacy_code_replan_requires_real_spec_without_replacing_history_or_budget() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    state.calls = 4;
    state.elapsed_seconds = 12.0;
    state.last_error = "旧计划缺少开发阶段，须恢复重规划".into();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"waiting",
        "tasks":[{"id":"DONE","depends_on":[]}],"accepted":["DONE"],
        "budget":{"authorized":{"calls":30},"used":{"calls":4}},
        "receipts":{"DONE":{"summary":"旧版已接收业务"},
            "/managed/escalated":{"reason":"等待人工"},
            "/recovery/human-source":{"binding":state.binding,"phase":"recover","report":{"action":"escalate"}}}
    })).unwrap();
    fs::create_dir_all(&state.checkpoint_directory).unwrap();
    create_run(&state.checkpoint_directory, &checkpoint).unwrap();
    persist(&project.0, &mut state).unwrap();
    let revision = report_correction::replan_revision(&state, &checkpoint).unwrap();
    report_correction::replan(&project.0, &mut state, &json!({
        "revision":revision,"request":"保留旧版成果，补审当前结构化需求和开发阶段"
    })).unwrap();
    let saved = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(saved.phase, RunPhase::Plan);
    assert_eq!(saved.receipts[crate::workflow_contract::REQUIRED], true);
    assert!(crate::workflow_contract::context_for_approval(&saved)["spec"].is_null());
    assert_eq!(saved.accepted, checkpoint.accepted);
    assert_eq!(saved.tasks, checkpoint.tasks);
    assert_eq!(saved.budget, checkpoint.budget);
    assert_eq!(saved.receipts["DONE"], checkpoint.receipts["DONE"]);
    assert_eq!(state.calls, 4);
    assert_eq!(state.elapsed_seconds, 12.0);
}

#[test]
fn unmanaged_human_escalation_exposes_bound_replan_without_renewing_limits() {
    let project = Project::new();
    let state = project.state();
    assert!(!state.config.managed_plan);
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({"binding":state.binding,
        "phase":"waiting","tasks":[],"accepted":[],"budget":{"authorized":{},"used":{}},
        "receipts":{"/managed/escalated":{"reason":"等待人工"},"/recovery/human-source":{"binding":state.binding,"phase":"recover",
            "report":{"action":"escalate"}}}})).unwrap();
    assert!(report_correction::replan_revision(&state, &checkpoint).is_some());
    checkpoint.receipts.get_mut("/recovery/human-source").unwrap()["binding"]["candidate_id"] = json!("old");
    assert!(report_correction::replan_revision(&state, &checkpoint).is_none());
    checkpoint.receipts.get_mut("/recovery/human-source").unwrap()["binding"] = json!(state.binding);
    checkpoint.receipts.get_mut("/recovery/human-source").unwrap()["report"]["action"] = json!("wait");
    assert!(report_correction::replan_revision(&state, &checkpoint).is_none());
}

#[test]
fn exhausted_assignment_replan_requires_current_stopped_escalation() {
    for phase in [RunPhase::Execute, RunPhase::Arbitrate] {
        let project = Project::new();
        let mut state = project.state();
        let checkpoint: RunCheckpoint = serde_json::from_value(json!({
            "binding":state.binding,"phase":phase,"tasks":[{"id":"BUILD","depends_on":[]}],"accepted":[],
            "budget":{"authorized":{},"used":{}},"receipts":{
                "/contract/required":true,"/managed/task/BUILD":{"attempts":4,"rulings":2},
                "/managed/escalated":{"input_revision":state.binding.input_revision,"phase":phase,
                    "task_id":"BUILD","reason":"当前派单次数耗尽"}}
        })).unwrap();
        assert!(report_correction::replan_revision(&state, &checkpoint).is_some());
        state.active_since = Some(1);
        assert!(report_correction::replan_revision(&state, &checkpoint).is_none());
        state.active_since = None;
        for (field, value) in [("input_revision", json!("old")), ("phase", json!("review")),
            ("task_id", json!("OTHER")), ("reason", json!("")), ("reason", Value::Null)] {
            let mut invalid = checkpoint.clone();
            invalid.receipts.get_mut("/managed/escalated").unwrap()[field] = value;
            assert!(report_correction::replan_revision(&state, &invalid).is_none(), "{field}");
        }
        let mut invalid = checkpoint.clone();
        invalid.binding.candidate_id = "old-candidate".into();
        assert!(report_correction::replan_revision(&state, &invalid).is_none());
        invalid = checkpoint.clone();
        invalid.receipts.remove("/managed/escalated");
        assert!(report_correction::replan_revision(&state, &invalid).is_none());
        invalid = checkpoint.clone();
        invalid.receipts.remove("/contract/required");
        assert!(report_correction::replan_revision(&state, &invalid).is_none());
        invalid = checkpoint.clone();
        invalid.receipts.remove("/managed/task/BUILD");
        assert!(report_correction::replan_revision(&state, &invalid).is_none());
        invalid = checkpoint.clone();
        invalid.tasks.clear();
        assert!(report_correction::replan_revision(&state, &invalid).is_none());
        invalid = checkpoint.clone();
        invalid.phase = RunPhase::Review;
        assert!(report_correction::replan_revision(&state, &invalid).is_none());
    }
}

#[test]
fn exhausted_assignment_native_replan_preserves_counters_and_audit_after_reopen() {
    for phase in [RunPhase::Execute, RunPhase::Arbitrate] {
        let project = Project::new();
        let mut state = project.state();
        state.calls = 19;
        state.elapsed_seconds = 123.0;
        state.last_error = "当前派单次数耗尽".into();
        let checkpoint: RunCheckpoint = serde_json::from_value(json!({
            "binding":state.binding,"phase":phase,
            "tasks":[{"id":"DONE","depends_on":[]},{"id":"BUILD","depends_on":["DONE"]}],
            "accepted":["DONE"],"budget":{"authorized":{"calls":1000},"used":{"calls":19}},
            "receipts":{"/contract/required":true,"DONE":{"summary":"已接收成果"},
                "/managed/task/BUILD":{"attempts":4,"rulings":2},
                "/managed/escalated":{"input_revision":state.binding.input_revision,"phase":phase,
                    "task_id":"BUILD","reason":state.last_error}}
        })).unwrap();
        fs::create_dir_all(&state.checkpoint_directory).unwrap();
        create_run(&state.checkpoint_directory, &checkpoint).unwrap();
        persist(&project.0, &mut state).unwrap();
        let initial_progress = progress(&project.0).unwrap();
        let request = json!({"revision":initial_progress["recovery_replan_revision"],
            "request":"核对当前派单的执行前置条件，保留计数及已接收成果后重新规划"});
        assert!(manage(&project.0, "replan-recovery", &json!({"revision":"stale","request":"核对条件"})).is_err());
        assert_eq!(open_run(&state.checkpoint_directory, &state.binding).unwrap(), checkpoint);
        let result = manage(&project.0, "replan-recovery", &request).unwrap();
        assert_eq!(result["phase"], "plan");
        let after = read(&project.0).unwrap();
        let mut saved = open_run(&after.checkpoint_directory, &after.binding).unwrap();
        assert_eq!(after.binding, state.binding);
        assert_eq!(after.calls, state.calls);
        assert_eq!(after.elapsed_seconds, state.elapsed_seconds);
        assert_eq!(saved.budget, checkpoint.budget);
        assert_eq!(saved.tasks, checkpoint.tasks);
        assert_eq!(saved.accepted, checkpoint.accepted);
        assert_eq!(saved.receipts["DONE"], checkpoint.receipts["DONE"]);
        assert_eq!(saved.receipts["/managed/task/BUILD"], checkpoint.receipts["/managed/task/BUILD"]);
        assert!(!saved.receipts.contains_key("/managed/escalated"));
        let audit: Value = serde_json::from_slice(&fs::read(project.0.join(result["audit"].as_str().unwrap())).unwrap()).unwrap();
        assert_eq!(audit["reason"], state.last_error);
        assert_eq!(audit["binding"], json!(state.binding));
        saved.phase = phase;
        saved.receipts.insert("/managed/escalated".into(), checkpoint.receipts["/managed/escalated"].clone());
        assert!(managed_limits::attempt_limit(&saved).is_some(), "重规划不续期原派单");
        save_run(&after.checkpoint_directory, &saved).unwrap();
        let repeated = json!({"revision":progress(&project.0).unwrap()["recovery_replan_revision"],
            "request":request["request"]});
        assert!(manage(&project.0, "replan-recovery", &repeated).unwrap_err().contains("同一候选"));
    }
}

#[test]
fn new_input_on_legacy_code_task_adopts_serial_design_without_resetting_history() {
    for task_type in ["code", "documentation"] {
        let project = Project::new();
        let mut state = project.state();
        state.config.task_type = task_type.into();
        state.calls = 104;
        let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
            "binding":state.binding,"phase":"plan_assignments",
            "tasks":[{"id":"ALREADY","depends_on":[]}],"accepted":["ALREADY"],
            "budget":{"authorized":{"calls":1000},"used":{"calls":104}},
            "receipts":{
                "ALREADY":{"summary":"历史任务已接收"},
                (crate::workflow_contract::WORK_PLAN):{"input_revision":state.binding.input_revision,"worker_details":{}}
            }
        })).unwrap();
        fs::create_dir_all(&state.checkpoint_directory).unwrap();
        create_run(&state.checkpoint_directory, &checkpoint).unwrap();
        let old = checkpoint.clone();
        let old_path = state.checkpoint_directory.clone();
        state.config.requirement.push_str("\n补充一条需求");
        update_input(&project.0, &mut state, &mut checkpoint).unwrap();
        let saved = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        assert_eq!(saved.phase, RunPhase::Plan);
        assert_eq!(worker_design::required(&saved), task_type == "code");
        assert_eq!(saved.accepted, old.accepted);
        assert_eq!(saved.budget, old.budget);
        assert_eq!(saved.receipts.get("ALREADY"), old.receipts.get("ALREADY"));
        assert_eq!(state.calls, 104);
        assert!(!saved.receipts.contains_key(crate::workflow_contract::WORK_PLAN));
        assert_eq!(open_run(&old_path, &old.binding).unwrap(), old);
    }
}

#[test]
fn planning_report_correction_validates_stages_before_writing_and_preserves_original_stop() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    state.project_policies.clear();
    state.calls = 89;
    let stages = ["design_document", "scaffold", "pseudocode", "function_contracts", "implementation", "verification"];
    let mut plan: Vec<_> = stages.iter().enumerate().map(|(i,stage)| json!({
        "id":format!("P{i}"),"module_id":"main","file":if i<4{format!("docs/{stage}.json")}else{"app.rs".into()},
        "symbol":"deliver","objective":"交付并核对本阶段","inputs":"已冻结需求","outputs":"已核对产物",
        "boundaries":["保持当前授权"],"verification":["Given 当前产物 | When 读取实际JSON | Then 内容符合阶段要求"],
        "depends_on":if i==0{json!([])}else if i<4{json!([format!("P{}",i-1)])}else{json!(["P3"])},
        "delivery_scope":if i==5{"requirement"}else{"function"},"criterion_ids":["main:1","req:1:1"],"check_ids":["syntax"],
        "edit_files":[],"test_files":[],"dispatch_requirements":null,"review_test":null,
        "development_stage":stage,"development_artifact":if i<4{format!("docs/{stage}.json")}else{String::new()},
        "kind":if i==5{json!("verification")}else{Value::Null}
    })).collect();
    for task in &mut plan { if task["kind"].is_null() { task.as_object_mut().unwrap().remove("kind"); } }
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"plan_assignments","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":1000},"used":{"calls":90}},"receipts":{
            "/recovery/spec-replan":{"binding":state.binding,"revision":"used-once"},
            "/contract/spec-check":{"passed":true},"/contract/verification-history/original":{"passed":false},
            "/recovery/phase-progress":{"input_revision":state.binding.input_revision,"awaiting_revised_plan":true,"blocked":"旧格式阻塞","entries":[["plan_assignments",1]],"arbitrated":true}}})).unwrap();
    fs::create_dir_all(&state.checkpoint_directory).unwrap();
    crate::run_checkpoint::create_run(&state.checkpoint_directory, &checkpoint).unwrap();
    let mut report = turn::template(RunPhase::PlanAssignments, &state, &checkpoint);
    report["action"] = json!("dispatch");report["summary"] = json!("仅修正报告字段，不改变流转依据");report["plan"] = json!(plan);
    report["design"] = json!("模块、数据流及验证方式。".repeat(600));
    let valid = report.clone();
    report["plan"][0]["delivery_scope"] = json!("module");
    state.invalid_report = Some(report.clone());
    state.last_error = "原始派单校验失败".into();
    state.failed_stage = Some(RunPhase::Execute);
    let draft = report_correction::draft(&project.0, &state).unwrap();
    assert_eq!(draft["stage"], "plan_assignments", "旧执行失败不得覆盖当前规划报告来源");
    let before = serde_json::to_value(&state).unwrap();
    assert!(report_correction::correct(&project.0, &mut state, &json!({"revision":"old-execute-revision","report":valid})).unwrap_err().contains("报告已变化"));
    assert_eq!(serde_json::to_value(&state).unwrap(), before);
    let error = report_correction::correct(&project.0, &mut state, &json!({"revision":draft["revision"],"report":report})).unwrap_err();
    assert!(error.contains("P0") && error.contains("delivery_scope") && error.contains("function"),"{error}");
    assert_eq!(serde_json::to_value(&state).unwrap(), before);
    assert_eq!(open_run(&state.checkpoint_directory, &state.binding).unwrap(), checkpoint);
    assert!(!project.0.join("report-update.json").exists());
    assert!(!project.0.join("report-corrections").exists());
    for (design, expected) in [(json!("  "), "须填写 design"),
                                (json!("测".repeat(PLAN_DESIGN_MAX_BYTES / 3 + 1)), "超过 32768 字节")] {
        let mut invalid = valid.clone();
        invalid["design"] = design;
        let error = report_correction::correct(&project.0, &mut state, &json!({"revision":draft["revision"],"report":invalid})).unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert_eq!(serde_json::to_value(&state).unwrap(), before);
        assert!(!project.0.join("report-corrections").exists());
    }
    let mut invalid_assertion = valid.clone();
    invalid_assertion["plan"][0]["verification"] = json!(["Given 设计JSON | When 读取 | Then结构正确"]);
    let error = report_correction::correct(&project.0, &mut state, &json!({"revision":draft["revision"],"report":invalid_assertion})).unwrap_err();
    assert!(error.contains("verification"),"{error}");
    assert_eq!(serde_json::to_value(&state).unwrap(), before);
    assert!(!project.0.join("report-corrections").exists());
    report_correction::correct(&project.0, &mut state, &json!({"revision":draft["revision"],"report":valid})).unwrap();
    let saved = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(saved.phase, RunPhase::PlanAssignments);
    assert_eq!(saved.budget, checkpoint.budget);
    let mut expected_receipts = checkpoint.receipts.clone();
    expected_receipts.get_mut(phase_progress::RECEIPT).unwrap()["blocked"] = Value::Null;
    assert_eq!(saved.receipts, expected_receipts);
    let audit:Value=serde_json::from_slice(&fs::read(fs::read_dir(project.0.join("report-corrections")).unwrap().next().unwrap().unwrap().path()).unwrap()).unwrap();
    assert_eq!(audit["previous_phase_progress"], checkpoint.receipts[phase_progress::RECEIPT]);
    assert_eq!(audit["previous_error"], before["last_error"]);
    assert_eq!(state.calls, 89);
    assert_eq!(state.pending, Some(valid.clone()));
    assert_eq!(state.pending_phase, Some(RunPhase::PlanAssignments));
    assert_eq!(state.invalid_report, None);
    assert_eq!(state.invalid_report_phase, None);
    assert_eq!(state.failed_stage, Some(RunPhase::Execute));
    state.config.development_kind = Some(DevelopmentKind::Bugfix);
    let draft = report_correction::draft(&project.0, &state).unwrap();
    let mut bugfix = valid.clone();
    bugfix.as_object_mut().unwrap().remove("design");
    bugfix["diagnosis"] = json!({"location":"app.rs","cause":"缺少分支","test_gap":"缺少断言","repair":"添加分支"});
    report_correction::correct(&project.0, &mut state, &json!({"revision":draft["revision"],"report":bugfix})).unwrap();
    state.config.task_type = "documentation".into();
    let draft = report_correction::draft(&project.0, &state).unwrap();
    report_correction::correct(&project.0, &mut state, &json!({"revision":draft["revision"],"report":valid})).unwrap();
    assert_eq!(open_run(&state.checkpoint_directory, &state.binding).unwrap(), saved);
}

#[test]
fn detail_corrections_bind_the_current_submission_and_reviewer_digest() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    let requirement = json!({"id":"R1","criterion_id":"main:1"});
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"plan_assignments","tasks":[{"id":"BUILD","depends_on":[]}],"accepted":[],
        "budget":{"authorized":{"calls":1000},"used":{"calls":12}},"receipts":{
            (worker_design::REQUIRED):1,
            "/contract/spec":{"input_revision":state.binding.input_revision,"version":"v1"},
            (crate::workflow_contract::WORK_PLAN):{"input_revision":state.binding.input_revision,"spec_version":"v1",
                "spec":[requirement],"worker_details":{},"approved_details":{}}
        }
    })).unwrap();
    fs::create_dir_all(&state.checkpoint_directory).unwrap();
    create_run(&state.checkpoint_directory, &checkpoint).unwrap();
    persist(&project.0, &mut state).unwrap();
    let observed = progress(&project.0).unwrap();
    assert_eq!(observed["design_requirement"], "T-1");
    assert_eq!(observed["assignment"]["id"], "BUILD");
    let mut submission = turn::template(RunPhase::PlanAssignments, &state, &checkpoint);
    submission["design_details"]["T-1"] = json!({"input":"原始需求","expected_output":"正确文本",
        "solution":"写入文本","verification":"逐字核对","conclusion":"等待审核"});
    worker_design::store(&mut checkpoint, &submission).unwrap();
    checkpoint.phase = RunPhase::Coverage;
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    assert_eq!(progress(&project.0).unwrap()["design_requirement"], "T-1");
    let mut review = turn::template(RunPhase::Coverage, &state, &checkpoint);
    review["design_reviews"]["T-1"]["verdict"] = json!("accept");
    review["design_reviews"]["T-1"]["evidence"] = json!("已核对预期输出和验证步骤");
    let valid_review = review.clone();
    review["design_reviews"]["T-1"]["sha256"] = json!("obsolete");
    state.last_error = "原报告摘要已失效".into();
    state.invalid_report = Some(review.clone());
    let draft = report_correction::draft(&project.0, &state).unwrap();
    assert_eq!(draft["report"]["design_reviews"]["T-1"]["sha256"], "obsolete");
    assert_eq!(draft["template"]["design_reviews"]["T-1"]["sha256"], valid_review["design_reviews"]["T-1"]["sha256"]);
    let payload = |report| json!({"revision":draft["revision"],"report":report});
    assert!(report_correction::correct(&project.0, &mut state, &payload(review))
        .unwrap_err().contains("原样 sha256"));
    assert_eq!(open_run(&state.checkpoint_directory, &state.binding).unwrap(), checkpoint);
    assert!(report_correction::correct(&project.0, &mut state, &payload(valid_review.clone())).is_ok());
    assert_eq!(state.pending, Some(valid_review));
    assert_eq!(open_run(&state.checkpoint_directory, &state.binding).unwrap(), checkpoint);
    let mut legacy = checkpoint.clone();
    legacy.receipts.remove(worker_design::REQUIRED);
    legacy.receipts.get_mut(crate::workflow_contract::WORK_PLAN).unwrap().as_object_mut().unwrap().remove("pending_detail");
    let proposal = json!({"plan":legacy.tasks});
    legacy.receipts.insert(crate::workflow_contract::PROPOSAL.into(),proposal.clone());
    legacy.receipts.insert(design_review::RECEIPT.into(),json!({"sequential":true,"spec_version":"v1",
        "proposal":crate::execution_evidence::digest(proposal.to_string().as_bytes()),
        "requirements":{"T-1":{"review":null}}}));
    save_run(&state.checkpoint_directory, &legacy).unwrap();
    assert_eq!(progress(&project.0).unwrap()["design_requirement"], "T-1");
    legacy.receipts.get_mut(design_review::RECEIPT).unwrap()["requirements"]["T-1"]["review"]=json!({"verdict":"accept"});
    save_run(&state.checkpoint_directory, &legacy).unwrap();
    assert!(progress(&project.0).unwrap()["design_requirement"].is_null());
    legacy.phase=RunPhase::Execute;
    save_run(&state.checkpoint_directory, &legacy).unwrap();
    assert!(progress(&project.0).unwrap()["design_requirement"].is_null());
}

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

    let mut legacy = saved;
    legacy.receipts.remove(worker_design::REQUIRED);
    let mut state = after;
    let mut detail = turn::template(RunPhase::PlanAssignments, &state, &legacy);
    detail["design_details"]["T-1"] = json!({"solution":"保留已完成文档","verification":"重读文档"});
    state.pending = Some(detail.clone());
    state.pending_phase = Some(RunPhase::PlanAssignments);
    save_run(&state.checkpoint_directory, &legacy).unwrap();
    persist(&directory, &mut state).unwrap();
    run(&directory, &AtomicU8::new(0), |_, _| {}).unwrap();
    let state = read(&directory).unwrap();
    let updated = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(updated.phase, RunPhase::PlanAssignments, "{}", state.last_error);
    let plan = crate::workflow_contract::planning_spec(&updated).unwrap();
    assert_eq!(plan["worker_details"]["T-1"], detail["design_details"]["T-1"]);
    assert!(plan["pending_detail"].is_null());
    assert_eq!(updated.budget, original_budget);
}

#[test]
fn shared_interfaces_participate_in_the_baseline_recovery_fingerprint() {
    let baseline = json!({"spec":[],"acceptance_tests":[],"execution_configuration":null,"shared_interfaces":[]});
    let mut updated = baseline.clone();
    updated["shared_interfaces"] = json!([{"id":"delivery","contract":"读取交付文件","requirements":["T-1","T-2"]}]);
    assert_ne!(report_correction::spec_fingerprint(&updated), report_correction::spec_fingerprint(&baseline));
    updated["summary"] = json!("只改摘要");
    let with_summary = report_correction::spec_fingerprint(&updated);
    updated.as_object_mut().unwrap().remove("summary");
    assert_eq!(report_correction::spec_fingerprint(&updated), with_summary);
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
