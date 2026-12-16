use std::{
    env, fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use auto_monitor_core::{
    protocol::ProtocolError,
    recovery::{route_recovery, FailedStage, RecoveryRoute, RecoveryTarget},
    run_checkpoint::{
        create_run, open_run, save_run, RunBinding, RunCheckpoint, RunPhase, CHECKPOINT_FILE,
        ROUTING_FILE,
    },
    supervisor::{route_report, ReportRole, ReportRoute, RouteError},
};
use serde_json::{json, Value};

const WORKER_REQUEST: &str = "  在本轮执行目录准备测试数据库\n保留原日志。  ";
const REVIEWER_REQUEST: &str = "  复核原始回执\n逐项判断验收范围。  ";
const PLAN_REQUEST: &str = "  按原需求继续规划。  ";

static NEXT_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

struct Run {
    directory: PathBuf,
    binding: RunBinding,
}

impl Run {
    fn new(assigned: bool) -> Self {
        let ordinal = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let directory =
            env::temp_dir().join(format!("referee-routing-{}-{ordinal}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let state: RunCheckpoint = serde_json::from_value(json!({
            "binding": {
                "run_id": "run-A",
                "candidate_id": if assigned { "candidate-A" } else { "" },
                "input_revision": "revision-A"
            },
            "phase": if assigned { "execute" } else { "recover" },
            "tasks": if assigned { json!([{"id": "FIRST", "depends_on": []}]) } else { json!([]) },
            "accepted": [],
            "budget": {"authorized": {"calls": 10}, "used": {"calls": 3}},
            "receipts": {}
        }))
        .unwrap();
        create_run(&directory, &state).unwrap();
        Self {
            directory,
            binding: state.binding,
        }
    }

    fn checkpoint(&self) -> RunCheckpoint {
        open_run(&self.directory, &self.binding).unwrap()
    }

    fn enter_recovery(&self) {
        let mut state = self.checkpoint();
        state.phase = RunPhase::Recover;
        save_run(&self.directory, &state).unwrap();
    }

    fn report(&self, action: &str, requests: &[&str]) -> Value {
        let task = if self.binding.candidate_id.is_empty() {
            ""
        } else {
            "FIRST"
        };
        json!({
            "version": 1, "action": action, "summary": "Local fixture",
            "task_id": task, "candidate_id": self.binding.candidate_id,
            "input_revision": "revision-A", "wait_condition": "", "requests": requests,
            "evidence": [], "blockers": [], "module_ids": [], "retired_task_ids": [],
            "plan": [], "modules": [], "execution_results": [], "issue_resolutions": []
        })
    }

    fn recover(&self, stage: FailedStage, report: &Value) -> Result<RecoveryRoute, RouteError> {
        route_recovery(&self.directory, &self.binding, stage, &report.to_string())
    }

    fn disk_state(&self) -> [Option<Vec<u8>>; 2] {
        [CHECKPOINT_FILE, ROUTING_FILE].map(|file| match fs::read(self.directory.join(file)) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => panic!("cannot read {file}: {error}"),
        })
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[test]
fn worker_replan_provenance_survives_wait_and_prevents_reviewing_an_old_submission() {
    let run = Run::new(true);
    let mut state = run.checkpoint();
    state.receipts.insert("FIRST".into(), run.report("submit", &[]));
    state.receipts.insert("/contract/required".into(), json!(true));
    save_run(&run.directory, &state).unwrap();
    let replan = run.report("replan", &["当前派单受阻，请先裁决"]);
    route_report(&run.directory, &run.binding, ReportRole::Worker, &replan.to_string()).unwrap();
    assert_eq!(run.checkpoint().phase, RunPhase::Recover);
    let before = run.disk_state();
    assert!(matches!(run.recover(FailedStage::Review, &run.report("retry_reviewer", &["复用旧提交"])), Err(RouteError::NoBoundSubmission)));
    assert_eq!(run.disk_state(), before);
    let mut wait = run.report("wait", &["等待必要外部条件"]);
    wait["wait_condition"] = json!("环境恢复后裁决");
    run.recover(FailedStage::Review, &wait).unwrap();
    assert_eq!(run.checkpoint().receipts["/recovery/worker-replan"], replan);
    assert!(!run.checkpoint().receipts.contains_key("/managed/task/FIRST"));
    run.enter_recovery();
    assert!(matches!(run.recover(FailedStage::Review, &run.report("retry_reviewer", &["不得复用旧提交"])), Err(RouteError::NoBoundSubmission)));
    run.recover(FailedStage::Review, &run.report("retry_worker", &[WORKER_REQUEST])).unwrap();
    let after = run.checkpoint();
    assert_eq!(after.phase, RunPhase::Execute);
    assert_eq!(after.receipts["/managed/task/FIRST"]["rulings"], 1);
    assert!(!after.receipts.contains_key("/recovery/worker-replan"));
    assert_eq!(after.receipts["/execution/replan"], replan, "保留原始受阻请求");
}

#[test]
fn a_stale_worker_request_does_not_override_the_current_recovery_stage() {
    for field in ["candidate_id", "input_revision", "task_id"] {
        let run = Run::new(true);
        let mut state = run.checkpoint();
        state.phase = RunPhase::Recover;
        state.receipts.insert("FIRST".into(), run.report("submit", &[]));
        let mut stale = run.report("replan", &["旧请求"]);
        stale[field] = json!("old");
        state.receipts.insert("/recovery/worker-replan".into(), stale);
        save_run(&run.directory, &state).unwrap();
        assert!(matches!(run.recover(FailedStage::Review, &run.report("retry_reviewer", &[REVIEWER_REQUEST])).unwrap().target, RecoveryTarget::Reviewer { .. }));
    }
    let run = Run::new(false);
    let mut state = run.checkpoint();
    state.receipts.insert("/recovery/worker-replan".into(), run.report("replan", &["旧请求没有派单"]));
    save_run(&run.directory, &state).unwrap();
    let mut wait = run.report("wait", &[]);
    wait["wait_condition"] = json!("等待规划前提");
    run.recover(FailedStage::Plan, &wait).unwrap();
    assert_eq!(run.checkpoint().phase, RunPhase::Waiting);
}

#[derive(Default)]
struct Roles {
    worker: Vec<Option<RecoveryRoute>>,
    reviewer: Vec<RecoveryRoute>,
    planner: Vec<RecoveryRoute>,
}

impl Roles {
    fn deliver(&mut self, route: RecoveryRoute) {
        match route.target {
            RecoveryTarget::Worker { .. } => self.worker.push(Some(route)),
            RecoveryTarget::Reviewer { .. } => self.reviewer.push(route),
            RecoveryTarget::Planner => self.planner.push(route),
            RecoveryTarget::Wait { .. } => panic!("wait must not invoke a role"),
        }
    }

    fn submit_original(&mut self, run: &Run) -> Value {
        self.worker.push(None);
        let mut receipt = run.report("submit", &[]);
        receipt["execution_results"] = json!([{
            "check_id": "fixture-failure", "command": "fixture", "exit_code": 7,
            "status": "failed", "stdout": "original-output", "stderr": "original-error",
            "artifacts": ["original.raw"]
        }]);
        let forwarded = route_report(
            &run.directory,
            &run.binding,
            ReportRole::Worker,
            &receipt.to_string(),
        )
        .unwrap();
        let ReportRoute::Review(report) = forwarded else {
            panic!("expected a reviewable submission");
        };
        assert_eq!(report.value(), &receipt);
        receipt
    }
}

#[test]
fn human_escalation_is_left_to_the_task_controller_without_rewriting_the_checkpoint() {
    let run = Run::new(true);
    run.enter_recovery();
    let before = run.disk_state();
    let decision = run.report("escalate", &["请由任务控制器转交人工处理"]);
    assert!(matches!(run.recover(FailedStage::Review, &decision), Err(RouteError::Protocol(ProtocolError::InvalidFormat(message))) if message.contains("human escalation")));
    assert_eq!(run.disk_state(), before);
}

#[test]
fn retry_worker_delivers_the_verbatim_database_request_to_the_original_worker() {
    let run = Run::new(true);
    let mut roles = Roles::default();
    roles.worker.push(None);
    run.enter_recovery();
    let decision = run.report("retry_worker", &[WORKER_REQUEST]);

    roles.deliver(run.recover(FailedStage::Execute, &decision).unwrap());

    assert_eq!(
        roles.worker,
        [
            None,
            Some(RecoveryRoute {
                binding: run.binding.clone(),
                target: RecoveryTarget::Worker {
                    task_id: "FIRST".into(),
                },
                requests: vec![WORKER_REQUEST.into()],
            }),
        ]
    );
    assert!(roles.reviewer.is_empty() && roles.planner.is_empty());
    let saved = run.checkpoint();
    assert_eq!(saved.phase, RunPhase::Execute);
    assert_eq!(saved.receipts["/recovery/referee"], decision);
}

#[test]
fn retry_reviewer_delivers_one_bound_continuation_and_never_reruns_worker() {
    let run = Run::new(true);
    let mut roles = Roles::default();
    let submission = roles.submit_original(&run);
    let before = run.checkpoint();
    run.enter_recovery();
    let decision = run.report("retry_reviewer", &[REVIEWER_REQUEST, "保留退出 7"]);

    roles.deliver(run.recover(FailedStage::Review, &decision).unwrap());
    assert!(run.recover(FailedStage::Review, &decision).is_err());

    assert_eq!(
        roles.reviewer,
        [RecoveryRoute {
            binding: RunBinding {
                run_id: "run-A".into(),
                candidate_id: "candidate-A".into(),
                input_revision: "revision-A".into(),
            },
            target: RecoveryTarget::Reviewer {
                task_id: "FIRST".into(),
                submission: submission.clone(),
            },
            requests: vec![REVIEWER_REQUEST.into(), "保留退出 7".into()],
        }]
    );
    assert_eq!(roles.worker, [None]);
    assert!(roles.planner.is_empty());
    let saved = run.checkpoint();
    assert_eq!(saved.phase, RunPhase::Review);
    assert_eq!(saved.receipts["FIRST"], submission);
    assert_eq!(saved.accepted, before.accepted);
    assert_eq!(saved.budget, before.budget);
}

#[test]
fn missing_assignment_requires_a_replan_and_delivers_the_original_requests() {
    let run = Run::new(false);
    let mut roles = Roles::default();
    let before = run.disk_state();
    for action in ["retry_worker", "retry_reviewer"] {
        assert!(run
            .recover(FailedStage::Review, &run.report(action, &[]))
            .is_err());
        assert_eq!(run.disk_state(), before);
    }

    roles.deliver(
        run.recover(FailedStage::Review, &run.report("replan", &[PLAN_REQUEST]))
            .unwrap(),
    );
    assert_eq!(
        roles.planner,
        [RecoveryRoute {
            binding: run.binding.clone(),
            target: RecoveryTarget::Planner,
            requests: vec![PLAN_REQUEST.into()],
        }]
    );
    assert!(roles.worker.is_empty() && roles.reviewer.is_empty());
    assert_eq!(run.checkpoint().phase, RunPhase::Plan);
}

#[test]
fn failed_planning_and_coverage_cannot_retry_either_role_with_an_old_submission() {
    for stage in [FailedStage::Plan, FailedStage::Coverage] {
        let run = Run::new(true);
        let mut roles = Roles::default();
        let submission = roles.submit_original(&run);
        run.enter_recovery();
        let before = run.disk_state();
        for action in ["retry_worker", "retry_reviewer"] {
            assert!(matches!(
                run.recover(stage, &run.report(action, &[PLAN_REQUEST])),
                Err(RouteError::Protocol(ProtocolError::InvalidFormat(reason)))
                    if reason.contains("replan")
            ));
            assert_eq!(run.disk_state(), before);
        }

        roles.deliver(
            run.recover(stage, &run.report("replan", &[PLAN_REQUEST]))
                .unwrap(),
        );
        assert_eq!(roles.planner.len(), 1);
        assert_eq!(roles.planner[0].requests, [PLAN_REQUEST]);
        assert_eq!(roles.worker, [None]);
        assert!(roles.reviewer.is_empty());
        let saved = run.checkpoint();
        assert_eq!(saved.phase, RunPhase::Plan);
        assert_eq!(saved.receipts["FIRST"], submission);
    }
}

#[test]
fn retry_reviewer_requires_a_current_valid_worker_submission_and_referee_binding() {
    let run = Run::new(true);
    let submission = Roles::default().submit_original(&run);
    run.enter_recovery();
    let report = run.report("retry_reviewer", &[]);
    for field in ["task_id", "candidate_id", "input_revision"] {
        let mut invalid = report.clone();
        invalid[field] = json!("stale");
        let before = run.disk_state();
        assert!(matches!(
            run.recover(FailedStage::Review, &invalid),
            Err(RouteError::Protocol(ProtocolError::BindingMismatch))
        ));
        assert_eq!(run.disk_state(), before);
    }
    for (field, value) in [
        ("action", json!("wait")),
        ("task_id", json!("OLD")),
        ("candidate_id", json!("old-candidate")),
        ("input_revision", json!("old-revision")),
        ("execution_results", Value::Null),
    ] {
        let mut state = run.checkpoint();
        let mut invalid = submission.clone();
        invalid[field] = value;
        state.receipts.insert("FIRST".into(), invalid);
        save_run(&run.directory, &state).unwrap();
        let before = run.disk_state();
        assert!(matches!(
            run.recover(FailedStage::Review, &report),
            Err(RouteError::NoBoundSubmission)
        ));
        assert_eq!(run.disk_state(), before);
    }
}

#[test]
fn failed_worker_retry_cannot_reuse_the_previous_round_submission() {
    let run = Run::new(true);
    let mut roles = Roles::default();
    let submission = roles.submit_original(&run);
    run.enter_recovery();

    roles.deliver(
        run.recover(
            FailedStage::Review,
            &run.report("retry_worker", &[WORKER_REQUEST]),
        )
        .unwrap(),
    );
    assert_eq!(run.checkpoint().phase, RunPhase::Execute);
    assert_eq!(roles.worker.len(), 2);

    run.enter_recovery();
    let before = run.disk_state();
    match run.recover(
        FailedStage::Execute,
        &run.report("retry_reviewer", &[REVIEWER_REQUEST]),
    ) {
        Err(RouteError::NoBoundSubmission) => {}
        Ok(route) => roles.deliver(route),
        Err(error) => panic!("unexpected error: {error}"),
    }
    assert!(
        roles.reviewer.is_empty(),
        "old submission reached the Reviewer"
    );
    assert_eq!(run.disk_state(), before);
    let recovered = run.checkpoint();
    assert_eq!(recovered.phase, RunPhase::Recover);
    assert_eq!(recovered.receipts["FIRST"], submission);

    roles.deliver(
        run.recover(FailedStage::Execute, &run.report("replan", &[PLAN_REQUEST]))
            .unwrap(),
    );
    assert_eq!(run.checkpoint().phase, RunPhase::Plan);
    assert_eq!(run.checkpoint().receipts["FIRST"], submission);
    assert_eq!(roles.planner[0].requests, [PLAN_REQUEST]);
    assert_eq!(roles.worker.len(), 2);
    assert!(roles.reviewer.is_empty());
}

#[test]
fn explicit_wait_preserves_the_condition_and_the_original_decision() {
    let run = Run::new(false);
    let mut decision = run.report("wait", &["核对外部服务状态"]);
    let condition = "  外部数据库开放测试连接后继续  ";
    decision["wait_condition"] = json!(condition);
    let route = run.recover(FailedStage::Execute, &decision).unwrap();
    assert_eq!(
        route.target,
        RecoveryTarget::Wait {
            condition: condition.into()
        }
    );
    assert_eq!(route.requests, ["核对外部服务状态"]);
    let saved = run.checkpoint();
    assert_eq!(saved.phase, RunPhase::Waiting);
    assert_eq!(saved.receipts["/recovery/referee"], decision);
}
