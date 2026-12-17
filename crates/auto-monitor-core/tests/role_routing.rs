use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use auto_monitor_core::{
    protocol::ProtocolError,
    run_checkpoint::{
        create_run, open_run, RunBinding, RunBudget, RunCheckpoint, RunPhase, RunTask,
        CHECKPOINT_FILE, ROUTING_FILE,
    },
    supervisor::{route_report, ReportRole, ReportRoute, RouteError},
};
use serde_json::{json, Value};

fn binding() -> RunBinding {
    RunBinding {
        run_id: "local-run".into(),
        candidate_id: "candidate-A".into(),
        input_revision: "revision-A".into(),
    }
}

#[test]
fn accepted_assignment_hands_remaining_plan_to_coverage_in_one_saved_transition() {
    let (directory, binding) = fixture();
    let mut state = open_run(directory.path(), &binding).unwrap();
    state.tasks.push(RunTask {
        id: "FINAL".into(),
        depends_on: vec!["FIRST".into()],
        contract: serde_json::from_value(json!({"kind":"verification"})).unwrap(),
    });
    state.budget.used.insert("calls".into(), json!(62));
    auto_monitor_core::run_checkpoint::save_run(directory.path(), &state).unwrap();
    route_report(directory.path(), &binding, ReportRole::Worker,
        &report("submit", "保留原候选").to_string()).unwrap();
    let mut accepted = report("accept", "准备文档通过，续审剩余计划");
    accepted["after_accept"] = json!("coverage");
    route_report(directory.path(), &binding, ReportRole::Reviewer, &accepted.to_string()).unwrap();
    let after = open_run(directory.path(), &binding).unwrap();
    assert_eq!(after.phase, RunPhase::Coverage);
    assert_eq!(after.accepted, ["FIRST"]);
    assert_eq!(after.budget, state.budget);
    assert_eq!(after.binding, binding);
    assert_eq!(after.tasks, state.tasks);
    assert_eq!(after.receipts["/planning/proposal"]["plan"], json!([state.tasks[1]]));
    assert_eq!(after.receipts["/planning/after-accept"]["task_id"], "FIRST");
    assert_eq!(after.receipts["/review/FIRST"], accepted);
    assert!(route_report(directory.path(), &binding, ReportRole::Reviewer, &accepted.to_string()).is_err());
    assert_eq!(open_run(directory.path(), &binding).unwrap(), after, "恢复后不能重复接收");
    let mut revision = report("revise", "补齐后续检查映射");
    revision["task_id"] = json!("");
    revision["candidate_id"] = json!("");
    revision["requests"] = json!(["仅修订剩余FINAL派单，保留FIRST接收"]);
    let modules = Default::default();
    auto_monitor_core::supervisor::route_coverage(directory.path(), &binding,
        auto_monitor_core::supervisor::PlanningRole::CoverageReviewer {proposal: &after.receipts["/planning/proposal"]},
        &revision.to_string(), &auto_monitor_core::supervisor::CoverageCriteria {modules: &modules, requirement_criteria: &[]}).unwrap();
    let revised = open_run(directory.path(), &binding).unwrap();
    assert_eq!(revised.phase, RunPhase::Plan);
    assert_eq!(revised.accepted, after.accepted);
    assert_eq!(revised.budget, after.budget);
}

#[test]
fn coverage_handoff_refuses_empty_remaining_plan_without_changing_acceptance() {
    let (directory, binding) = fixture();
    route_report(directory.path(), &binding, ReportRole::Worker,
        &report("submit", "候选已保存").to_string()).unwrap();
    let before = open_run(directory.path(), &binding).unwrap();
    let mut accepted = report("accept", "没有后续派单");
    accepted["after_accept"] = json!("coverage");
    assert!(route_report(directory.path(), &binding, ReportRole::Reviewer, &accepted.to_string()).is_err());
    assert_eq!(open_run(directory.path(), &binding).unwrap(), before);
}

fn report(action: &str, summary: &str) -> Value {
    json!({
        "version": 1, "action": action, "summary": summary,
        "task_id": "FIRST", "candidate_id": "candidate-A", "input_revision": "revision-A",
        "wait_condition": "", "requests": [], "evidence": [], "blockers": [],
        "module_ids": [], "retired_task_ids": [], "plan": [], "modules": [],
        "execution_results": [], "issue_resolutions": []
    })
}

struct RunDir(PathBuf);

impl RunDir {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture() -> (RunDir, RunBinding) {
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("role-routing-{}-{sequence}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let directory = RunDir(path);
    let binding = binding();
    create_run(
        directory.path(),
        &RunCheckpoint {
            binding: binding.clone(),
            phase: RunPhase::Execute,
            tasks: vec![RunTask {
                id: "FIRST".into(),
                depends_on: vec![],
                contract: Default::default(),
            }],
            accepted: vec![],
            budget: RunBudget {
                authorized: Default::default(),
                used: Default::default(),
            },
            receipts: Default::default(),
        },
    )
    .unwrap();
    (directory, binding)
}

#[test]
#[ignore = "subprocess launched by the Worker fixture"]
fn worker_check_child() {
    std::process::exit(7);
}

fn worker_fixture(check_calls: &Cell<u32>) -> Value {
    let executable = std::env::current_exe().unwrap();
    let args = ["--ignored", "--exact", "worker_check_child"];
    check_calls.set(check_calls.get() + 1);
    let output = Command::new(&executable).args(args).output().unwrap();
    assert_eq!(output.status.code(), Some(7));
    let mut submission = report("submit", "Worker 提交原始执行结果");
    submission["execution_results"] = json!([
        {"check_id": "out-of-scope", "command": format!("{executable:?} {}", args.join(" ")),
         "exit_code": output.status.code(), "status": "failed",
         "stdout": String::from_utf8(output.stdout).unwrap(),
         "stderr": String::from_utf8(output.stderr).unwrap(), "artifacts": []},
        {"check_id": "missing", "command": "missing-local-tool", "exit_code": null,
         "status": "blocked", "stdout": "", "stderr": "missing tool", "artifacts": []},
        {"check_id": "not-run", "command": "not-invoked", "exit_code": null,
         "status": "blocked", "stdout": "", "stderr": "not executed", "artifacts": []}
    ]);
    submission
}

fn reviewer_fixture(input: &Value, expected: &Value, decision: Value) -> Value {
    assert_eq!(input["execution_results"], expected["execution_results"]);
    assert_eq!(input, expected);
    decision
}

#[test]
fn watcher_forwards_worker_results_and_rejection_leaves_no_acceptance() {
    let (directory, binding) = fixture();
    let path = directory.path();
    let check_calls = Cell::new(0);
    let submission = worker_fixture(&check_calls);
    let ReportRoute::Review(input) =
        route_report(path, &binding, ReportRole::Worker, &submission.to_string()).unwrap()
    else {
        panic!("Worker submit did not request independent review");
    };
    let pending = open_run(path, &binding).unwrap();
    assert_eq!(pending.phase, RunPhase::Review);
    assert!(pending.accepted.is_empty());
    assert_eq!(pending.receipts["FIRST"], submission);

    let mut rejection = report("revise", "需要补证");
    rejection["requests"] = json!(["提供当前验收项的原件"]);
    let rejection = reviewer_fixture(input.value(), &submission, rejection);
    let ReportRoute::Transition { phase, report } =
        route_report(path, &binding, ReportRole::Reviewer, &rejection.to_string()).unwrap()
    else {
        panic!("expected a Reviewer transition");
    };
    assert_eq!(phase, RunPhase::Execute);
    assert_eq!(report.value(), &rejection);
    let rejected = open_run(path, &binding).unwrap();
    assert!(rejected.accepted.is_empty());
    assert_eq!(rejected.receipts["FIRST"], submission);
    assert_eq!(check_calls.get(), 1);
}

#[test]
fn only_a_bound_independent_acceptance_advances_after_a_failed_check() {
    let (directory, binding) = fixture();
    let path = directory.path();
    let check_calls = Cell::new(0);
    let submission = worker_fixture(&check_calls);
    let acceptance = report("accept", "Reviewer 核实退出 7 的检查超出当前验收范围");
    assert!(matches!(
        route_report(
            path,
            &binding,
            ReportRole::Reviewer,
            &acceptance.to_string()
        ),
        Err(RouteError::UnexpectedPhase { .. })
    ));
    assert!(matches!(
        route_report(path, &binding, ReportRole::Worker, &acceptance.to_string()),
        Err(RouteError::Protocol(ProtocolError::InvalidAction))
    ));
    let ReportRoute::Review(input) =
        route_report(path, &binding, ReportRole::Worker, &submission.to_string()).unwrap()
    else {
        panic!("Worker submit did not request independent review");
    };
    let pending = open_run(path, &binding).unwrap();
    assert!(pending.accepted.is_empty());
    let acceptance = reviewer_fixture(input.value(), &submission, acceptance);
    let state_bytes = fs::read(path.join(CHECKPOINT_FILE)).unwrap();
    let route_bytes = fs::read(path.join(ROUTING_FILE)).unwrap();
    for field in ["task_id", "candidate_id", "input_revision"] {
        let mut wrong = acceptance.clone();
        wrong[field] = json!("unbound");
        assert!(matches!(
            route_report(path, &binding, ReportRole::Reviewer, &wrong.to_string()),
            Err(RouteError::Protocol(ProtocolError::BindingMismatch))
        ));
        assert_eq!(open_run(path, &binding).unwrap(), pending);
        assert_eq!(fs::read(path.join(CHECKPOINT_FILE)).unwrap(), state_bytes);
        assert_eq!(fs::read(path.join(ROUTING_FILE)).unwrap(), route_bytes);
    }

    let ReportRoute::Transition { phase, report } = route_report(
        path,
        &binding,
        ReportRole::Reviewer,
        &acceptance.to_string(),
    )
    .unwrap() else {
        panic!("expected a Reviewer transition");
    };
    assert_eq!(phase, RunPhase::Done);
    assert_eq!(report.value(), &acceptance);
    let accepted = open_run(path, &binding).unwrap();
    assert_eq!(accepted.phase, RunPhase::Done);
    assert_eq!(accepted.accepted, ["FIRST"]);
    assert_eq!(accepted.receipts["FIRST"], submission);
    assert_eq!(
        accepted.receipts["FIRST"]["execution_results"][0]["exit_code"],
        7
    );
    assert_eq!(check_calls.get(), 1);
}

#[test]
fn structured_worker_replan_requires_referee_without_rewriting_spec_or_budget() {
    let (directory, binding) = fixture();
    let mut state = open_run(directory.path(), &binding).unwrap();
    state.tasks[0].contract.insert("criterion_ids".into(), json!(["main:1"]));
    state.receipts.insert("/contract/spec".into(), json!({"version":"frozen-v1","input_revision":binding.input_revision,"requirements":[
        {"id":"R1","criterion_id":"main:1","requirement":"准备与实施分阶段","acceptance":"保留最终完整验收","check_ids":["app"]}]}));
    let frozen = state.receipts["/contract/spec"].clone();
    auto_monitor_core::run_checkpoint::save_run(directory.path(), &state).unwrap();
    let mut replan = report("replan", "准备派单无权实现 App，交 Reviewer 调整后续阶段");
    replan["spec_version"]=json!("frozen-v1");replan["requests"]=json!(["仅调整阶段检查，保留最终 App 验收"]);
    let routed=route_report(directory.path(), &binding, ReportRole::Worker, &replan.to_string()).unwrap();
    assert!(matches!(routed, ReportRoute::Transition { phase:RunPhase::Recover, .. }));
    let after=open_run(directory.path(), &binding).unwrap();
    assert_eq!(after.receipts["/execution/replan"], replan);assert_eq!(after.receipts["/contract/spec"], frozen);
    assert_eq!(after.receipts["/recovery/worker-replan"], replan);
    assert_eq!(after.accepted, state.accepted);assert_eq!(after.budget, state.budget);assert_eq!(after.tasks, state.tasks);
}
