use super::*;
use project_pipeline::edge_tests::Project;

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
