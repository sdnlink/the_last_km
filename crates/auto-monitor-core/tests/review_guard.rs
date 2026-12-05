use auto_monitor_core::{
    review_guard::{
        observe_rejection, pending_arbitration, rejection_count, Arbitration, ArbitrationReason,
        Rejection, RejectionStage,
    },
    run_checkpoint::{create_run, open_run, RunBinding, RunCheckpoint, RunPhase, RunTask},
    supervisor::{
        advance_coverage, planning_context, route_coverage, route_coverage_recovery,
        CoverageCriteria, CoverageRoles, CoverageRoute, PlanningContext, PlanningRole, RouteError,
    },
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

static SEQUENCE: AtomicUsize = AtomicUsize::new(0);

struct Run {
    directory: PathBuf,
    binding: RunBinding,
}

impl Run {
    fn new(phase: RunPhase) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "review-guard-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        let binding = RunBinding {
            run_id: "test-run".into(),
            candidate_id: if phase == RunPhase::Plan {
                "".into()
            } else {
                "candidate-A".into()
            },
            input_revision: "input-A".into(),
        };
        let state = serde_json::from_value(json!({
            "binding": binding, "phase": phase,
            "budget": {"authorized": {}, "used": {}},
            "tasks": [], "accepted": [], "receipts": {}
        }))
        .unwrap();
        create_run(&directory, &state).unwrap();
        Self { directory, binding }
    }

    fn reopen(&self) -> RunCheckpoint {
        open_run(&self.directory, &self.binding).unwrap()
    }

    fn route(&self, role: PlanningRole<'_>, message: &Value) -> Result<CoverageRoute, RouteError> {
        route_coverage(
            &self.directory,
            &self.binding,
            role,
            &message.to_string(),
            &CoverageCriteria {
                modules: &BTreeMap::from([("core", &["core:1"][..])]),
                requirement_criteria: &["req:1:1"],
            },
        )
    }

    fn recover(
        &self,
        message: &Value,
    ) -> Result<auto_monitor_core::recovery::RecoveryRoute, RouteError> {
        route_coverage_recovery(&self.directory, &self.binding, &message.to_string())
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn rejection(stage: RejectionStage, candidate: &str, message: &str) -> Rejection {
    Rejection {
        stage,
        candidate_id: candidate.into(),
        summary: "独立审查退回".into(),
        requests: vec![message.into()],
    }
}

#[test]
fn third_identical_feedback_requests_one_arbitration_across_reopens() {
    let run = Run::new(RunPhase::Review);
    let feedback = rejection(RejectionStage::Review, "candidate-A", "保留原始退出码");
    for round in 1..=3 {
        let arbitration =
            observe_rejection(&run.directory, &run.binding, "A", feedback.clone()).unwrap();
        let reopened = run.reopen();
        let count = rejection_count(&reopened, "A", RejectionStage::Review).unwrap();
        assert_eq!(count.total, round);
        assert_eq!(count.identical as u64, round);
        if round < 3 {
            assert!(arbitration.is_none());
            assert_eq!(reopened.phase, RunPhase::Review);
        } else {
            let arbitration = arbitration.unwrap();
            assert_eq!(arbitration.reason, ArbitrationReason::IdenticalFeedback);
            assert_eq!(arbitration.count.history, vec![feedback.clone(); 3]);
            assert_eq!(arbitration.task_id, "A");
            assert_eq!(reopened.phase, RunPhase::Recover);
            assert_eq!(pending_arbitration(&reopened).unwrap(), Some(arbitration));
        }
    }
    let before = run.reopen();
    assert!(matches!(
        observe_rejection(&run.directory, &run.binding, "A", feedback),
        Err(RouteError::ArbitrationInProgress)
    ));
    assert_eq!(run.reopen(), before);
}

#[test]
fn eleventh_distinct_rejection_preserves_order_and_isolates_task_and_stage() {
    let run = Run::new(RunPhase::Review);
    for (task, stage) in [
        ("B", RejectionStage::Review),
        ("A", RejectionStage::MergeReview),
    ] {
        assert!(observe_rejection(
            &run.directory,
            &run.binding,
            task,
            rejection(stage, "merge-candidate", "独立计数")
        )
        .unwrap()
        .is_none());
    }
    let expected: Vec<_> = (0..11)
        .map(|i| {
            rejection(
                RejectionStage::Review,
                &format!("candidate-{i}"),
                &format!("反馈 {i}"),
            )
        })
        .collect();
    for (index, item) in expected.iter().enumerate() {
        let triggered = observe_rejection(&run.directory, &run.binding, "A", item.clone()).unwrap();
        let reopened = run.reopen();
        let counts = rejection_count(&reopened, "A", RejectionStage::Review).unwrap();
        assert_eq!(counts.history, expected[..=index]);
        assert_eq!(counts.since_arbitration, index + 1);
        assert_eq!(counts.identical, 1);
        if index == 10 {
            let arbitration = triggered.unwrap();
            assert_eq!(arbitration.reason, ArbitrationReason::RejectionLimit);
            assert_eq!(arbitration.count.total, 11);
            assert_eq!(arbitration.count.history, expected);
            assert_eq!(pending_arbitration(&reopened).unwrap(), Some(arbitration));
        } else {
            assert!(triggered.is_none());
            assert!(pending_arbitration(&reopened).unwrap().is_none());
        }
    }
    let reopened = run.reopen();
    assert_eq!(
        rejection_count(&reopened, "B", RejectionStage::Review)
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        rejection_count(&reopened, "A", RejectionStage::MergeReview)
            .unwrap()
            .total,
        1
    );
}

fn message(action: &str, summary: &str, requests: &[&str], plan: Value) -> Value {
    json!({
        "version":1, "action":action, "summary":summary, "task_id":"", "candidate_id":"",
        "input_revision":"input-A", "wait_condition":"", "requests":requests, "evidence":[],
        "blockers":[], "module_ids":[], "retired_task_ids":[], "modules":[], "plan":plan,
        "execution_results":[], "issue_resolutions":[]
    })
}

fn proposal_contracts() -> Value {
    let build = json!({
        "id":"IMPLEMENT", "module_id":"core", "file":"src/lib.rs", "symbol":"save",
        "objective":"Save snapshots", "inputs":"original bytes", "outputs":"saved snapshot",
        "boundaries":["Use an isolated directory."],
        "verification":["Given a snapshot | When saving | Then the file equals the original bytes"],
        "depends_on":[], "delivery_scope":"function", "criterion_ids":["core:1"],
        "check_ids":["local"], "test_files":["tests/save.rs"], "edit_files":["src/lib.rs"],
        "dispatch_requirements":{"workspace":"project_worktree","tests":[]},
        "publication_check_ids":[], "review_test":null
    });
    let verify = json!({
        "kind":"verification", "id":"VERIFY", "module_id":"core", "file":"src/lib.rs", "symbol":"load",
        "objective":"Verify saved snapshots", "inputs":"saved bytes", "outputs":"observed bytes",
        "boundaries":["Use an isolated directory."],
        "verification":["Given the saved file | When loading | Then its ID equals the original ID"],
        "depends_on":["IMPLEMENT"], "delivery_scope":"requirement",
        "criterion_ids":["core:1","req:1:1"], "check_ids":["local"], "test_files":[],
        "edit_files":[], "publication_check_ids":[], "dispatch_requirements":null,
        "review_test":null, "publication_source_task":null
    });
    json!([verify, build])
}

#[derive(Default)]
struct ReportFixture {
    replies: std::collections::VecDeque<Value>,
    calls: Vec<Value>,
}

impl ReportFixture {
    fn invoke(&mut self, input: Value) -> String {
        self.calls.push(input);
        self.replies
            .pop_front()
            .expect("unexpected role invocation")
            .to_string()
    }
}

#[derive(Default)]
struct WorkerFixture {
    calls: Vec<(RunBinding, RunTask)>,
}

impl WorkerFixture {
    fn invoke(&mut self, binding: &RunBinding, task: &RunTask) {
        self.calls.push((binding.clone(), task.clone()));
    }
}

#[derive(Default)]
struct Roles {
    planner: ReportFixture,
    coverage: ReportFixture,
    referee: ReportFixture,
    worker: WorkerFixture,
}

impl CoverageRoles for Roles {
    fn plan(&mut self, context: PlanningContext<'_>) -> Result<String, RouteError> {
        Ok(self.planner.invoke(json!({
            "feedback": context.feedback,
            "recovery_requests": context.recovery_requests.unwrap_or_default(),
        })))
    }

    fn review_coverage(&mut self, proposal: &Value) -> Result<String, RouteError> {
        Ok(self.coverage.invoke(proposal.clone()))
    }

    fn arbitrate(&mut self, input: &Arbitration) -> Result<String, RouteError> {
        Ok(self.referee.invoke(serde_json::to_value(input).unwrap()))
    }

    fn execute(&mut self, binding: &RunBinding, task: &RunTask) -> Result<(), RouteError> {
        self.worker.invoke(binding, task);
        Ok(())
    }
}

#[test]
fn planning_and_coverage_ping_pong_arbitrates_before_any_worker_dispatch() {
    let run = Run::new(RunPhase::Plan);
    let mut roles = Roles::default();
    let contracts = proposal_contracts();
    let mut expected_history = Vec::new();
    for round in 1..=11 {
        roles
            .planner
            .replies
            .push_back(message("dispatch", "准备派单", &[], contracts.clone()));
        let summary = format!("第 {round} 轮覆盖审查");
        let request = format!("补齐范围 {round}\n保留原文");
        roles
            .coverage
            .replies
            .push_back(message("revise", &summary, &[&request], json!([])));
        expected_history.push(Rejection {
            stage: RejectionStage::Coverage,
            candidate_id: String::new(),
            summary,
            requests: vec![request],
        });
    }
    let requests = ["  Reviewer 只补缺失边界。\n保留草案。  ", "交独立覆盖审查"];
    let decision = message("replan", "回到规划", &requests, json!([]));
    roles.referee.replies.push_back(decision.clone());
    let mut revised = contracts;
    revised[1]["objective"] = json!("Save snapshots and preserve supplied bytes");
    roles
        .planner
        .replies
        .push_back(message("dispatch", "准备修订派单", &[], revised.clone()));
    roles
        .coverage
        .replies
        .push_back(message("accept", "独立批准", &[], json!([])));

    let advance = |roles: &mut Roles| {
        advance_coverage(
            &run.directory,
            &run.binding,
            &CoverageCriteria {
                modules: &BTreeMap::from([("core", &["core:1"][..])]),
                requirement_criteria: &["req:1:1"],
            },
            roles,
            None, // Ordinary optional Referee recovery is disabled.
        )
        .unwrap()
    };

    for round in 1..=11 {
        assert_eq!(advance(&mut roles), RunPhase::Coverage);
        assert!(roles.worker.calls.is_empty());
        let next = if round == 11 {
            RunPhase::Recover
        } else {
            RunPhase::Plan
        };
        assert_eq!(advance(&mut roles), next);
        assert!(roles.worker.calls.is_empty());
        assert!(roles.referee.calls.is_empty());
        let reopened = run.reopen();
        let feedback = &expected_history[round - 1];
        assert_eq!(
            planning_context(&reopened).feedback,
            Some(&message(
                "revise",
                &feedback.summary,
                &[&feedback.requests[0]],
                json!([])
            ))
        );
        let pending = pending_arbitration(&reopened).unwrap();
        if round < 11 {
            assert!(pending.is_none());
        } else {
            assert_eq!(pending.unwrap().count.history, expected_history);
        }
    }

    let proposal = &roles.coverage.calls[10];
    assert!(run
        .route(
            PlanningRole::CoverageReviewer { proposal },
            &message("accept", "批准", &[], json!([]))
        )
        .is_err());
    let invalid = message("retry_worker", "错误路由", &["运行 Worker"], json!([]));
    assert!(run.recover(&invalid).is_err());
    let no_instructions = message("replan", "空恢复指令", &[], json!([]));
    assert!(run.recover(&no_instructions).is_err());

    assert_eq!(advance(&mut roles), RunPhase::Plan);
    assert_eq!(roles.referee.calls.len(), 1);
    let referee_input = &roles.referee.calls[0];
    assert_eq!(referee_input["count"]["history"], json!(expected_history));
    assert_eq!(referee_input["count"]["total"], 11);
    assert_eq!(referee_input["count"]["since_arbitration"], 11);
    assert_eq!(referee_input["reason"], "rejection_limit");
    assert_eq!(referee_input["binding"], json!(run.binding));
    assert!(run.recover(&decision).is_err());
    assert!(roles.worker.calls.is_empty());
    assert_eq!(roles.planner.calls.len(), 11);
    assert!(roles
        .planner
        .calls
        .iter()
        .all(|input| input["recovery_requests"] == json!([])));

    assert_eq!(advance(&mut roles), RunPhase::Coverage);
    assert_eq!(roles.planner.calls.len(), 12);
    assert_eq!(
        roles.planner.calls[11]["recovery_requests"],
        json!(requests)
    );
    let reopened = run.reopen();
    let count = rejection_count(&reopened, "", RejectionStage::Coverage).unwrap();
    assert_eq!(
        (count.total, count.since_arbitration, count.arbitrations),
        (11, 0, 1)
    );
    assert!(roles.worker.calls.is_empty());

    assert_eq!(advance(&mut roles), RunPhase::Execute);
    assert_eq!(roles.coverage.calls.len(), 12);
    let approved = &roles.coverage.calls[11]["plan"];
    assert_eq!(*approved, json!([revised[1], revised[0]]));
    assert_eq!(roles.worker.calls.len(), 1);
    let (binding, dispatched) = &roles.worker.calls[0];
    assert_eq!(binding, &run.binding);
    assert_eq!(serde_json::to_value(dispatched).unwrap(), approved[0]);
    assert_eq!(serde_json::to_value(dispatched).unwrap(), revised[1]);
    let reopened = run.reopen();
    assert_eq!(reopened.phase, RunPhase::Execute);
    assert_eq!(reopened.next_pending(), Some(dispatched));
    assert_eq!(
        rejection_count(&reopened, "", RejectionStage::Coverage)
            .unwrap()
            .total,
        0
    );
    assert_eq!(advance(&mut roles), RunPhase::Execute);
    assert_eq!(roles.worker.calls.len(), 1);
    assert_eq!(roles.referee.calls.len(), 1);
    for role in [&roles.planner, &roles.coverage, &roles.referee] {
        assert!(role.replies.is_empty());
    }
    if let Some(path) = std::env::var_os("S09_ROLE_OBSERVATIONS") {
        let observations = json!({
            "optional_referee_enabled": false,
            "planner_inputs": roles.planner.calls,
            "coverage_inputs": roles.coverage.calls,
            "referee_inputs": roles.referee.calls,
            "worker_inputs": roles.worker.calls,
        });
        fs::write(path, serde_json::to_vec_pretty(&observations).unwrap()).unwrap();
    }
}
