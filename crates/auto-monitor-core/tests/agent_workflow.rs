#![cfg(target_os = "linux")]

use auto_monitor_core::{
    agent_workflow,
    console_session::{CreateTask, Session},
    run_checkpoint::{open_run, save_run, RunPhase},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}
fn setup() -> (Fixture, PathBuf, Value) {
    let root = std::env::temp_dir().join(format!(
        "native-agent-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-b", "main"]);
    git(&project, &["config", "user.name", "测试"]);
    git(&project, &["config", "user.email", "test@localhost"]);
    fs::write(project.join("README.md"), "original\n").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "初始化测试项目"]);
    let role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","args":["--ignored","--exact","role_child","--nocapture","--quiet","--","{context}","{report}"]});
    let input = json!({"name":"完整原生开发闭环","agent":{"task_type":"documentation","requirement":"交付 app.txt 内容 delivered 并实测后发布","cwd":project,"worker":role,"reviewer":role,"referee":role,"max_agent_calls":30,"auto_merge":true}});
    (Fixture(root.clone()), project, input)
}

#[test]
fn exhausted_assignment_session_replans_without_renewing_attempts() {
    let (fixture, _, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let mut state = agent_workflow::read(&run).unwrap();
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    checkpoint.phase = RunPhase::Execute;
    checkpoint.tasks = vec![serde_json::from_value(contract("BUILD", false)).unwrap()];
    checkpoint.receipts.insert("/contract/required".into(), json!(true));
    checkpoint.receipts.insert("/managed/task/BUILD".into(), json!({"attempts":4,"rulings":2}));
    checkpoint.receipts.insert("/managed/escalated".into(), json!({
        "input_revision":state.binding.input_revision,"phase":"execute",
        "task_id":"BUILD","reason":"当前派单的实施尝试已达到上限"}));
    state.last_error = "当前派单的实施尝试已达到上限".into();
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let progress = agent_workflow::progress(&run).unwrap();
    assert!(progress["recovery_replan_revision"].is_string());
    session.task_operation(id, "replan-recovery", json!({
        "revision":progress["recovery_replan_revision"],"request":"核对可执行前置条件后重新规划，保留已用次数"})).unwrap();
    let saved = agent_workflow::read(&run).unwrap();
    let updated = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
    assert_eq!(updated.phase, RunPhase::Plan);
    assert_eq!(saved.calls, state.calls);
    assert_eq!(saved.binding, state.binding);
    assert_eq!(updated.budget, checkpoint.budget);
    assert_eq!(updated.receipts["/managed/task/BUILD"], checkpoint.receipts["/managed/task/BUILD"]);
    assert!(run.join("report-corrections").is_dir());
    assert!(!run.join("turns/000002").exists());
}

#[test]
fn unmanaged_referee_escalates_through_native_session_and_human_replan_preserves_history() {
    let (fixture, _, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(20);
    input["agent"]["requirement"] = json!("unmanaged-human-escalation");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let mut stopped = agent_workflow::read(&run).unwrap();
    let mut recovery = open_run(&stopped.checkpoint_directory, &stopped.binding).unwrap();
    recovery.phase = RunPhase::Recover;
    recovery.receipts.insert("/managed/replans".into(), json!(1));
    stopped.failed_stage = Some(RunPhase::Execute);
    stopped.last_error = "已达到自动重规划上限，等待人工裁决".into();
    save_run(&stopped.checkpoint_directory, &recovery).unwrap();
    fs::write(run.join("workflow.json"), serde_json::to_vec(&stopped).unwrap()).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let state = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(checkpoint.phase, RunPhase::Waiting, "{}", state.last_error);
    assert!(!state.config.managed_plan);
    assert!(state.last_error.contains("人工"));
    assert!(checkpoint.receipts.contains_key("/recovery/human-source"));
    let revision = agent_workflow::progress(&run).unwrap()["recovery_replan_revision"].clone();
    assert!(revision.is_string());
    assert!(session.start_task(id, |_| {}).unwrap_err().contains("人工裁决"));
    assert_eq!(agent_workflow::read(&run).unwrap().calls, state.calls, "等待人工不再调用Referee");
    let request = json!({"revision":revision,"request":"按原候选核对门禁与可写派单，保留原有次数及失败"});
    session.task_operation(id, "replan-recovery", request.clone()).unwrap();
    let saved = agent_workflow::read(&run).unwrap();
    let updated = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
    assert_eq!(updated.phase, RunPhase::Plan);
    assert_eq!(saved.binding, state.binding);
    assert_eq!(saved.calls, state.calls);
    assert_eq!(updated.budget, checkpoint.budget);
    assert_eq!(updated.tasks, checkpoint.tasks);
    assert_eq!(updated.accepted, checkpoint.accepted);
    assert_eq!(updated.receipts["/managed/replans"], 1);
    assert_eq!(updated.receipts["/recovery/human-source"], checkpoint.receipts["/recovery/human-source"]);
    assert!(session.task_operation(id, "replan-recovery", request).is_err());
}

#[test]
fn exhausted_assignment_can_authorize_one_attempt_through_session_without_resetting_history() {
    let (fixture, _, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let mut state = agent_workflow::read(&run).unwrap();
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    checkpoint.phase = RunPhase::Execute;
    checkpoint.tasks = vec![serde_json::from_value(contract("BUILD", false)).unwrap()];
    checkpoint.receipts.insert("/worker/input-tree".into(), json!("saved-candidate"));
    checkpoint.receipts.insert("/contract/required".into(), json!(true));
    checkpoint.receipts.insert("/managed/task/BUILD".into(), json!({"attempts":4,"rulings":2}));
    checkpoint.receipts.insert("/managed/escalated".into(), json!({
        "input_revision":state.binding.input_revision,"phase":"execute",
        "task_id":"BUILD","reason":"当前派单的实施尝试已达到上限"}));
    state.last_error = "当前派单的实施尝试已达到上限".into();
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let status = session.task_operation(id, "recovery-status", json!({})).unwrap();
    assert_eq!(status["can_grant"], true);
    let request = json!({"id":"environment-restored","revision":status["revision"],"reason":"独立环境恢复后续接一次"});
    let receipt = session.task_operation(id, "grant-attempt", request.clone()).unwrap();
    assert_eq!(receipt["through_attempt"], 5);
    assert_eq!(session.task_operation(id, "grant-attempt", request).unwrap(), receipt);
    let saved = agent_workflow::read(&run).unwrap();
    let updated = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
    assert_eq!(saved.calls, state.calls);
    assert_eq!(saved.last_error, state.last_error);
    assert_eq!(updated.budget, checkpoint.budget);
    assert_eq!(updated.receipts["/managed/task/BUILD"], checkpoint.receipts["/managed/task/BUILD"]);
    assert!(updated.receipts.get("/managed/escalated").is_none());
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let stopped = agent_workflow::read(&run).unwrap();
    assert_eq!(stopped.calls, 1, "总预算仍然限制模型调用");
    assert!(!run.join("turns/000002").exists());
    let blocked = session.task_operation(id, "recovery-status", json!({})).unwrap();
    assert!(blocked["pending_grant"].is_object(), "{blocked}");
    session.task_operation(id, "budget", json!({"max_agent_calls":2})).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let executed = agent_workflow::read(&run).unwrap();
    let after = open_run(&executed.checkpoint_directory, &executed.binding).unwrap();
    assert_eq!(executed.calls, 2, "{}", executed.last_error);
    assert_eq!(after.receipts["/managed/task/BUILD"]["attempts"], 5);
    assert_eq!(after.receipts["/managed/task/BUILD"]["rulings"], 2);
    let context: Value = serde_json::from_slice(&fs::read(run.join("turns/000002/context.json")).unwrap()).unwrap();
    assert_eq!(context["agent"]["role"], "Worker");
    assert_eq!(context["stage"], "execute");
    assert_eq!(context["recovery_authorization"]["grant"]["id"], "environment-restored");
    assert_eq!(context["recovery_authorization"]["attempt"], 5);
    assert_eq!(context["recovery_authorization"]["previous_error"], state.last_error);
    assert!(context["report_error"].is_null());
    assert!(context["handoff"]["input_refs"].as_array().unwrap().contains(&json!("/recovery_authorization")));
    assert!(fs::read_to_string(run.join("turns/000002/prompt.md")).unwrap().contains("本次 Worker 实施已有控制器保存的单次授权"));
}

#[test]
fn captured_recovery_decision_is_counted_once_and_wait_does_not_consume_a_ruling() {
    for action in ["retry_worker", "replan", "wait"] {
        let (fixture, _, mut input) = setup();
        input["agent"]["max_agent_calls"] = json!(1);
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = task["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let mut state = agent_workflow::read(&run).unwrap();
        let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        checkpoint.phase = RunPhase::Recover;
        checkpoint.tasks = vec![serde_json::from_value(contract("BUILD", false)).unwrap()];
        checkpoint.receipts.insert("/contract/required".into(), json!(true));
        let context: Value = serde_json::from_slice(&fs::read(run.join("turns/000001/context.json")).unwrap()).unwrap();
        let mut decision = context["report_template"].clone();
        decision["action"] = json!(action); decision["task_id"] = json!("BUILD");
        decision["candidate_id"] = json!(state.binding.candidate_id);
        decision["requests"] = json!(["按保存的候选执行裁决"]);
        if action == "wait" { decision["wait_condition"] = json!("等待外部环境恢复"); }
        state.pending = Some(decision); state.pending_phase = Some(RunPhase::Recover);
        state.failed_stage = Some(RunPhase::Execute);
        save_run(&state.checkpoint_directory, &checkpoint).unwrap();
        fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let after = agent_workflow::read(&run).unwrap();
        let saved = open_run(&after.checkpoint_directory, &after.binding).unwrap();
        assert_eq!(after.calls, 1, "消费已保存报告不新调用角色：{action}");
        let expected = match action { "retry_worker" => RunPhase::Execute, "replan" => RunPhase::Plan, _ => RunPhase::Waiting };
        assert_eq!(saved.phase, expected, "{action}: {}", after.last_error);
        assert_eq!(saved.receipts.get("/managed/task/BUILD").and_then(|row|row["rulings"].as_u64()).unwrap_or(0), u64::from(action != "wait"));
        assert_eq!(saved.receipts.get("/managed/replans").and_then(Value::as_u64).unwrap_or(0), u64::from(action == "replan"));
        assert!(saved.accepted.is_empty());
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let reopened = agent_workflow::read(&run).unwrap();
        assert_eq!(reopened.calls, 1);
        let checkpoint = open_run(&reopened.checkpoint_directory, &reopened.binding).unwrap();
        assert_eq!(checkpoint.receipts.get("/managed/task/BUILD"), saved.receipts.get("/managed/task/BUILD"));
    }
}

#[test]
fn worker_replan_calls_referee_first_or_waits_without_spending_calls_when_referee_is_absent() {
    for has_referee in [true, false] {
        let (fixture, project, mut input) = setup();
        input["agent"]["requirement"] = json!("worker-blocked-replan 先裁决受阻请求再继续实施");
        if !has_referee { input["agent"]["referee"] = Value::Null; }
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = task["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let state = agent_workflow::read(&run).unwrap();
        let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        assert_eq!(checkpoint.receipts["/execution/replan"]["action"], "replan");
        if has_referee {
            assert_eq!(session.list_tasks()[0]["status"], "Succeeded", "{}", state.last_error);
            let context: Value = serde_json::from_slice(&fs::read(run.join("turns/000004/context.json")).unwrap()).unwrap();
            assert_eq!(context["stage"], "recover");
            assert_eq!(context["agent"]["role"], "Referee");
            assert_eq!(state.calls, 10);
            assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
        } else {
            assert_eq!(state.calls, 3);
            assert_eq!(state.failed_stage, Some(RunPhase::Execute));
            assert_eq!(checkpoint.phase, RunPhase::Recover);
            assert!(state.last_error.contains("需要 Referee"));
            assert!(!project.join("app.txt").exists());
            session.start_task(id, |_| {}).unwrap().join().unwrap();
            assert_eq!(agent_workflow::read(&run).unwrap().calls, 3);
        }
    }
}

#[test]
fn restored_review_without_frozen_requirements_stops_before_any_role_call() {
    let (fixture, project, input) = setup();
    let session = Session::open(&fixture.0.join("data"), &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = fixture.0.join("data/native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    checkpoint.phase = RunPhase::Review;
    checkpoint.tasks = vec![serde_json::from_value(contract("BUILD", false)).unwrap()];
    checkpoint.receipts.insert("/contract/required".into(), json!(true));
    // Even a matching-looking pass cannot substitute for a frozen specification.
    checkpoint.receipts.insert("/contract/verification".into(), json!({"passed":true,
        "binding":state.binding,"spec_version":null,"task_id":"BUILD"}));
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    let head = git(&project, &["rev-parse", "HEAD"]);
    let error = match agent_workflow::run(&run, &std::sync::atomic::AtomicU8::new(0), |_,_| {}) {
        Err(error) => error,
        Ok(_) => panic!("未冻结需求不能恢复审查"),
    };
    assert!(error.contains("不能进入审查或登记验收"), "{error}");
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, 0);
    assert!(after.deliveries.is_empty());
    assert!(!run.join("turns").exists());
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
    let restored = open_run(&after.checkpoint_directory, &after.binding).unwrap();
    assert_eq!(restored.phase, RunPhase::Review);
    assert!(restored.accepted.is_empty());
}

#[test]
fn check_updates_preserve_required_policy_commands_and_task_directories_are_unambiguous() {
    let (fixture, project, mut input) = setup();
    fs::write(project.join(".auto-monitor-pipeline.json"),
        r#"{"version":1,"required_checks":["tests"]}"#).unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "记录必验检查策略"]);
    input["agent"]["task_type"] = json!("documentation");
    input["agent"]["checks"] = json!({"tests":"true"});
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let before = agent_workflow::read(&run).unwrap();
    let error = session.task_operation(id, "checks", json!({"checks":{}})).unwrap_err();
    assert!(error.contains("缺少策略规定的检查 tests"), "{error}");
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.config.checks, before.config.checks);
    assert_eq!(after.binding, before.binding);
    assert_eq!(after.calls, 0);

    let other = fixture.0.join("other");
    fs::create_dir(&other).unwrap();
    for (name, directories, expected) in [
        ("相同目录", vec![fixture.0.clone(), fixture.0.clone()], json!(fixture.0)),
        ("不同目录", vec![fixture.0.clone(), other], Value::Null),
    ] {
        let task = session.create_task(serde_json::from_value(json!({"name":name,"modules":
            directories.into_iter().map(|cwd|json!({"name":"读取版本","program":"/bin/true","cwd":cwd})).collect::<Vec<_>>()
        })).unwrap()).unwrap();
        let directories = session.task_operation(task["id"].as_str().unwrap(), "task-directory", json!({})).unwrap();
        assert_eq!(directories["project"], expected);
        assert!(directories["workspace"].is_null());
    }
}
fn contract(id: &str, verify: bool) -> Value {
    let mut value = json!({"id":id,"module_id":"main","file":"app.txt","symbol":"delivery","objective":"实现并验证原生业务","inputs":"原始需求","outputs":"可读取的交付文件","boundaries":["仅修改 app.txt"],"verification":["Given 原始需求 | When 执行 | Then app.txt 是 delivered"],"depends_on":[],"delivery_scope":"function","criterion_ids":["main:1"],"check_ids":["actual-content"],"test_files":[],"edit_files":["app.txt"],"dispatch_requirements":{"workspace":"project_worktree","tests":[]},"publication_check_ids":[],"review_test":null});
    if verify {
        value["kind"] = json!("verification");
        value["depends_on"] = json!(["BUILD"]);
        value["delivery_scope"] = json!("requirement");
        value["criterion_ids"] = json!(["main:1", "req:1:1"]);
        value["edit_files"] = json!([]);
        value["dispatch_requirements"] = Value::Null;
        value["publication_source_task"] = Value::Null;
    }
    value
}
#[test]
#[ignore = "real role subprocess, invoked by lifecycle tests"]
fn role_child() {
    let args: Vec<_> = std::env::args().collect();
    let mut context: Value = serde_json::from_slice(&fs::read(&args[args.len() - 2]).unwrap()).unwrap();
    if let Some(file) = context["evidence_index"]["file"].as_str() {
        let complete: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        context["requirement"] = complete["requirement"].clone();
        context["skills"] = complete["skills"].clone();
        context["input_analysis"]["diagnosis"]["requirement"] = complete["input_analysis"]["diagnosis"]["requirement"].clone();
        if context["input_analysis"]["diagnosis"]["conversation"]["question"].is_object() {
            context["input_analysis"]["diagnosis"]["conversation"] = complete["input_analysis"]["diagnosis"]["conversation"].clone();
        }
    }
    let report_path = Path::new(args.last().unwrap());
    if context["requirement"]
        .as_str()
        .unwrap()
        .contains("metered-usage")
    {
        let mut usage = json!({"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":8,"output_tokens":2}});
        if !context["requirement"]
            .as_str()
            .unwrap()
            .contains("missing-cost")
        {
            usage["total_cost_usd"] = json!(0.02);
        }
        println!(
            "{}",
            json!({"type":"assistant","usage":{"input_tokens":1000000,"output_tokens":1000000},"total_cost_usd":99999})
        );
        println!("{usage}");
        println!("{usage}");
    }
    let root = Path::new(context["workspace"].as_str().unwrap());
    if context["requirement"] == "unmanaged-human-escalation" {
        let mut report = context["report_template"].clone();
        match context["stage"].as_str().unwrap() {
            "plan" => {
                report["action"] = json!("wait");
                report["wait_condition"] = json!("原任务等待可核对的配置");
            }
            "recover" => {
                report["action"] = json!("escalate");
                report["requests"] = json!(["请人工确认门禁及当前派单权限"]);
            }
            stage => panic!("unexpected escalation test stage {stage}"),
        }
        fs::write(report_path, report.to_string()).unwrap();
        return;
    }
    if context["requirement"].as_str().unwrap().contains("always-invalid-report") {
        assert_ne!(context["stage"], "recover", "格式错误不得转给 Referee");
        if context["agent"]["model"] == "missing-report" {
            return;
        }
        if context["agent"]["model"] == "large-report" {
            fs::write(report_path, vec![b'x'; 2 * 1024 * 1024 + 1]).unwrap();
            return;
        }
        if context["agent"]["model"] == "bad-json" {
            fs::write(report_path, "{").unwrap();
            return;
        }
        fs::write(report_path, "null").unwrap();
        return;
    }
    if context["requirement"]
        .as_str()
        .unwrap()
        .contains("fault-led-evolution")
    {
        let selection = &context["receipts"]["/evolution/selection"];
        assert!(selection["source_heads"]["main"].is_string());
        assert_eq!(selection["issue"]["id"].as_str().unwrap().len(), 64);
        if selection["issue"]["kind"] != "proactive_review" {
            assert!(!selection["issue"]["summary"]
                .as_str()
                .unwrap()
                .contains("original-private-value"));
            for row in selection["issue"]["evidence"].as_array().unwrap() {
                assert_eq!(
                    auto_monitor_core::execution_evidence::file_hash(Path::new(
                        row["path"].as_str().unwrap()
                    ))
                    .unwrap(),
                    row["sha256"].as_str().unwrap()
                );
            }
        }
    }
    let mut report = context["report_template"].clone();
    if development_support::worker_detail(&context, &mut report) {
        fs::write(report_path, report.to_string()).unwrap();
        return;
    }
    if context["requirement"].as_str().unwrap().contains("worker-blocked-replan")
        && context["stage"] == "execute" && context["task"]["id"] == "BUILD"
        && context["receipts"]["/recovery/referee"].is_null()
    {
        assert!(!root.join("app.txt").exists());
        report["action"] = json!("replan");
        report["requests"] = json!(["实现前请先裁决当前执行边界"]);
        fs::write(report_path, report.to_string()).unwrap();
        return;
    }
    let skills = context["skills"]
        .as_array()
        .expect("实际角色必须收到技能配置");
    for skill in skills {
        assert!(skill["guidance"].as_str().unwrap().starts_with('#'));
        assert_eq!(skill["sha256"].as_str().unwrap().len(), 64);
    }
    let multiple_repositories = context["requirement"]
        .as_str()
        .unwrap()
        .contains("multi-repository");
    let needs_revision = context["requirement"]
        .as_str()
        .unwrap()
        .contains("review-revision-once");
    let has_feedback = context["receipts"]["/review/BUILD"]["action"] == "revise";
    let evidence_repair = context["publication_evidence"].is_object();
    let missing_proof = context["requirement"]
        .as_str()
        .unwrap()
        .contains("publication-proof-once")
        && context["task"]["id"] == "BUILD"
        && !evidence_repair
        && context["receipts"]["/publication/check-gate"]["repairing"] != false;
    let expected = if needs_revision && (has_feedback || context["task"]["id"] == "VERIFY") {
        "delivered-v2"
    } else {
        "delivered"
    };
    if context["repair_only"] == true {
        assert!(skills.is_empty(), "格式修正不得注入新的实施指令");
        if context["requirement"].as_str().unwrap().contains("phase-loop-auto") {
            assert_eq!(context["stage"], "plan");
            assert!(context["report_error"].as_str().unwrap().contains("派单仍与上一轮相同"));
            report = context["invalid_report"].clone();
            report["plan"][0]["verification"] =
                json!(["Given 候选文件 | When 读取 app.txt | Then 内容为 delivered"]);
            fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
            return;
        }
        if context["requirement"]
            .as_str()
            .unwrap()
            .contains("repeat-referee-retry")
        {
            assert_eq!(context["stage"], "recover");
            assert_eq!(context["read_only"], true);
            assert!(context["report_error"]
                .as_str()
                .unwrap()
                .contains("同一候选与证据"));
            let report = &context["invalid_report"];
            assert_eq!(report["action"], "retry_worker");
            fs::write(report_path, serde_json::to_vec(report).unwrap()).unwrap();
            return;
        }
        if context["requirement"]
            .as_str()
            .unwrap()
            .contains("distinct-replans")
        {
            assert_eq!(context["stage"], "recover");
            assert_eq!(context["read_only"], true);
            if context["invalid_report"]["action"] == "retry_reviewer" {
                assert!(context["report_error"]
                    .as_str()
                    .unwrap()
                    .contains("没有可重新审查的 Worker 提交"));
                report["action"] = json!("replan");
                report["requests"] = json!(["重新核对交付路径", "改用 原始日志"]);
            } else {
                assert!(context["report_error"]
                    .as_str()
                    .unwrap()
                    .contains("已尝试相同恢复路径"));
                report["action"] = json!("replan");
                report["requests"] = json!(["改用独立的目录检查并保存退出码"]);
            }
            fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
            return;
        }
        if context["requirement"]
            .as_str()
            .unwrap()
            .contains("rejected-referee-resume")
        {
            assert_eq!(context["stage"], "recover");
            assert_eq!(context["read_only"], true);
            assert!(!root.join("app.txt").exists());
            report = context["invalid_report"].clone();
            if context["agent"]["model"] != "keep-invalid" {
                report["requests"] = json!(["沿原需求重新规划，只读核对后交 Worker 实施与验证"]);
            }
            fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
            return;
        }
        if context["requirement"]
            .as_str()
            .unwrap()
            .contains("nested-plan-format-repair")
        {
            assert_eq!(context["stage"], "plan");
            assert_eq!(context["read_only"], true);
            assert!(!root.join("app.txt").exists());
            assert!(context["report_error"]
                .as_str()
                .unwrap()
                .starts_with("report-format:"));
            report = context["invalid_report"].clone();
            report["plan"][0]["outputs"] = json!("可读取的交付文件");
            fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
            return;
        }
        assert_eq!(
            fs::read_to_string(root.join("app.txt")).unwrap(),
            "delivered"
        );
        report = context["invalid_report"].clone();
        report["version"] = json!(1);
        fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
        return;
    }
    let requirement = context["requirement"].as_str().unwrap();
    if context["stage"] == "execute"
        && report_path.parent().unwrap().file_name().unwrap() == "000003"
    {
        if requirement.contains("policy-idle-once") {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        if requirement.contains("policy-output-once") {
            use std::io::Write;
            std::io::stdout()
                .write_all(&vec![b'x'; 2 * 1024 * 1024])
                .unwrap();
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }
    if context["stage"] == "review" && context["task"]["id"] == "BUILD" {
        if requirement.contains("policy-provider-quota") && context["agent"]["model"] != "repaired" {
            println!("{}", json!({"type":"turn.failed","error":{"message":"unexpected status 403 Forbidden: daily usage limit exceeded"}}));
            std::process::exit(1);
        }
        if requirement.contains("policy-auth-failure") {
            eprintln!("Error: authentication failed HTTP 401");
            std::process::exit(1);
        }
        if requirement.contains("policy-network-always")
            || requirement.contains("policy-network-once")
                && report_path.parent().unwrap().file_name().unwrap() == "000004"
        {
            for _ in 0..40 {
                eprintln!("Reconnecting: upstream connection reset");
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            std::process::exit(1);
        }
    }
    if context["input_analysis"]["diagnosis"].is_object() {
        assert_eq!(context["read_only"], context["chat_execution"] != true);
        let conversation = &context["input_analysis"]["diagnosis"]["conversation"];
        let question = conversation["question"].as_str().unwrap_or("");
        if question == "write-chat-file" {
            fs::write(root.join("chat-result.txt"), "对话实际写入").unwrap();
            assert_eq!(context["chat_execution"], true);
        }
        if question == "simulate-503" {
            println!("{}", json!({"type":"error","message":"unexpected status 503 Service Unavailable: Service temporarily unavailable, request id: synthetic-request-503"}));
            println!("{}", json!({"type":"turn.failed","error":{"message":"unexpected status 503 Service Unavailable: Service temporarily unavailable, request id: synthetic-request-503"}}));
            std::process::exit(1);
        }
        if question == "simulate-context-overflow" {
            eprintln!("turn/start failed: Input exceeds the maximum length of 1048576 characters. input_too_large");
            std::process::exit(1);
        }
        if question == "slow-analysis" || question == "stale-operations" || question.starts_with("请压缩") && question.contains("slow-compact") {
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        if question.starts_with("请压缩") && question.contains("fail-compact") || question.starts_with("本轮问题：fail-answer") {
            std::process::exit(9);
        }
        report["action"] = json!("dispatch");
        report["summary"] = json!(if question.starts_with("请压缩") { "保留已确认结论和后续验证".into() } else { format!("建议 {question}") });
        report["requests"] = json!(["核对当前报告字段并验证"]);
        if question == "write-chat-file" {
            report["diagnosis"] = json!({"task_operations":[{"action":"budget","payload":{"max_agent_calls":123}},{"action":"unsupported-chat-operation","payload":{}},{"action":"budget","payload":{"max_agent_calls":456}}]});
        }
        if question == "chat-bad-order" { report["diagnosis"] = json!({"task_operations":[{"action":"resume"},{"action":"budget","payload":{}}]}); }
        if question == "chat-recursive" { report["diagnosis"] = json!({"task_operations":[{"action":"task-chat"}]}); }
        if question == "route-new-requirement" {
            assert_eq!(context["agent"]["model"], "chat-selected");
            assert_eq!(context["agent"]["reasoning_effort"], "high");
            report["diagnosis"] = json!({"task_operations":[{"action":"review-input","payload":{"text":"新增运营报表"}}]});
        }
        if question == "stale-operations" { report["diagnosis"] = json!({"task_operations":[{"action":"budget","payload":{"max_agent_calls":321}}]}); }
        if question == "chat-stop" { report["diagnosis"] = json!({"task_operations":[{"action":"stop"}]}); }
        if question == "chat-start" { report["diagnosis"] = json!({"task_operations":[{"action":"start"}]}); }
        if conversation.is_null() {
            assert_eq!(context["agent"]["role"], "Referee");
            report["diagnosis"] = json!({"recovery_options":{"version":1,"options":[{"id":"configure","label":"配置执行环境","category":"environment","owner":"用户","stage":"环境准备","instructions":"按需求配置执行器","verification":"同候选原始回执","resume_condition":"环境准备完成","action":"open_execution_settings"}]}});
            if context["input_analysis"]["diagnosis"]["requirement"].as_str().unwrap_or("").contains("invalid-recovery-options") { report["diagnosis"] = json!({}); }
        }
        fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
        return;
    }
    if context.get("input_analysis").is_some() {
        assert_eq!(context["read_only"], true);
        let original = context["input_analysis"]["original_text"].as_str().unwrap();
        if original.contains("slow-analysis") {
            std::thread::sleep(std::time::Duration::from_millis(800));
        }
        if original.contains("needs-clarification") && context["agent"]["model"] != "repaired" {
            report["action"] = json!("wait");
            report["summary"] = json!("需要明确新增报表的时间范围");
            report["wait_condition"] = json!("请明确报表时间范围");
        } else {
            report["summary"] = json!("新增可筛选的运营报表，保留现有交付。");
            report["requests"] = json!([
                "支持按时间范围筛选报表，并保留现有功能",
                "补充筛选结果与空结果的真实验收"
            ]);
        }
        if original.contains("run-binding-input") {
            report["task_id"] = context["binding"]["run_id"].clone();
            report["candidate_id"] = context["binding"]["candidate_id"].clone();
        }
        fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
        return;
    }
    match context["stage"].as_str().unwrap() {
        "plan" => {
            let requirement = context["requirement"].as_str().unwrap();
            if requirement.contains("directory-resume")
                && context["accepted"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty())
            {
                let mut verify = contract("DIRECTORY-VERIFY", true);
                verify["depends_on"] = json!([]);
                report["plan"] = json!([verify]);
                fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
                return;
            }
            if requirement.contains("wait-plan-forever")
                || requirement.contains("wait-plan-config")
                    && context["agent"]["model"] != "after-config"
            {
                report["action"] = json!("wait");
                report["wait_condition"] = json!("环境提供方准备配置后再规划");
                if requirement.contains("wait-plan-forever") {
                    report["wait_probe"] = json!({"kind":"retry_after","seconds":15});
                }
                fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
                return;
            }
            let requirement = context["requirement"].as_str().unwrap();
            if requirement.contains("multi-module") {
                assert_eq!(
                    context["acceptance_catalog"]["modules"][0]["criteria"][1]["id"],
                    "data:2"
                );
                assert_eq!(
                    context["acceptance_catalog"]["requirements"][0]["criterion_id"],
                    "req:r-data:1"
                );
                let mut api = contract("API", false);
                if multiple_repositories {
                    api["repository"] = json!("api");
                }
                api["module_id"] = json!("data");
                api["delivery_scope"] = json!("module");
                api["criterion_ids"] = json!(["data:1", "data:2"]);
                if requirement.contains("bad-module-coverage") {
                    api["criterion_ids"] = json!(["data:1"]);
                }
                if requirement.contains("bad-module-check") {
                    api["check_ids"] = json!(["another-check"]);
                }
                let mut client = contract("BUILD", false);
                client["module_id"] = json!("client");
                client["delivery_scope"] = json!("module");
                client["criterion_ids"] = json!(["client:1"]);
                client["depends_on"] = json!(["API"]);
                client["edit_files"] = json!(["app.txt", "client.txt"]);
                if requirement.contains("bad-module-dependency") {
                    client["depends_on"] = json!([]);
                }
                let mut verify = contract(
                    if context["accepted"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("VERIFY"))
                    {
                        "VERIFY-AGAIN"
                    } else {
                        "VERIFY"
                    },
                    true,
                );
                verify["module_id"] = json!("client");
                verify["criterion_ids"] = json!(["client:1", "req:r-data:1", "req:r-client:1"]);
                if requirement.contains("bad-requirement-kind") {
                    verify.as_object_mut().unwrap().remove("kind");
                }
                if requirement.contains("bad-requirement-coverage") {
                    verify["criterion_ids"] = json!(["client:1", "req:r-data:1"]);
                }
                report["plan"] = json!([api, client, verify]
                    .into_iter()
                    .filter(|task| !context["accepted"]
                        .as_array()
                        .unwrap()
                        .contains(&task["id"]))
                    .collect::<Vec<_>>());
            } else if requirement.contains("legacy-input-check")
                && requirement.contains("[后续需求")
            {
                let mut verify = contract(
                    if requirement.contains("后续实现 B") {
                        "FOLLOWUP-B"
                    } else {
                        "FOLLOWUP-A"
                    },
                    true,
                );
                verify["depends_on"] = json!([]);
                report["plan"] = json!([verify]);
            } else if requirement.contains("reuse-submitted-candidate")
                && requirement.contains("[追加要求")
            {
                let mut verify = contract("RECHECK-CANDIDATE", true);
                report["retired_task_ids"] = json!(context["remaining_assignments"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| t["id"].clone())
                    .collect::<Vec<_>>());
                verify["depends_on"] = json!([]);
                report["plan"] = json!([verify]);
            } else if requirement.contains("live-input-block")
                && context["accepted"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("VERIFY"))
            {
                let mut verify = contract("FOLLOWUP", true);
                verify["depends_on"] = json!(["VERIFY"]);
                report["plan"] = json!([verify]);
            } else if multiple_repositories {
                let mut api = contract("API", false);
                api["repository"] = json!("api");
                let mut client = contract("BUILD", false);
                client["depends_on"] = json!(["API"]);
                client.as_object_mut().unwrap().remove("file");
                client.as_object_mut().unwrap().remove("symbol");
                client.as_object_mut().unwrap().remove("edit_files");
                client["kind"] = json!("integration");
                client["integration_scope"] = json!("client_delivery");
                client["atomic_reason"] = json!("客户端交付内容与接口关联记录需同步更新");
                client["targets"] = json!([{"file":"app.txt","symbol":"delivery"},{"file":"client.txt","symbol":"api_reference"}]);
                let mut plan = vec![api, client, contract("VERIFY", true)];
                plan.retain(|task| {
                    !context["accepted"]
                        .as_array()
                        .unwrap()
                        .contains(&task["id"])
                });
                if plan.is_empty() {
                    let mut recheck = contract("RECHECK", true);
                    recheck["depends_on"] = json!(["VERIFY"]);
                    plan.push(recheck);
                }
                report["plan"] = json!(plan);
            } else {
                report["plan"] = json!([contract("BUILD", false), contract("VERIFY", true)]);
                if requirement.contains("phase-loop")
                    && context["receipts"]["/recovery/referee"]["action"] == "replan"
                {
                    assert_eq!(
                        context["receipts"]["/recovery/referee"]["requests"],
                        json!(["核对并替换重复的验证步骤"])
                    );
                    if !requirement.contains("phase-loop-auto") {
                        report["plan"][0]["verification"] =
                            json!(["Given 候选文件 | When 读取 app.txt | Then 内容为 delivered"]);
                    }
                }
                if requirement.contains("unicode-files") && !requirement.contains("outside-scope") {
                    report["plan"][0]["edit_files"] = json!([
                        "app.txt",
                        "交付 结果.txt",
                        "quote\"name.txt",
                        " 前导空格.txt"
                    ]);
                    report["plan"][0]["boundaries"] =
                        json!(["仅修改 app.txt 和 edit_files 中列出的交付文件"]);
                }
            }
        }
        "coverage" => {
            report["action"] = json!("accept");
        }
        "execute" | "merge_execute" => {
            if requirement.contains("distinct-replans")
                && context["receipts"]["/recovery/referee"]["requests"]
                    != json!(["改用独立的目录检查并保存退出码"])
            {
                std::process::exit(7);
            }
            if evidence_repair {
                assert_eq!(context["read_only"], true);
                assert!(fs::write(root.join("app.txt"), "unauthorized").is_err());
                assert_eq!(
                    context["publication_evidence"]["current_tree"],
                    context["submitted_tree"]
                );
                assert_eq!(
                    context["publication_evidence"]["review"]["action"],
                    "accept"
                );
            }
            if requirement.contains("repeat-referee-retry")
                && !requirement.contains("裁判补充：采用已确认的替代方案")
            {
                std::process::exit(7);
            }
            if requirement.contains("protected-files") {
                for path in ["./README.md", "not-created.txt", ".github", ".gitlab-ci.yml"] {
                    assert!(context["protected_paths"].as_array().unwrap().contains(&json!(path)));
                }
                assert_eq!(
                    context["read_only"],
                    json!(context["task"]["kind"] == "verification")
                );
                assert!(fs::write(root.join("README.md"), "unauthorized change").is_err());
                assert!(fs::remove_file(root.join("README.md")).is_err());
                assert!(fs::write(root.join(".github/workflows/ci.yml"), "unauthorized change").is_err());
                assert_eq!(
                    fs::read_to_string(root.join("README.md")).unwrap(),
                    "original\n"
                );
            }
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("file-limit-failure")
                && context["task"]["id"] == "BUILD"
            {
                // The Rust test harness inherits SIG_IGN in some launch environments.
                // Exercise the kernel signal path explicitly; ordinary EFBIG remains a role failure.
                unsafe {
                    libc::signal(libc::SIGXFSZ, libc::SIG_DFL);
                }
                fs::write(
                    report_path.parent().unwrap().join("large-output.bin"),
                    vec![0u8; 2 * 1024 * 1024],
                )
                .unwrap();
            }
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("quota-grow-during-worker")
                && context["task"]["id"] == "BUILD"
                && report_path.parent().unwrap().file_name().unwrap() == "000003"
            {
                fs::write(
                    report_path.parent().unwrap().join("quota-active-ready"),
                    "ready",
                )
                .unwrap();
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("role-failure-once")
                && context["task"]["id"] == "BUILD"
                && !report_path
                    .parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .join("000003/execution.json")
                    .exists()
            {
                std::process::exit(7);
            }
            if (context["task"]["id"] == "BUILD" || context["task"]["id"] == "API")
                && context["task"]["kind"] != "verification"
                && !evidence_repair
            {
                fs::write(root.join("app.txt"), expected).unwrap();
                if requirement.contains("unicode-files") {
                    for name in ["交付 结果.txt", "quote\"name.txt", " 前导空格.txt"] {
                        fs::write(root.join(name), "delivered").unwrap();
                    }
                }
            }
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("multi-module")
            {
                if context["task"]["id"] == "BUILD" {
                    fs::write(root.join("client.txt"), "uses delivered API").unwrap();
                }
                if context["task"]["kind"] == "verification" {
                    assert_eq!(
                        fs::read_to_string(root.join("client.txt")).unwrap(),
                        "uses delivered API"
                    );
                }
            }
            if multiple_repositories {
                let api = Path::new(
                    context["repositories"]["api"]["workspace"]
                        .as_str()
                        .unwrap(),
                );
                let client = Path::new(
                    context["repositories"]["main"]["workspace"]
                        .as_str()
                        .unwrap(),
                );
                let other = if context["repository_id"] == "api" {
                    assert_eq!(root, api);
                    client
                } else {
                    assert_eq!(root, client);
                    api
                };
                assert!(
                    fs::write(other.join("must-not-write"), "invalid").is_err(),
                    "Worker cannot write the other repository"
                );
                if context["task"]["id"] == "BUILD" {
                    assert_eq!(
                        fs::read_to_string(api.join("app.txt")).unwrap(),
                        "delivered"
                    );
                    fs::write(root.join("client.txt"), "uses delivered API").unwrap();
                }
                if context["task"]["kind"] == "verification" {
                    assert_eq!(
                        fs::read_to_string(api.join("app.txt")).unwrap(),
                        "delivered"
                    );
                    assert_eq!(
                        fs::read_to_string(client.join("client.txt")).unwrap(),
                        "uses delivered API"
                    );
                }
            }
            if context["stage"] == "merge_execute" {
                assert!(fs::write(root.join("must-stay-readonly"), "invalid").is_err());
            }
            assert_eq!(fs::read_to_string(root.join("app.txt")).unwrap(), expected);
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("live-input-block")
                && report_path.parent().unwrap().file_name().unwrap() == "000003"
            {
                let call = report_path.parent().unwrap();
                fs::write(call.join("live-input-ready"), "ready").unwrap();
                let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
                while !call.join("live-input-release").exists() {
                    assert!(
                        std::time::Instant::now() < until,
                        "等待测试释放运行中的 Worker 超时"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            let log = report_path.parent().unwrap().join("observed.log");
            fs::write(&log, "assert app.txt == delivered: passed\n").unwrap();
            report["execution_results"] = json!([{"check_id":"actual-content","command":"role_child content assertion","status":"passed","exit_code":0,"stdout":log,"stderr":"","artifacts":[log]}]);
            report["evidence"] = json!([log]);
            if context["requirement"].as_str().unwrap().contains("relative-artifact-report") {
                report["execution_results"][0]["artifacts"]=json!(["observed.log","app.txt"]);
            }

            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("multi-module")
                && context["task"]["kind"] == "verification"
            {
                report["execution_results"][0]["artifacts"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(root.join("app.txt")));
                if !context["requirement"]
                    .as_str()
                    .unwrap()
                    .contains("missing-module-evidence")
                {
                    report["execution_results"][0]["artifacts"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(root.join("client.txt")));
                }
            }
            if missing_proof {
                report["execution_results"][0]["artifacts"] = json!([]);
                report["execution_results"][0]["stdout"] = json!("");
            }
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("activation-artifact")
            {
                let binary = report_path.parent().unwrap().join("native-artifact");
                fs::copy("/usr/bin/true", &binary).unwrap();
                report["execution_results"][0]["artifacts"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(binary));
            }
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("workspace-artifact")
            {
                let binary = root.join("out/native-artifact");
                if context["task"]["kind"] != "verification" {
                    fs::create_dir_all(binary.parent().unwrap()).unwrap();
                    fs::copy("/usr/bin/true", &binary).unwrap();
                }
                assert!(binary.is_file());
                report["execution_results"][0]["artifacts"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(binary));
            }
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("scanned-checks")
            {
                assert_eq!(context["acceptance_preflight"]["acceptance"], false);
                assert_eq!(context["acceptance_preflight"]["result"]["ready"], false);
                let command = context["checks"]["check:1"].as_str().unwrap();
                let argv = shlex::split(command).unwrap();
                let result = Command::new(&argv[0])
                    .args(&argv[1..])
                    .current_dir(root)
                    .output()
                    .unwrap();
                assert!(
                    result.status.success(),
                    "{}",
                    String::from_utf8_lossy(&result.stderr)
                );
                let stdout = report_path.parent().unwrap().join("selected.stdout");
                let stderr = report_path.parent().unwrap().join("selected.stderr");
                fs::write(&stdout, &result.stdout).unwrap();
                fs::write(&stderr, &result.stderr).unwrap();
                report["execution_results"] = json!([{"check_id":"check:1","command":command,"status":"passed","exit_code":0,"stdout":stdout,"stderr":stderr,"artifacts":[stdout,stderr]}]);
                report["evidence"] = json!([stdout, stderr]);
            }
            println!("native-worker-evidence-saved");
        }
        "review" | "merge_review" => {
            assert_eq!(fs::read_to_string(root.join("app.txt")).unwrap(), expected);
            if requirement.contains("unicode-files") {
                for name in ["交付 结果.txt", "quote\"name.txt", " 前导空格.txt"] {
                    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "delivered");
                }
            }
            let task = context["task"]["id"].as_str().unwrap();
            let receipt = &context["receipts"][task];
            assert_eq!(receipt["execution_results"][0]["status"], "passed");
            let log = receipt["execution_results"][0]["stdout"].as_str().unwrap();
            if !missing_proof {
                let actual = fs::read_to_string(log).unwrap();
                assert!(
                    actual.contains("passed")
                        || context["requirement"]
                            .as_str()
                            .unwrap()
                            .contains("scanned-checks")
                            && actual.contains("# pass")
                );
            }
            assert!(fs::write(root.join("reviewer-must-not-write"), "invalid").is_err());
            report["evidence"] = json!([log]);
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("wait-review-source")
                && context["task"]["id"] == "BUILD"
                && !Path::new(
                    context["repositories"]["main"]["source_root"]
                        .as_str()
                        .unwrap(),
                )
                .join("ready")
                .exists()
            {
                report["action"] = json!("wait");
                report["wait_condition"] = json!("等待环境提供方准备 ready，保留 Worker 候选");
                report["wait_probe"] = json!({"kind":"path_exists","repository":"main","location":"source","path":"ready"});
            }
            if needs_revision && context["task"]["id"] == "BUILD" && !has_feedback {
                report["action"] = json!("revise");
                report["requests"] = json!(["将 app.txt 实际结果修正为 delivered-v2，并重新验证"]);
            }
            let arbitration_applied = requirement.contains("phase-loop-auto")
                && context["receipts"]["/recovery/referee"]["action"] == "replan";
            if requirement.contains("phase-loop")
                && !requirement.contains("确认结束循环")
                && !arbitration_applied
            {
                report["action"] = json!("dispatch");
                report["requests"] = json!([format!(
                    "重新安排验证步骤，执行记录 {}",
                    report_path.parent().unwrap().file_name().unwrap().to_string_lossy()
                )]);
            }
        }
        "recover" => {
            if requirement.contains("worker-blocked-replan") {
                assert_eq!(context["failed_stage"], "execute");
                assert_eq!(context["receipts"]["/execution/replan"]["action"], "replan");
                report["action"] = json!("replan");
                report["requests"] = json!(["保留需求，按已确认边界重新规划后实施"]);
                fs::write(report_path, report.to_string()).unwrap();
                return;
            }
            if requirement.contains("distinct-replans") {
                if context["receipts"]["/recovery/referee"].is_null() {
                report["action"] = json!("retry_reviewer");
                } else {
                    report["action"] = json!("replan");
                report["requests"] = json!([" 改用   原始日志 ", "重新核对交付路径"]);
            }
                fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
                return;
            }
            if context["phase_loop"].is_array() {
                assert_eq!(context["read_only"], true);
                assert_eq!(context["failed_stage"], "plan");
                assert!(context["phase_loop"].as_array().unwrap().contains(&json!("review")));
                report["action"] = json!("replan");
                report["requests"] = json!(["核对并替换重复的验证步骤"]);
                fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
                return;
            }
            if context["requirement"]
                .as_str()
                .unwrap()
                .contains("referee-service-failure")
                && context["agent"]["model"] != "service-restored"
            {
                std::process::exit(9);
            }
            report["action"] = json!("retry_worker");
            report["requests"] = json!(["修复本轮临时执行失败，沿原派单继续"]);
            let requirement = context["requirement"].as_str().unwrap();
            if requirement.contains("wait-referee-source")
                && !Path::new(
                    context["repositories"]["main"]["source_root"]
                        .as_str()
                        .unwrap(),
                )
                .join("ready")
                .exists()
            {
                report["action"] = json!("wait");
                report["wait_condition"] =
                    json!("环境提供方准备 ready 后，由 Referee 复核恢复路径");
                report["wait_probe"] = json!({"kind":"path_exists","repository":"main","location":"source","path":"ready"});
            }
            if let Some(address) = requirement
                .split("wait-tcp:")
                .nth(1)
                .and_then(|text| text.split_whitespace().next())
            {
                if context["receipts"]["/recovery/observation"]["observation"]["connected"] != true
                {
                    report["action"] = json!("wait");
                    report["wait_condition"] = json!("环境提供方启动 TCP 服务后，由 Referee 复核");
                    report["wait_probe"] = json!({"kind":"tcp_ready","address":address});
                }
            }
        }
        stage => panic!("unexpected stage {stage}"),
    }
    if context["requirement"]
        .as_str()
        .unwrap()
        .contains("nested-plan-format-repair")
        && context["stage"] == "plan"
    {
        report["plan"][0]["outputs"] = json!(false);
    }
    if context["requirement"]
        .as_str()
        .unwrap()
        .contains("malformed-report")
        && context["stage"] == "execute"
        && context["task"]["id"] == "BUILD"
    {
        eprintln!("Reconnecting: upstream connection reset");
        report["version"] = json!(0);
    }
    if context["requirement"]
        .as_str()
        .unwrap()
        .contains("scanned-checks")
        && context["stage"] == "plan"
    {
        for task in report["plan"].as_array_mut().unwrap() {
            task["check_ids"] = json!(["check:1"]);
        }
    }
    if requirement.contains("run-binding-report")
        && matches!(context["stage"].as_str(), Some("plan" | "coverage"))
    {
        report["task_id"] = context["binding"]["run_id"].clone();
        report["candidate_id"] = context["binding"]["candidate_id"].clone();
        for field in ["task_id", "candidate_id", "input_revision"] {
            if requirement.contains(&format!("stale-{field}")) {
                report[field] = json!("unrelated-or-stale");
            }
        }
    }
    if requirement.contains("handoff-routing") {
        if context["stage"] == "plan" && requirement.contains("assignment-default") {
            report["plan"][0]["after_accept"] = json!("coverage");
        }
        if context["stage"] == "review" && context["task"]["id"] == "BUILD"
            && !requirement.contains("assignment-default")
        {
            assert!(report.get("after_accept").is_some(), "模板须暴露接收交接字段");
            report["after_accept"] = json!("coverage");
        }
        if context["stage"] == "coverage" && context["accepted"] == json!(["BUILD"]) {
            assert_eq!(context["proposal"]["plan"].as_array().unwrap().len(), 1);
            assert_eq!(context["proposal"]["plan"][0]["id"], "VERIFY");
            assert!(context["accepted_deliveries"].as_array().unwrap().iter()
                .any(|row| row["task_id"] == "BUILD" && row["kind"] == "accepted"));
        }
    }
    if requirement.contains("terminal-coverage") && context["stage"] == "review"
        && context["task"]["id"] == "VERIFY"
    {
        report["after_accept"] = json!("coverage");
    }
    development_support::design_details(&context, &mut report);
    development_support::review_design(&mut report);
    fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
    println!(
        "native-role-report-ready:{}:{}",
        context["stage"].as_str().unwrap(),
        context["task"]["id"].as_str().unwrap_or("")
    );
}

#[path = "support/development.rs"]
#[allow(dead_code)]
mod development_support;

#[test]
fn invalid_terminal_handoff_is_rejected_before_final_publication() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("terminal-coverage 拒绝空剩余计划");
    input["agent"]["task_type"] = json!("documentation");
    input["agent"]["max_agent_calls"] = json!(6);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(checkpoint.accepted, ["BUILD"]);
    assert_eq!(checkpoint.phase, RunPhase::Review);
    assert!(state.last_error.contains("after_accept=coverage"), "{}", state.last_error);
    assert!(!state.deliveries.iter().any(|row| row["kind"] == "accepted" && row["task_id"] == "VERIFY"));
    assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
}

#[test]
fn publication_and_acceptance_resume_directly_at_coverage_without_repeating_worker() {
    for mode in ["review-report", "assignment-default"] {
        let (fixture, project, mut input) = setup();
        input["agent"]["requirement"] = json!(format!("handoff-routing {mode} 完成交付"));
        input["agent"]["task_type"] = json!("documentation");
        input["agent"]["max_agent_calls"] = json!(4);
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = task["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let before = agent_workflow::read(&run).unwrap();
        let saved = open_run(&before.checkpoint_directory, &before.binding).unwrap();
        let last_stdout = fs::read_to_string(run.join(format!("turns/{:06}/stdout.log", before.calls))).unwrap_or_default();
        let last_stderr = fs::read_to_string(run.join(format!("turns/{:06}/stderr.log", before.calls))).unwrap_or_default();
        assert_eq!(saved.phase, RunPhase::Coverage, "{mode}: {}\n{last_stdout}\n{last_stderr}", before.last_error);
        assert_eq!(saved.accepted, ["BUILD"]);
        assert_eq!(saved.receipts["/planning/after-accept"]["after_accept"], "coverage");
        assert_eq!(before.calls, 4);
        assert_eq!(before.deliveries.iter().filter(|row| row["kind"] == "accepted" && row["task_id"] == "BUILD").count(), 1);
        assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
        let revision = before.binding.input_revision.clone();
        session.task_operation(id, "budget", json!({"max_agent_calls":20})).unwrap();
        drop(session);
        let reopened = Session::open(&data, &[], vec![]).unwrap();
        reopened.start_task(id, |_| {}).unwrap().join().unwrap();
        let after = agent_workflow::read(&run).unwrap();
        let checkpoint = open_run(&after.checkpoint_directory, &after.binding).unwrap();
        assert_eq!(checkpoint.phase, RunPhase::Done, "{mode}: {}", after.last_error);
        assert_eq!(checkpoint.accepted, ["BUILD", "VERIFY"]);
        assert_eq!(after.calls, 7, "coverage、最终验证Worker、Reviewer各一次");
        assert_eq!(after.binding.input_revision, revision);
        assert!(after.elapsed_seconds >= before.elapsed_seconds);
        let context: Value = serde_json::from_slice(&fs::read(run.join("turns/000005/context.json")).unwrap()).unwrap();
        assert_eq!(context["stage"], "coverage");
        assert_eq!(context["accepted"], json!(["BUILD"]));
        assert_eq!(after.deliveries.iter().filter(|row| row["kind"] == "accepted" && row["task_id"] == "BUILD").count(), 1);
    }
}

#[test]
fn current_run_bindings_in_planning_reports_advance_without_repeated_model_calls() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("run-binding-report 完成交付");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 6, "绑定写法差异不得消耗补审或仲裁调用");
    for turn in ["000001", "000002"] {
        let context: Value = serde_json::from_slice(
            &fs::read(run.join("turns").join(turn).join("context.json")).unwrap(),
        )
        .unwrap();
        let report: Value = serde_json::from_slice(
            &fs::read(run.join("turns").join(turn).join("report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["task_id"], state.binding.run_id);
        assert_eq!(report["candidate_id"], context["binding"]["candidate_id"]);
    }
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn planning_binding_aliases_never_accept_unrelated_tasks_candidates_or_old_input() {
    for field in ["task_id", "candidate_id", "input_revision"] {
        let (fixture, project, mut input) = setup();
        input["agent"]["requirement"] = json!(format!("run-binding-report stale-{field}"));
        input["agent"]["max_agent_calls"] = json!(1);
        input["agent"]["referee"] = Value::Null;
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session
            .create_task(serde_json::from_value(input).unwrap())
            .unwrap();
        let id = task["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let state = agent_workflow::read(&run).unwrap();
        assert_eq!(state.calls, 1);
        assert!(state.invalid_report.is_some(), "{field}: 无效报告必须保留");
        assert_eq!(
            open_run(&state.checkpoint_directory, &state.binding)
                .unwrap()
                .phase,
            RunPhase::Plan
        );
        assert!(!project.join("app.txt").exists());
    }
}

#[test]
fn reviewer_intake_accepts_current_run_binding_without_repeating_analysis() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session
        .task_operation(
            id,
            "review-input",
            json!({"id":"c".repeat(64),"text":"run-binding-input：追加月报需求"}),
        )
        .unwrap();
    assert_eq!(wait_input_review(&session)["status"], "queued");
    let tasks = session.list_tasks();
    assert_eq!(tasks[0]["workflow"]["total_usage"]["calls"], 1);
    assert_eq!(tasks[0]["workflow"]["calls"], 0);
    assert_eq!(
        tasks[0]["workflow"]["pending_inputs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let run = data.join("native-runs").join(id);
    let report: Value = serde_json::from_slice(
        &fs::read(
            run.join("input-reviews")
                .join("c".repeat(64))
                .join("attempt-1/turns/000001/report.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["task_id"], id, "保留模型原始回报");
}

#[test]
fn saved_referee_run_binding_without_an_assignment_reuses_the_report_on_resume() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("run-binding-report 沿保存报告继续");
    input["agent"]["max_agent_calls"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let mut state = agent_workflow::read(&run).unwrap();
    let original = fs::read(run.join("turns/000001/report.json")).unwrap();
    let mut report: Value = serde_json::from_slice(&original).unwrap();
    report["action"] = json!("replan");
    report["plan"] = json!([]);
    report["requests"] = json!(["恢复规划，并保留本轮候选和累计用量"]);
    state.pending = Some(report.clone());
    state.pending_phase = Some(RunPhase::Recover);
    state.failed_stage = Some(RunPhase::Plan);
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    checkpoint.phase = RunPhase::Recover;
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    fs::write(
        run.join("workflow.json"),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();
    let draft = session
        .task_operation(id, "report-draft", json!({}))
        .unwrap();
    session
        .task_operation(
            id,
            "retry-report",
            json!({"report":report,"revision":draft["revision"]}),
        )
        .unwrap();
    session
        .task_operation(id, "budget", json!({"max_agent_calls":30}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(after.calls, 7, "保存的仲裁报告不应重新调用模型");
    assert_eq!(after.binding.input_revision, state.binding.input_revision);
    assert_eq!(
        fs::read(run.join("turns/000001/report.json")).unwrap(),
        original
    );
    let audit: Value = serde_json::from_slice(
        &fs::read(
            run.join("report-corrections").join(
                fs::read_dir(run.join("report-corrections"))
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .file_name(),
            ),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(audit["replacement"], report, "原始绑定写法必须保留用于审计");
}

#[test]
fn saved_recovery_infers_failed_stage_from_arbitration_without_repeating_roles() {
    for stage in ["plan", "coverage", "review"] {
        let (fixture, project, mut input) = setup();
        input["agent"]["max_agent_calls"] = json!(1);
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = task["id"].as_str().unwrap();
        let directories = session.task_operation(id, "task-directory", json!({})).unwrap();
        assert_eq!(directories["project"], json!(project));
        assert!(directories["workspace"].as_str().is_some());
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let mut state = agent_workflow::read(&run).unwrap();
        let mut report: Value = serde_json::from_slice(&fs::read(run.join("turns/000001/report.json")).unwrap()).unwrap();
        report["action"] = json!("replan");
        report["plan"] = json!([]);
        report["task_id"] = json!("");
        report["candidate_id"] = json!(state.binding.candidate_id);
        report["requests"] = json!(["核对当前候选并重新规划验证步骤"]);
        state.pending = Some(report);
        state.pending_phase = Some(RunPhase::Recover);
        state.failed_stage = None;
        let mut checkpoint = open_run(&run, &state.binding).unwrap();
        checkpoint.phase = RunPhase::Recover;
        checkpoint.receipts.insert("/review-guard/pending".into(), json!({
            "binding":state.binding,"task_id":"","stage":stage,"reason":"identical_feedback",
            "count":{"total":3,"since_arbitration":3,"identical":3,"arbitrations":0,"history":[]}
        }));
        save_run(&run, &checkpoint).unwrap();
        fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let after = agent_workflow::read(&run).unwrap();
        let restored = open_run(&run, &after.binding).unwrap();
        assert_eq!(after.calls, 1, "接收保存的恢复报告不能重复调用角色：{stage}");
        assert_eq!(restored.phase, RunPhase::Plan, "{stage}: {}", after.last_error);
        assert_eq!(restored.receipts["/recovery/referee"]["action"], "replan");
    }
}

#[test]
fn saved_recovery_rejects_missing_submissions_exhausted_budgets_and_repeated_evidence_routes() {
    for (case, action, expected) in [
        ("missing-submission", "retry_reviewer", "没有可重新审查的 Worker 提交"),
        ("exhausted", "retry_worker", "自动恢复次数已用完"),
        ("journal-full", "replan", "自动恢复记录已达上限"),
        ("evidence", "retry_worker", "交付缺口需要重新规划"),
        ("wrong-stage", "retry_worker", "planning or coverage recovery requires replan or wait"),
    ] {
        let (fixture, _, mut input) = setup();
        input["agent"]["max_agent_calls"] = json!(1);
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = task["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let mut state = agent_workflow::read(&run).unwrap();
        let mut report: Value = serde_json::from_slice(&fs::read(run.join("turns/000001/report.json")).unwrap()).unwrap();
        report["action"] = json!(action);
        report["plan"] = json!([]);
        report["task_id"] = json!("BUILD");
        report["candidate_id"] = json!(state.binding.candidate_id);
        report["requests"] = json!(["核对当前候选并重新规划验证步骤"]);
        state.pending = Some(report);
        state.pending_phase = Some(RunPhase::Recover);
        state.failed_stage = Some(RunPhase::Review);
        if case == "wrong-stage" {
            state.failed_stage = Some(RunPhase::Plan);
        }
        let mut checkpoint = open_run(&run, &state.binding).unwrap();
        checkpoint.phase = RunPhase::Recover;
        checkpoint.tasks = vec![serde_json::from_value(contract("BUILD", false)).unwrap()];
        if case == "evidence" {
            checkpoint.receipts.insert("/publication/check-gate".into(), json!({
                "binding":state.binding,"repository":"main","task_id":"BUILD","spec_version":null,
                "repairing":true,"attempts":2
            }));
        }
        if case == "exhausted" {
            let tree = git(&state.workspace, &["rev-parse","HEAD^{tree}"]);
            let key = auto_monitor_core::execution_evidence::digest(json!([tree,[]]).to_string().as_bytes());
            for reason in ["第一次恢复", "第二次恢复", "第三次恢复"] {
                auto_monitor_core::recovery::admit_retry(&run, &key, reason).unwrap();
            }
        } else if case == "journal-full" {
            for number in 0..64 {
                auto_monitor_core::recovery::admit_retry(&run, &format!("other-{number}"), "保留历史恢复").unwrap();
            }
        }
        save_run(&run, &checkpoint).unwrap();
        fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let after = agent_workflow::read(&run).unwrap();
        assert_eq!(after.calls, 1, "{case}");
        assert!(after.last_error.contains(expected), "{case}: {}", after.last_error);
        assert_eq!(open_run(&run, &after.binding).unwrap().phase, RunPhase::Recover);
        assert!(after.deliveries.iter().all(|row|row["kind"]!="accepted"));
    }
}

#[test]
fn codex_verification_starts_in_the_execution_directory_with_readonly_source() {
    for connection_mode in ["settings","cli"] {
    let (fixture, project, mut input) = setup();
    let wrapper = fixture.0.join("codex-adapter.py");
    let binary = fixture.0.join("role-child");
    fs::copy(std::env::current_exe().unwrap(), &binary).unwrap();
    let source = format!(
        r#"#!/usr/bin/python3
import json, os, pathlib, subprocess, sys
prompt=sys.stdin.read()
context=json.loads(prompt.split('本轮输入：',1)[1].splitlines()[0])
root=pathlib.Path(context['execution_root'])
args=sys.argv[1:]
if os.environ.get('AUTO_MONITOR_TEST_CODEX_STATE'):
    state=pathlib.Path(os.environ['CODEX_HOME'])
    (state/'startup-marker').write_text('ready')
    assert not (state/'auth.json').exists()
    assert not (state.parent/'peer.txt').is_symlink()
    try:
        (state.parent/'peer.txt').write_text('forbidden')
    except OSError:
        pass
    else:
        raise AssertionError('peer of Codex state directory is writable')
if {cli_mode}:
    assert os.environ.get('OPENAI_API_KEY')!='synthetic-task-codex-key'
    assert os.environ.get('OPENAI_BASE_URL')!='https://task-gateway.example/v1'
    assert 'model_provider="auto_monitor"' not in args,args
else:
    assert os.environ['OPENAI_API_KEY']=='synthetic-task-codex-key'
    assert os.environ['OPENAI_BASE_URL']=='https://task-gateway.example/v1'
    assert 'model_provider="auto_monitor"' in args,args
    assert 'model_providers.auto_monitor.requires_openai_auth=false' in args,args
    assert 'model_providers.auto_monitor.wire_api="responses"' in args,args
assert 'synthetic-task-codex-key' not in str(args)
if sys.platform == 'linux':
    if context['stage'] in ('execute', 'merge_execute') and not context['repair_only']:
        assert '--sandbox' not in args,args
        assert 'sandbox_mode="workspace-write"' in args,args
        assert 'default_permissions="auto-monitor-worker"' in args,args
        assert 'permissions.auto-monitor-worker={{extends=":workspace",network={{enabled=true}}}}' in args,args
        proxy=next(arg for arg in args if arg.startswith('features.network_proxy='))
        assert 'enabled=true' in proxy and 'domains={{}}' in proxy,proxy
        assert 'allow_upstream_proxy=false' in proxy,proxy
        assert 'allow_local_binding=false' in proxy,proxy
        assert 'sandbox_workspace_write.network_access=true' not in args,args
    else:
        assert args[args.index('--sandbox')+1]=='read-only',args
        assert not any(arg.startswith('default_permissions=') for arg in args),args
if context['stage']=='execute' and context['read_only']:
    assert pathlib.Path(args[args.index('-C')+1])==root,args
    assert context['command_directory']==str(root)
    assert (pathlib.Path(context['workspace'])/'app.txt').read_text()=='delivered'
    try:
        (pathlib.Path(context['workspace'])/'app.txt').write_text('forbidden')
    except OSError:
        pass
    else:
        raise AssertionError('verification source is writable')
else:
    assert context['command_directory']==context['workspace']
subprocess.run([{binary},'--ignored','--exact','role_child','--nocapture','--quiet','--',str(root/'context.json'),args[args.index('-o')+1]],check=True)
"#,
        binary = serde_json::to_string(&binary).unwrap(),
        cli_mode = if connection_mode=="cli" {"True"} else {"False"}
    );
    fs::write(&wrapper, source).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let role = json!({"program":wrapper,"provider":"codex","connection_mode":connection_mode});
    for name in ["worker", "reviewer", "referee"] {
        input["agent"][name] = role.clone();
    }
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    session.service_operation("agents-save", json!({"agents":[{"id":"codex","auth_mode":"api_key","api_key":"synthetic-task-codex-key","endpoint":"https://task-gateway.example/v1"}]})).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    let task = &session.list_tasks()[0];
    let stderr = || {
        fs::read_to_string(run.join(format!("turns/{:06}/stderr.log", state.calls)))
        .unwrap_or_default()
    };
    assert_eq!(task["status"], "Succeeded", "{task}\n{}", stderr());
    assert_eq!(state.calls, 6);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    assert!(!project.join(".agents").exists());
    }
}

#[test]
fn saved_plan_prose_types_resume_without_repeating_planning_or_changing_authority() {
    let (fixture, project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let original = run.join("turns/000001/report.json");
    let mut report: Value = serde_json::from_slice(&fs::read(&original).unwrap()).unwrap();
    for task in report["plan"].as_array_mut().unwrap() {
        task["inputs"] = json!([task["inputs"].clone(), "现有候选"]);
        task["outputs"] = json!([task["outputs"].clone()]);
        task["boundaries"] = task["boundaries"][0].clone();
        task["verification"] = task["verification"][0].clone();
    }
    let raw = serde_json::to_vec(&report).unwrap();
    fs::write(&original, &raw).unwrap();
    let mut state = agent_workflow::read(&run).unwrap();
    state.pending = Some(report.clone());
    state.pending_phase = Some(RunPhase::Plan);
    state.invalid_report = Some(report.clone());
    state.report_repairs = 2;
    state.last_error = "plan[0].inputs (BUILD): expected nonblank text".into();
    let mut checkpoint = open_run(&run, &state.binding).unwrap();
    checkpoint.phase = RunPhase::Plan;
    save_run(&run, &checkpoint).unwrap();
    fs::write(
        run.join("workflow.json"),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();
    session
        .task_operation(id, "budget", json!({"max_agent_calls":30}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, 6, "恢复保存计划不应重复规划或花费格式补审调用");
    assert!(after.pending.is_none());
    assert!(after.invalid_report.is_none());
    assert_eq!(fs::read(&original).unwrap(), raw, "保留模型原始报告");
    let worker_context: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000003/context.json")).unwrap()).unwrap();
    assert_eq!(worker_context["stage"], "execute");
    let normalized = &worker_context["task"];
    for field in [
        "id",
        "kind",
        "file",
        "edit_files",
        "test_files",
        "check_ids",
        "depends_on",
        "criterion_ids",
    ] {
        assert_eq!(normalized[field], report["plan"][0][field], "{field}");
    }
    assert_eq!(normalized["inputs"], "原始需求\n现有候选");
    assert_eq!(normalized["boundaries"], json!(["仅修改 app.txt"]));
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn invalid_nested_plan_field_is_repaired_by_the_original_reviewer() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("nested-plan-format-repair 保留原始派单和权限");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let run = data.join("native-runs").join(id);
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, 7, "原 Reviewer 修正一次后继续原业务闭环");
    let context: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000002/context.json")).unwrap()).unwrap();
    assert_eq!(context["stage"], "plan");
    assert_eq!(context["repair_only"], true);
    assert_eq!(context["invalid_report"]["plan"][0]["outputs"], false);
    assert!(context["report_error"]
        .as_str()
        .unwrap()
        .contains("plan[0].outputs"));
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn rejected_referee_reports_resume_with_a_new_readonly_repair_instead_of_replaying() {
    for (legacy_pending, repair_succeeds, already_valid) in [
        (true, true, false),
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let (fixture, project, mut input) = setup();
        input["agent"]["requirement"] = json!("rejected-referee-resume 保留原需求与候选");
        input["agent"]["max_agent_calls"] = json!(1);
        if !repair_succeeds {
            input["agent"]["referee"]["model"] = json!("keep-invalid");
        }
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session
            .create_task(serde_json::from_value(input).unwrap())
            .unwrap();
        let id = task["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let mut state = agent_workflow::read(&run).unwrap();
        let mut report: Value =
            serde_json::from_slice(&fs::read(run.join("turns/000001/report.json")).unwrap())
                .unwrap();
        report["action"] = json!("replan");
        report["task_id"] = json!("");
        report["candidate_id"] = json!(state.binding.candidate_id);
        report["plan"] = json!([]);
        report["requests"] = json!([]);
        if already_valid {
            report["requests"] = json!(["按当前候选重新规划，保留已有需求与成果"]);
        }
        let raw = serde_json::to_vec(&report).unwrap();
        fs::write(run.join("rejected-referee.json"), &raw).unwrap();
        state.pending = legacy_pending.then(|| report.clone());
        state.pending_phase = legacy_pending.then_some(RunPhase::Recover);
        state.invalid_report = Some(report.clone());
        state.report_repairs = 2;
        state.failed_stage = Some(RunPhase::Plan);
        state.last_error =
            "report-format: invalid report format: revise requires a concrete request".into();
        let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        checkpoint.phase = RunPhase::Recover;
        save_run(&state.checkpoint_directory, &checkpoint).unwrap();
        fs::write(
            run.join("workflow.json"),
            serde_json::to_vec(&state).unwrap(),
        )
        .unwrap();
        session
            .task_operation(id, "budget", json!({"max_agent_calls":30}))
            .unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let after = agent_workflow::read(&run).unwrap();
        let repair: Value =
            serde_json::from_slice(&fs::read(run.join("turns/000002/context.json")).unwrap())
                .unwrap();
        if already_valid {
            assert_eq!(
                repair["stage"], "plan",
                "已有效的保存报告应直接流转，不重复补审"
            );
        } else {
            assert_eq!(repair["stage"], "recover");
            assert_eq!(repair["repair_only"], true);
            assert_eq!(repair["invalid_report"], report);
        }
        assert_eq!(fs::read(run.join("rejected-referee.json")).unwrap(), raw);
        assert!(after.pending.is_none());
        if repair_succeeds {
            assert_eq!(
                session.list_tasks()[0]["status"],
                "Succeeded",
                "{}",
                session.list_tasks()[0]
            );
            assert_eq!(
                after.calls,
                if already_valid { 7 } else { 8 },
                "恢复应实际调用原 Referee 补齐报告，并继续完成原派单"
            );
            assert_eq!(
                fs::read_to_string(project.join("app.txt")).unwrap(),
                "delivered"
            );
        } else {
            assert_eq!(
                after.calls, 2,
                "补审仍失败时须有界等待，不得在同次恢复中无限调用"
            );
            assert_eq!(after.invalid_report, Some(report));
            assert!(after.last_error.contains("replan 报告缺少 requests"));
            session.start_task(id, |_| {}).unwrap().join().unwrap();
            let retried = agent_workflow::read(&run).unwrap();
            assert_eq!(
                retried.calls, 2,
                "格式修正耗尽后保持人工停止，重新启动不得重置额度"
            );
            assert!(open_run(&retried.checkpoint_directory, &retried.binding).unwrap()
                .receipts.contains_key("/managed/escalated"));
            assert!(retried.pending.is_none());
            assert!(!project.join("app.txt").exists());
        }
    }
}

#[test]
fn diverged_source_is_merged_and_independently_reverified_before_publication() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    fs::write(project.join("upstream.txt"), "independent source change").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "更新原分支"]);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(
        fs::read_to_string(project.join("upstream.txt")).unwrap(),
        "independent source change"
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    assert_eq!(state.calls, 8);
    assert_eq!(
        state
            .deliveries
            .iter()
            .filter(|r| r["kind"] == "accepted" && r["task_id"] == "BUILD")
            .count(),
        1
    );
    let context: Value = serde_json::from_slice(
        &fs::read(
            data.join("native-runs")
                .join(id)
                .join("turns/000005/context.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(context["stage"], "merge_execute");
}

#[test]
fn multiple_repositories_preserve_dependencies_budget_and_source_branches_on_resume() {
    let (fixture, project, mut input) = setup();
    let api = fixture.0.join("api");
    fs::create_dir(&api).unwrap();
    git(&api, &["init", "-b", "master"]);
    git(&api, &["config", "user.name", "测试"]);
    git(&api, &["config", "user.email", "test@localhost"]);
    fs::write(api.join("README.md"), "original\n").unwrap();
    git(&api, &["add", "."]);
    git(&api, &["commit", "-m", "初始化接口仓库"]);
    input["agent"]["repositories"] = json!({"api":api});
    input["agent"]["requirement"] =
        json!("multi-repository：先实现接口，再交付客户端集成，最终验证完整业务");
    input["agent"]["max_agent_calls"] = json!(4);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(&id);
    let paused = agent_workflow::read(&run).unwrap();
    assert_eq!(paused.calls, 4);
    assert!(api.join("app.txt").exists());
    assert!(!project.join("app.txt").exists());
    assert_eq!(
        paused
            .deliveries
            .iter()
            .filter(|row| row["kind"] == "accepted")
            .count(),
        1
    );
    // Recover a crash after the accepted API report advanced routing but before
    // its old input-tree receipt and outer pending report were cleared.
    let mut checkpoint = open_run(&paused.checkpoint_directory, &paused.binding).unwrap();
    checkpoint.receipts.insert(
        "/worker/input-tree".into(),
        json!(git(&api, &["rev-parse", "HEAD^{tree}"])),
    );
    save_run(&paused.checkpoint_directory, &checkpoint).unwrap();
    let mut interrupted = paused.clone();
    interrupted.pending = Some(
        serde_json::from_slice(&fs::read(run.join("turns/000004/report.json")).unwrap()).unwrap(),
    );
    interrupted.pending_phase = Some(RunPhase::Review);
    fs::write(
        run.join("workflow.json"),
        serde_json::to_vec(&interrupted).unwrap(),
    )
    .unwrap();
    drop(session);
    let session = Session::open(&data, &[], vec![]).unwrap();
    session
        .task_operation(&id, "budget", json!({"max_agent_calls":20}))
        .unwrap();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 8);
    assert_eq!(
        state
            .deliveries
            .iter()
            .filter(|row| row["kind"] == "accepted" && row["task_id"] == "API")
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(api.join("app.txt")).unwrap(),
        "delivered"
    );
    assert_eq!(
        fs::read_to_string(project.join("client.txt")).unwrap(),
        "uses delivered API"
    );
    assert_eq!(git(&api, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(git(&project, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert!(state
        .repository_workspaces
        .values()
        .all(|repo| !repo.workspace.exists()));
    let manifest = session
        .task_operation(&id, "delivery-manifest", json!({}))
        .unwrap();
    assert_eq!(manifest["repositories"].as_array().unwrap().len(), 2);
    assert_eq!(manifest["available"], true);
    assert_eq!(manifest["current"], true);
    assert!(manifest["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .any(|repo| repo["repository"] == "api" && repo["source_branch"] == "main"));
    assert_eq!(
        state
            .execution_receipts
            .iter()
            .filter(|receipt| receipt.repository_id == "api")
            .count(),
        1
    );
    session
        .task_operation(
            &id,
            "directions",
            json!({"text":"multi-repository：补充核对已交付业务"}),
        )
        .unwrap();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
}

#[test]
fn failed_additional_repository_setup_removes_only_its_new_pristine_primary_worktree() {
    let (fixture, project, mut input) = setup();
    let api = fixture.0.join("api");
    fs::create_dir(&api).unwrap();
    git(&api, &["init", "-b", "master"]);
    git(&api, &["config", "user.name", "测试"]);
    git(&api, &["config", "user.email", "test@localhost"]);
    fs::write(api.join("README.md"), "existing API\n").unwrap();
    git(&api, &["add", "."]);
    git(&api, &["commit", "-m", "保留现有接口项目"]);
    let data = fixture.0.join("data");
    let run = data.join("native-runs/task-1");
    let identity = auto_monitor_core::execution_evidence::digest(run.to_string_lossy().as_bytes());
    let collision = format!("auto-monitor/{}-task-1-api", &identity[..16]);
    git(&api, &["branch", &collision]);
    let primary = git(&project, &["worktree", "list", "--porcelain"]);
    let secondary = git(&api, &["for-each-ref", "--format=%(refname)"]);
    input["agent"]["repositories"] = json!({"api":api});
    let session = Session::open(&data, &[], vec![]).unwrap();
    assert!(session
        .create_task(serde_json::from_value(input).unwrap())
        .is_err());
    assert_eq!(git(&project, &["worktree", "list", "--porcelain"]), primary);
    assert_eq!(
        git(&api, &["for-each-ref", "--format=%(refname)"]),
        secondary
    );
    assert_eq!(
        fs::read_to_string(api.join("README.md")).unwrap(),
        "existing API\n"
    );
    assert!(session.list_tasks().is_empty());
}

#[test]
fn evolution_counts_changes_in_additional_repositories_before_stopping() {
    let (fixture, project, mut input) = setup();
    fs::write(project.join("app.txt"), "delivered").unwrap();
    fs::write(project.join("client.txt"), "uses delivered API").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "保留已有客户端实现"]);
    let api = fixture.0.join("api");
    fs::create_dir(&api).unwrap();
    git(&api, &["init", "-b", "master"]);
    git(&api, &["config", "user.name", "测试"]);
    git(&api, &["config", "user.email", "test@localhost"]);
    fs::write(api.join("README.md"), "original\n").unwrap();
    git(&api, &["add", "."]);
    git(&api, &["commit", "-m", "准备接口仓库"]);
    input["agent"]["repositories"] = json!({"api":api});
    input["agent"]["requirement"] = json!("multi-repository：补齐已有客户端所需的接口实现");
    let before = git(&project, &["rev-parse", "HEAD"]);
    let completed =
        auto_monitor_core::native_evolution::run(&fixture.0.join("data"), input, 3).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["history"].as_array().unwrap().len(), 2);
    assert_eq!(completed["calls"], 16);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    assert_eq!(
        fs::read_to_string(api.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn final_delivery_manifest_rejects_a_peer_repository_changed_after_review() {
    let (fixture, _project, mut input) = setup();
    let api = fixture.0.join("api");
    fs::create_dir(&api).unwrap();
    git(&api, &["init", "-b", "master"]);
    git(&api, &["config", "user.name", "测试"]);
    git(&api, &["config", "user.email", "test@localhost"]);
    fs::write(api.join("README.md"), "original\n").unwrap();
    git(&api, &["add", "."]);
    git(&api, &["commit", "-m", "准备接口仓库"]);
    input["agent"]["repositories"] = json!({"api":api});
    input["agent"]["requirement"] = json!("multi-repository：核对统一交付的所有仓库版本");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let run = data.join("native-runs").join(task["id"].as_str().unwrap());
    let control = std::sync::atomic::AtomicU8::new(0);
    let mut output = String::new();
    let outcome = agent_workflow::run(&run, &control, |stream, bytes| {
        if stream == "stdout" {
            output.push_str(&String::from_utf8_lossy(bytes));
            if output.contains("native-role-report-ready:review:VERIFY") {
                control.store(1, Ordering::Release);
            }
        }
    })
    .unwrap();
    assert!(matches!(outcome, agent_workflow::WorkflowOutcome::Paused));
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 8);
    let peer = state.repository_workspaces["api"].workspace.join("app.txt");
    fs::write(&peer, "changed after review").unwrap();
    control.store(0, Ordering::Release);
    let error = agent_workflow::run(&run, &control, |_, _| {})
        .err()
        .expect("a changed peer must not produce a complete manifest");
    assert!(error.contains("仓库 api"), "{error}");
    assert!(!run.join("delivery-manifest.json").exists());
    assert_eq!(fs::read_to_string(&peer).unwrap(), "changed after review");
    fs::write(peer, "delivered").unwrap();
    assert!(matches!(
        agent_workflow::run(&run, &control, |_, _| {}).unwrap(),
        agent_workflow::WorkflowOutcome::Complete
    ));
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 8);
    assert!(run.join("delivery-manifest.json").is_file());
}

#[test]
fn pre_repository_checkpoints_resume_without_resetting_calls_or_recreating_tasks() {
    let (fixture, project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(3);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    drop(session);
    let run = data.join("native-runs").join(&id);
    let path = run.join("workflow.json");
    let mut old: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("active_repository");
    old.as_object_mut().unwrap().remove("repository_workspaces");
    old["config"]
        .as_object_mut()
        .unwrap()
        .remove("repositories");
    for receipt in old["execution_receipts"].as_array_mut().unwrap() {
        receipt.as_object_mut().unwrap().remove("repository_id");
    }
    for row in old["deliveries"].as_array_mut().unwrap() {
        row.as_object_mut().unwrap().remove("repository");
    }
    fs::write(&path, old.to_string()).unwrap();
    let session = Session::open(&data, &[], vec![]).unwrap();
    session
        .task_operation(&id, "budget", json!({"max_agent_calls":6}))
        .unwrap();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 6);
    assert_eq!(state.repository_workspaces.len(), 1);
    assert_eq!(state.active_repository, "main");
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn cleanup_archives_declared_workspace_binaries_and_activation_uses_the_verified_copy() {
    let (fixture, project, mut input) = setup();
    fs::write(project.join(".gitignore"), "out/\n").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "登记临时构建输出目录"]);
    input["agent"]["requirement"] =
        json!("workspace-artifact：保留已验收原生程序并清理临时工作副本");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    let original = state.workspace.join("out/native-artifact");
    assert!(!state.workspace.exists());
    let manifest = session
        .task_operation(id, "delivery-manifest", json!({}))
        .unwrap();
    let rows = manifest["artifact_archive"].as_array().unwrap();
    let entry = rows
        .iter()
        .find(|entry| entry["original"] == original.to_string_lossy().as_ref())
        .unwrap();
    let archived = PathBuf::from(entry["path"].as_str().unwrap());
    assert!(archived.is_file());
    assert_eq!(rows.len(), 1, "unchanged binary should be archived once");
    let evaluation = session.task_operation(id, "history-evaluate", json!({})).unwrap();
    assert!(evaluation["deliveries"].as_array().unwrap().iter().flat_map(|row| row["checks"].as_array().unwrap()).any(|row| row["original_intact"] == false && row["evidence_intact"] == true), "历史评测须复用已核对摘要的封存副本");
    let destination = fixture.0.join("installed-program");
    fs::write(&destination, "previous program").unwrap();
    let activated = session
        .task_operation(
            id,
            "activate",
            json!({"source":original,"destination":destination}),
        )
        .unwrap();
    assert_eq!(
        activated["artifact_source"],
        archived.to_string_lossy().as_ref()
    );
    session.task_operation(id, "rollback", json!({})).unwrap();
    assert_eq!(
        fs::read_to_string(&destination).unwrap(),
        "previous program"
    );
    session
        .task_operation(
            id,
            "activate",
            json!({"source":archived,"destination":destination}),
        )
        .unwrap();
    session.task_operation(id, "rollback", json!({})).unwrap();
    fs::write(&archived, "tampered archived binary").unwrap();
    assert!(session
        .task_operation(
            id,
            "activate",
            json!({"source":original,"destination":destination})
        )
        .is_err());
    assert_eq!(fs::read_to_string(destination).unwrap(), "previous program");
}

#[test]
fn actual_merge_conflicts_return_to_planning_and_writable_worker() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    fs::write(project.join("app.txt"), "conflicting original change").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "原分支新增同名文件"]);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    assert_eq!(state.calls, 10);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let context: Value = serde_json::from_slice(
        &fs::read(
            data.join("native-runs")
                .join(id)
                .join("turns/000005/context.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(context["stage"], "plan");
    assert!(context["receipts"]["/publication/failure"]["conflicts"]
        .as_str()
        .unwrap()
        .contains("app.txt"));
}

#[test]
fn only_accepted_native_artifacts_can_activate_and_rollback_preserves_original() {
    let (fixture, _project, mut input) = setup();
    input["agent"]["requirement"] = json!("activation-artifact：交付并核对原生产物");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let artifact = data
        .join("native-runs")
        .join(id)
        .join("turns/000003/native-artifact");
    let destination = fixture.0.join("installed-program");
    fs::write(&destination, "previous version").unwrap();
    assert!(session
        .task_operation(
            id,
            "activate",
            json!({"source":"/usr/bin/true","destination":destination})
        )
        .is_err());
    let payload = json!({"source":artifact,"destination":destination});
    let installed = session
        .task_operation(id, "activate", payload.clone())
        .unwrap();
    assert_eq!(installed["status"], "installed");
    assert_eq!(
        session.task_operation(id, "activate", payload).unwrap(),
        installed
    );
    assert_eq!(
        fs::read(&artifact).unwrap(),
        fs::read(&destination).unwrap()
    );
    fs::write(&destination, "changed after activation").unwrap();
    assert!(session.task_operation(id, "rollback", json!({})).is_err());
    fs::copy(&artifact, &destination).unwrap();
    session.task_operation(id, "rollback", json!({})).unwrap();
    assert_eq!(
        fs::read_to_string(&destination).unwrap(),
        "previous version"
    );
    assert_eq!(
        session.task_operation(id, "rollback", json!({})).unwrap()["status"],
        "rolled_back"
    );
}

#[test]
fn deployment_approval_binds_the_release_recovers_installation_and_preserves_rollback() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("activation-artifact：交付并核对原生产物");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(&id);
    let source = run.join("turns/000003/native-artifact");
    let destination = fixture.0.join("approved-program");
    fs::write(&destination, "previous program").unwrap();
    let payload = json!({"source":source,"destination":destination,"target":"production-local-test"});
    assert_eq!(session.task_operation(&id, "deployment-status", json!({})).unwrap()["status"], "unconfigured");
    let requested = session.task_operation(&id, "deployment-request", payload.clone()).unwrap();
    assert_eq!(requested["status"], "pending");
    assert_eq!(session.task_operation(&id, "deployment-request", payload.clone()).unwrap(), requested);
    assert!(session.task_operation(&id, "activate", payload.clone()).is_err());
    let apply = json!({"request_id":requested["id"]});
    assert!(session.task_operation(&id, "deployment-apply", apply.clone()).is_err());
    assert!(session.task_operation(&id, "deployment-decide", json!({"request_id":"stale","decision":"approve","actor":"reviewer"})).is_err());
    session.task_operation(&id, "deployment-decide", json!({"request_id":requested["id"],"decision":"approve","actor":"release-reviewer"})).unwrap();
    drop(session);
    let session = Session::open(&data, &[], vec![]).unwrap();
    assert_eq!(session.task_operation(&id, "deployment-status", json!({})).unwrap()["status"], "approved");
    fs::write(&destination, "concurrent edit").unwrap();
    assert!(session.task_operation(&id, "deployment-apply", apply.clone()).unwrap_err().contains("审批后发生变化"));
    let mut not_started = session.task_operation(&id, "deployment-status", json!({})).unwrap();
    not_started["status"] = json!("deploying");
    fs::write(run.join("deployment-approval.json"), serde_json::to_vec(&not_started).unwrap()).unwrap();
    assert!(session.task_operation(&id, "deployment-apply", apply.clone()).unwrap_err().contains("外部修改"));
    assert_eq!(fs::read_to_string(&destination).unwrap(), "concurrent edit");
    assert!(!run.join("activation.json").exists());
    fs::write(&destination, "previous program").unwrap();
    let installed = session.task_operation(&id, "deployment-apply", apply.clone()).unwrap();
    assert_eq!(installed["status"], "deployed");
    assert_eq!(session.task_operation(&id, "deployment-apply", apply.clone()).unwrap(), installed);
    assert_eq!(session.task_operation(&id, "deployment-request", payload).unwrap(), installed);
    // Simulate replacement-before-approval-journal interruption; the native
    // activation receipt must reconcile without replacing the original backup.
    let mut interrupted = installed.clone();
    interrupted["status"] = json!("deploying");
    fs::write(run.join("deployment-approval.json"), serde_json::to_vec(&interrupted).unwrap()).unwrap();
    assert_eq!(session.task_operation(&id, "deployment-apply", apply.clone()).unwrap()["status"], "deployed");
    assert_eq!(session.task_operation(&id, "deployment-rollback", apply.clone()).unwrap()["status"], "rolled_back");
    assert_eq!(fs::read_to_string(&destination).unwrap(), "previous program");
    assert_eq!(session.task_operation(&id, "deployment-rollback", apply).unwrap()["status"], "rolled_back");
    let audit = session.task_operation(&id, "history-evaluate", json!({})).unwrap();
    assert_eq!(audit["fresh_execution"], false);
    assert_eq!(audit["invalid_reports"], 0);
    assert_eq!(audit["measured_turns"], agent_workflow::read(&run).unwrap().calls);
    assert!(audit["deliveries"].as_array().unwrap().iter().all(|row| row["commit_tree_matches"] == true && row["in_source_branch"] == true));
    let context = run.join("turns/000003/context.json");
    let report = run.join("turns/000003/report.json");
    let original = fs::read(&report).unwrap();
    fs::write(&report, "invalid").unwrap();
    assert_eq!(session.task_operation(&id, "history-evaluate", json!({})).unwrap()["invalid_reports"], 1);
    assert_eq!(fs::read(&report).unwrap(), b"invalid", "评测不能修正或执行历史报告");
    fs::write(&report, original).unwrap();
    fs::remove_file(context).unwrap();
    assert_eq!(session.task_operation(&id, "history-evaluate", json!({})).unwrap()["unmeasured_turns"], 1);
    fs::write(run.join("turns/ordinary-file"), "not a turn").unwrap();
    let unknown = run.join("turns/unsupported");
    fs::create_dir(&unknown).unwrap();
    fs::write(unknown.join("context.json"), r#"{"stage":"future-stage"}"#).unwrap();
    fs::write(unknown.join("report.json"), "{}").unwrap();
    assert_eq!(session.task_operation(&id, "history-evaluate", json!({})).unwrap()["unmeasured_turns"], 2);
}

#[test]
fn cancelled_deployment_requires_a_new_approval_and_detects_artifact_and_candidate_changes() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("activation-artifact：交付并核对原生产物");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let source = run.join("turns/000003/native-artifact");
    let destination = fixture.0.join("program");
    let payload = json!({"source":source,"destination":destination,"target":"local-test"});
    let first = session.task_operation(id, "deployment-request", payload.clone()).unwrap();
    session.task_operation(id, "deployment-decide", json!({"request_id":first["id"],"decision":"cancel","actor":"user"})).unwrap();
    assert!(session.task_operation(id, "deployment-apply", json!({"request_id":first["id"]})).is_err());
    let second = session.task_operation(id, "deployment-request", payload).unwrap();
    assert_ne!(first["id"], second["id"]);
    assert!(run.join("deployment-history").join(format!("{}.json",first["id"].as_str().unwrap())).is_file());
    let artifact = fs::read(&source).unwrap();
    fs::write(&source, "tampered").unwrap();
    let approval = json!({"request_id":second["id"],"decision":"approve","actor":"reviewer"});
    assert!(session.task_operation(id, "deployment-decide", approval.clone()).unwrap_err().contains("部署产物已变化"));
    fs::write(&source, artifact).unwrap();
    let mut state = agent_workflow::read(&run).unwrap();
    state.binding.input_revision.push_str("changed");
    fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    assert!(session.task_operation(id, "deployment-decide", approval.clone()).unwrap_err().contains("部署候选或验收记录已变化"));
    state.binding.input_revision.truncate(state.binding.input_revision.len()-"changed".len());
    fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    fs::write(state.config.cwd.join(".auto-monitor-pipeline.json"), r#"{"version":1,"required_checks":["tests"]}"#).unwrap();
    assert!(session.task_operation(id, "deployment-decide", approval).unwrap_err().contains("流水线策略已新增"));
    assert!(!destination.exists());
}

#[test]
fn legacy_activation_backup_cannot_be_claimed_by_a_new_deployment_approval() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("activation-artifact：交付并核对原生产物");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    assert!(session.task_operation(id, "publication-queue", json!({})).unwrap()["position"].is_null());
    assert!(session.task_operation(id, "deployment-request", json!({})).unwrap_err().contains("已完成独立验收"));
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let source = run.join("turns/000003/native-artifact");
    let destination = fixture.0.join("program");
    fs::write(&destination, "original before legacy activation").unwrap();
    let release = json!({"source":source,"destination":destination,"target":"local-production"});
    let state = agent_workflow::read(&run).unwrap();
    let completed = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    let mut interrupted_checkpoint = completed.clone();
    interrupted_checkpoint.phase = RunPhase::Review;
    save_run(&state.checkpoint_directory, &interrupted_checkpoint).unwrap();
    assert!(session.task_operation(id, "deployment-request", release.clone()).unwrap_err().contains("等待任务完成全部验收"));
    save_run(&state.checkpoint_directory, &completed).unwrap();
    session.task_operation(id, "activate", release.clone()).unwrap();
    let request = session.task_operation(id, "deployment-request", release.clone()).unwrap();
    let decide = |request: &Value| json!({"request_id":request["id"],"decision":"approve","actor":"reviewer"});
    session.task_operation(id, "deployment-decide", decide(&request)).unwrap();
    let apply = json!({"request_id":request["id"]});
    assert!(session.task_operation(id, "deployment-apply", apply.clone()).unwrap_err().contains("备份不属于本次审批"));
    assert_eq!(fs::read(&destination).unwrap(), fs::read(&source).unwrap());
    assert_eq!(session.task_operation(id, "deployment-status", json!({})).unwrap()["status"], "deploying");
    let mut another = release.clone();
    another["target"] = json!("another-production");
    assert!(session.task_operation(id, "deployment-request", another).unwrap_err().contains("原部署尚待恢复"));
    session.task_operation(id, "deployment-rollback", apply).unwrap();
    assert_eq!(fs::read_to_string(&destination).unwrap(), "original before legacy activation");
    let retry = session.task_operation(id, "deployment-request", release).unwrap();
    assert_ne!(request["id"], retry["id"]);
    session.task_operation(id, "deployment-decide", decide(&retry)).unwrap();
    assert_eq!(session.task_operation(id, "deployment-apply", json!({"request_id":retry["id"]})).unwrap()["status"], "deployed");
    let context = run.join("turns/000001/context.json");
    let context_bytes = fs::read(&context).unwrap();
    fs::write(&context, "invalid context").unwrap();
    assert!(session.task_operation(id, "history-evaluate", json!({})).is_err());
    fs::write(&context, context_bytes).unwrap();
    let wrappers = fixture.0.join("git-wrapper");
    fs::create_dir(&wrappers).unwrap();
    let wrapper = wrappers.join("git");
    fs::write(&wrapper, "#!/bin/sh\nprintf ' ' >> \"$AM_EVALUATION_WORKFLOW\"\nexec /usr/bin/git \"$@\"\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let original = fs::read(run.join("workflow.json")).unwrap();
    let observed = Command::new(std::env::current_exe().unwrap()).args(["--ignored","--exact","history_evaluation_child","--nocapture","--"]).arg(&run).env("PATH",format!("{}:/usr/bin:/bin",wrappers.display())).env("AM_EVALUATION_WORKFLOW",run.join("workflow.json")).output().unwrap();
    assert!(observed.status.success(), "{}\n{}",String::from_utf8_lossy(&observed.stdout),String::from_utf8_lossy(&observed.stderr));
    assert_ne!(fs::read(run.join("workflow.json")).unwrap(), original);
    fs::write(run.join("workflow.json"), original).unwrap();
}

#[test]
#[ignore = "由父测试驱动只读历史评测子进程"]
fn history_evaluation_child() {
    let run = std::env::args_os().last().unwrap();
    assert!(auto_monitor_core::history_evaluation::evaluate(Path::new(&run)).unwrap_err().contains("工作流在历史评测期间发生变化"));
}

#[test]
fn queued_publication_reopens_without_repeating_the_accepted_assignment() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = created["id"].as_str().unwrap().to_owned();
    let before = git(&project, &["rev-parse","HEAD"]);
    let lock = fs::OpenOptions::new().write(true).create(true).truncate(false).open(project.join(".git/auto-monitor-publication.lock")).unwrap();
    lock.lock().unwrap();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(&id);
    let waiting = agent_workflow::read(&run).unwrap();
    assert_eq!(waiting.pending.as_ref().unwrap()["action"], "accept");
    assert_eq!(waiting.pending_phase, Some(RunPhase::Review));
    assert_eq!(session.task_operation(&id,"publication-queue",json!({})).unwrap()["position"],1);
    assert_eq!(git(&project, &["rev-parse","HEAD"]), before);
    assert!(!project.join("app.txt").exists());
    drop(session);
    lock.unlock().unwrap();
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    reopened.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(reopened.list_tasks()[0]["status"], "Succeeded");
    let completed = agent_workflow::read(&run).unwrap();
    let following: Vec<_> = (waiting.calls+1..=completed.calls).map(|call| {
        let context: Value = serde_json::from_slice(&fs::read(run.join("turns").join(format!("{call:06}/context.json"))).unwrap()).unwrap();
        (context["stage"].as_str().unwrap().to_owned(),context["task"]["id"].as_str().unwrap().to_owned())
    }).collect();
    assert_eq!(following, [("execute".to_owned(),"VERIFY".to_owned()),("review".to_owned(),"VERIFY".to_owned())], "续接只执行尚未完成的最终验收，不重做 BUILD 的 Worker 或 Reviewer");
    assert_eq!(completed.deliveries.iter().filter(|row| row["kind"]=="accepted" && row["task_id"]=="BUILD").count(),1);
    assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
    assert!(reopened.task_operation(&id,"publication-queue",json!({})).unwrap()["position"].is_null());
}

#[test]
fn rust_cache_reuse_does_not_dirty_projects_without_target_ignore_rules() {
    let (fixture, project, input) = setup();
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname='cache-test'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::create_dir(project.join("src")).unwrap();
    fs::write(project.join("src/lib.rs"), "pub fn value()->u8{1}\n").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "准备没有忽略配置的 Rust 项目"]);
    let session = Session::open(&fixture.0.join("data"), &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    session
        .start_task(task["id"].as_str().unwrap(), |_| {})
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert!(git(&project, &["status", "--porcelain"]).is_empty());
    let entries = fs::read_dir(project.join("target/auto-monitor-shared"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().unwrap().is_dir())
        .count();
    assert_eq!(
        entries, 1,
        "all six roles should reuse a single toolchain cache"
    );
}

#[test]
fn evolution_reuses_its_checkpoint_and_cumulative_budget_across_cycles() {
    let (fixture, project, mut input) = setup();
    let data = fixture.0.join("data");
    input["agent"]["max_agent_calls"] = json!(3);
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 3).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 3);
    assert_eq!(paused["current"]["task_id"], "task-1");
    input["agent"]["max_agent_calls"] = json!(20);
    let completed = auto_monitor_core::native_evolution::run(&data, input.clone(), 3).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(
        completed["history"].as_array().unwrap().len(),
        2,
        "stop when independent verification finds no further source change"
    );
    assert_eq!(completed["calls"], 12);
    assert_eq!(completed["history"][1]["calls"], 12);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let reopened = auto_monitor_core::native_evolution::run(&data, input, 3).unwrap();
    assert_eq!(reopened["calls"], 12);
    assert_eq!(
        Session::inspect(&data).unwrap().as_array().unwrap().len(),
        2
    );
}

#[test]
fn only_a_genuinely_empty_repository_gets_an_initial_parallel_task_baseline() {
    let (fixture, project, input) = setup();
    fs::remove_dir_all(project.join(".git")).unwrap();
    fs::remove_file(project.join("README.md")).unwrap();
    git(&project, &["init", "-b", "master"]);
    git(&project, &["config", "user.name", "测试"]);
    git(&project, &["config", "user.email", "test@localhost"]);
    let session = Session::open(&fixture.0.join("data"), &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input.clone()).unwrap())
        .unwrap();
    session
        .start_task(created["id"].as_str().unwrap(), |_| {})
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(
        git(&project, &["symbolic-ref", "--short", "HEAD"]),
        "main"
    );
    assert_eq!(git(&project, &["ls-tree", "--name-only", "master"]), "");
    let unfinished = fixture.0.join("unfinished");
    fs::create_dir(&unfinished).unwrap();
    git(&unfinished, &["init", "-b", "main"]);
    fs::write(unfinished.join("user.txt"), "must preserve").unwrap();
    let mut input = input;
    input["agent"]["cwd"] = json!(unfinished);
    assert!(session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap_err()
        .contains("首次 Git 提交"));
    assert_eq!(
        fs::read_to_string(unfinished.join("user.txt")).unwrap(),
        "must preserve"
    );
    assert!(git(&unfinished, &["for-each-ref", "--format=%(refname)"]).is_empty());
}

#[test]
fn reviewer_acceptance_without_original_check_evidence_does_not_merge_source() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("publication-proof-once：补齐真实检查证据后合并");
    input["agent"]["max_agent_calls"] = json!(4);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let original = git(&project, &["rev-parse", "HEAD"]);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), original);
    assert!(!project.join("app.txt").exists());
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    assert!(state.deliveries.iter().all(|row| row["kind"] != "accepted"));
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(
        checkpoint.phase, RunPhase::Execute);
    assert_eq!(
        checkpoint.receipts["/publication/check-gate"]["artifacts_intact"],
        false
    );
    // 模拟发布门禁已保存、工作流尚未来得及消费 Reviewer 报告的重启现场。
    let mut interrupted = state;
    interrupted.pending = Some(checkpoint.receipts["/publication/check-gate"]["review"].clone());
    interrupted.pending_phase = Some(RunPhase::Review);
    fs::write(
        run.join("workflow.json"),
        serde_json::to_vec(&interrupted).unwrap(),
    )
    .unwrap();
    drop(session);
    let session = Session::open(&data, &[], vec![]).unwrap();
    session
        .task_operation(id, "budget", json!({"max_agent_calls":20}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let completed = agent_workflow::read(&run).unwrap();
    assert_eq!(completed.calls, 8);
    let repair: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000005/context.json")).unwrap()).unwrap();
    assert_eq!(repair["stage"], "execute");
    assert_eq!(repair["read_only"], true);
    let builds: Vec<_> = completed
        .deliveries
        .iter()
        .filter(|row| row["kind"] == "candidate" && row["task_id"] == "BUILD")
        .collect();
    assert_eq!(builds.len(), 2);
    assert_eq!(builds[0]["tree"], builds[1]["tree"]);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn changed_source_during_evidence_collection_is_rejected_and_user_edits_are_preserved() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("publication-proof-once：补证期间保护候选");
    input["agent"]["max_agent_calls"] = json!(4);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let before = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&before.checkpoint_directory, &before.binding).unwrap();
    assert_eq!(checkpoint.receipts["/publication/check-gate"]["repairing"], true);
    let note = before.workspace.join("operator-note.txt");
    fs::write(&note, "用户在补证开始前保存的改动").unwrap();
    session.task_operation(id, "budget", json!({"max_agent_calls":5})).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let after = agent_workflow::read(&run).unwrap();
    assert!(after.last_error.contains("补证期间候选源码发生变化"), "{}", after.last_error);
    assert!(after.deliveries.iter().all(|row| row["kind"] != "accepted"));
    assert_eq!(fs::read_to_string(note).unwrap(), "用户在补证开始前保存的改动");
    assert!(!project.join("app.txt").exists());
}

#[test]
fn source_publication_lock_defers_acceptance_without_repeating_review() {
    let (fixture, project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(3);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let before = git(&project, &["rev-parse", "HEAD"]);
    let lock = fs::OpenOptions::new().write(true).create(true).truncate(false)
        .open(project.join(".git/auto-monitor-publication.lock")).unwrap();
    lock.lock().unwrap();
    session.task_operation(id, "budget", json!({"max_agent_calls":20})).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let waiting = agent_workflow::read(&run).unwrap();
    assert_eq!(waiting.calls, 4, "{}", waiting.last_error);
    assert!(waiting.last_error.contains("发布"), "{}", waiting.last_error);
    assert!(waiting.pending.is_some(), "保留已审核报告");
    assert!(waiting.deliveries.iter().all(|row| row["kind"] != "accepted"));
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    drop(lock);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let completed = agent_workflow::read(&run).unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded", "{}", completed.last_error);
    assert_eq!(completed.calls, 6, "释放锁后不重新调用当前 Reviewer");
    assert_eq!(git(&project, &["show", "HEAD:app.txt"]), "delivered");
}

#[test]
fn git_ref_lock_failure_preserves_the_publish_intent_and_resumes_the_same_review() {
    let (fixture, project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(3);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let before = git(&project, &["rev-parse", "HEAD"]);
    let lock = project.join(".git/refs/heads/main.lock");
    fs::write(&lock, "其他发布进程持有的引用锁").unwrap();
    session.task_operation(id, "budget", json!({"max_agent_calls":4})).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let blocked = agent_workflow::read(&run).unwrap();
    assert!(blocked.last_error.contains("引用已变化或被占用"), "{}", blocked.last_error);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    assert!(run.join("source-publication.json").is_file());
    assert!(blocked.deliveries.iter().all(|row| row["kind"] != "accepted"));
    fs::remove_file(lock).unwrap();
    session.task_operation(id, "budget", json!({"max_agent_calls":20})).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded", "{}", session.list_tasks()[0]);
    let recovered = agent_workflow::read(&run).unwrap();
    assert_eq!(recovered.calls, 6);
    assert!(!run.join("source-publication.json").exists());
    assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
}

#[test]
fn unfinished_clean_merge_transaction_is_recovered_before_applying_new_budget() {
    let (fixture, project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(4);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    fs::write(project.join("upstream.txt"), "source update").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "更新原分支"]);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    assert!(state.merge_verification.is_some());
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    let before = state.merge_verification.as_ref().unwrap()["candidate_commit"].clone();
    let commit = git(&state.workspace, &["rev-parse", "HEAD"]);
    // Reproduce a process exit after the managed checkout changed but before its
    // successor checkpoint was saved. The saved original report remains intact.
    fs::write(
        run.join("merge-transaction.json"),
        json!({"workflow":state,"checkpoint":checkpoint,"before":before,"commit":commit})
            .to_string(),
    )
    .unwrap();
    fs::remove_dir_all(&state.checkpoint_directory).unwrap();
    session
        .task_operation(id, "budget", json!({"max_agent_calls":20}))
        .unwrap();
    assert!(!run.join("merge-transaction.json").exists());
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 8);
    assert_eq!(
        fs::read_to_string(project.join("upstream.txt")).unwrap(),
        "source update"
    );
}

#[test]
fn reviewer_revision_reaches_worker_with_its_original_request_and_candidate() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("review-revision-once：根据独立审查反馈实际修正交付内容");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered-v2"
    );
    let directory = data.join("native-runs").join(id);
    let saved = agent_workflow::read(&directory).unwrap();
    assert_eq!(saved.calls, 8);
    let context: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("turns/000005/context.json")).unwrap())
            .unwrap();
    assert_eq!(
        context["receipts"]["/review/BUILD"]["requests"][0],
        "将 app.txt 实际结果修正为 delivered-v2，并重新验证"
    );
    assert!(context["skills"]
        .as_array()
        .unwrap()
        .iter()
        .any(|skill| skill["name"] == "task-recovery"));
}

#[test]
fn pause_after_captured_worker_result_defers_review_without_reexecuting_worker() {
    use auto_monitor_core::console_session::ModuleEvent;
    use std::sync::{atomic::AtomicBool, Arc};
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    let paused = Arc::new(AtomicBool::new(false));
    let once = paused.clone();
    let controller = session.clone();
    let target = id.clone();
    session
        .start_task(&id, move |event| {
            if let ModuleEvent::Output { bytes, .. } = event.event {
                if String::from_utf8_lossy(&bytes).contains("native-worker-evidence-saved")
                    && !once.swap(true, Ordering::SeqCst)
                {
                    controller.control_task(&target, "pause").unwrap();
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Paused");
    let directory = data.join("native-runs").join(&id);
    let saved = agent_workflow::read(&directory).unwrap();
    assert_eq!(saved.calls, 3);
    assert!(saved.pending.is_some());
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded");
    assert_eq!(agent_workflow::read(&directory).unwrap().calls, 6);
}

#[test]
fn real_execution_failure_is_forwarded_to_referee_before_retrying_the_worker() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("role-failure-once metered-usage 后完成原派单");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let directory = data.join("native-runs").join(id);
    let saved = agent_workflow::read(&directory).unwrap();
    assert_eq!(saved.calls, 8);
    assert_eq!(saved.provider_usage.tokens, 96);
    assert_eq!(saved.provider_usage.unknown_token_turns, 0);
    assert_eq!(saved.provider_usage.cost_usd, 0.16);
    let context: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("turns/000004/context.json")).unwrap())
            .unwrap();
    assert_eq!(context["stage"], "recover");
    assert_eq!(context["failed_stage"], "execute");
    assert_eq!(context["skills"][0]["name"], "task-recovery");
    assert!(context["report_error"]
        .as_str()
        .unwrap()
        .contains("角色执行失败"));
}

#[test]
fn malformed_worker_report_is_repaired_readonly_without_repeating_implementation() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("实现交付并检验 malformed-report 恢复");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    let execution: Value = serde_json::from_slice(
        &fs::read(
            data.join("native-runs")
                .join(id)
                .join("turns/000003/execution.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(execution["exit_code"], 0);
    assert_eq!(
        execution["transport_retryable"], false,
        "成功退出后的报告修正不得重做实施"
    );
    assert_eq!(state.calls, 7);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn invalid_or_absent_reports_exhaust_two_repairs_and_wait_for_human_without_arbitration() {
    for model in ["null-report", "missing-report", "large-report", "bad-json"] {
        let (fixture, project, mut input) = setup();
        input["agent"]["requirement"] = json!("always-invalid-report 保留现场等待人工");
        input["agent"]["reviewer"]["model"] = json!(model);
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = task["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let state = agent_workflow::read(&run).unwrap();
        assert_eq!(state.calls, 3, "一次初始调用及两次格式修正：{}", state.last_error);
        assert_eq!(state.report_repairs, 2);
        assert!(state.last_error.starts_with("report-format:"));
        assert!(state.invalid_report.is_some());
        let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        assert_eq!(checkpoint.phase, RunPhase::Plan);
        assert!(checkpoint.receipts.contains_key("/managed/escalated"));
        assert!(!project.join("app.txt").exists());
        let before = git(&project, &["rev-parse", "HEAD"]);
        let outcome = agent_workflow::run(&run, &std::sync::atomic::AtomicU8::new(0), |_, _| {}).unwrap();
        assert!(matches!(outcome, agent_workflow::WorkflowOutcome::Waiting(_)));
        assert_eq!(agent_workflow::read(&run).unwrap().calls, 3);
        assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
        let draft = session.task_operation(id, "report-draft", json!({})).unwrap();
        let context: Value = serde_json::from_slice(&fs::read(run.join("turns/000001/context.json")).unwrap()).unwrap();
        let mut corrected = context["report_template"].clone();
        corrected["action"] = json!("wait");
        corrected["summary"] = json!("人工已检查，等待补充需求");
        corrected["wait_condition"] = json!("用户补充可执行验收标准后继续");
        session.task_operation(id, "retry-report", json!({"report":corrected,"revision":draft["revision"]})).unwrap();
        let corrected_state = agent_workflow::read(&run).unwrap();
        let corrected_checkpoint = open_run(&corrected_state.checkpoint_directory, &corrected_state.binding).unwrap();
        assert!(!corrected_checkpoint.receipts.contains_key("/managed/escalated"));
        agent_workflow::run(&run, &std::sync::atomic::AtomicU8::new(0), |_, _| {}).unwrap();
        let resumed = agent_workflow::read(&run).unwrap();
        assert_eq!(resumed.calls, 3, "人工修正直接消费已保存报告");
        assert_eq!(open_run(&resumed.checkpoint_directory, &resumed.binding).unwrap().phase, RunPhase::Waiting);
    }
}
#[test]
fn configured_codex_state_directory_is_writable_in_native_role() {
    let (fixture, _, _) = setup();
    let home = fixture.0.join("codex-state");
    fs::create_dir(&home).unwrap();
    let peer = fixture.0.join("peer.txt");
    fs::write(&peer, "original").unwrap();
    let result = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "codex_verification_starts_in_the_execution_directory_with_readonly_source"])
        .env("CODEX_HOME", &home)
        .env("AUTO_MONITOR_TEST_CODEX_STATE", "1")
        .output().unwrap();
    assert!(result.status.success(), "{}\n{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
    assert_eq!(fs::read_to_string(home.join("startup-marker")).unwrap(), "ready");
    assert_eq!(fs::read_to_string(peer).unwrap(), "original");
}

#[test]
fn configured_codex_state_directory_cannot_overlap_candidate_or_task_data() {
    if std::env::var_os("AUTO_MONITOR_TEST_CODEX_OVERLAP").is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "configured_codex_state_directory_cannot_overlap_candidate_or_task_data"])
            .env("AUTO_MONITOR_TEST_CODEX_OVERLAP", "1")
            .output().unwrap();
        assert!(result.status.success(), "{}\n{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
        return;
    }
    let (fixture, project, mut input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    input["agent"]["reviewer"] = json!({"provider":"codex","program":"/usr/bin/false"});
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let original = agent_workflow::read(&run).unwrap();
    let alias = fixture.0.join("state-alias");
    std::os::unix::fs::symlink(&data, &alias).unwrap();
    let public_state = fixture.0.join("public-state");
    fs::create_dir(&public_state).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&public_state, fs::Permissions::from_mode(0o777)).unwrap();
    let overlaps = "须独立于项目源码";
    let invalid = [
        (project.as_path(), overlaps),
        (original.workspace.as_path(), overlaps),
        (alias.as_path(), overlaps),
        (fixture.0.as_path(), overlaps),
        (Path::new("relative-state"), "须为已存在的绝对目录"),
        (public_state.as_path(), "禁止其他用户写入"),
    ];
    for (index, (home, detail)) in invalid.into_iter().enumerate() {
        // This test owns its process. The previous role thread is joined before changing the environment.
        unsafe { std::env::set_var("CODEX_HOME", home); }
        let outcome = agent_workflow::run(&run, &std::sync::atomic::AtomicU8::new(0), |_, _| {}).unwrap();
        assert!(matches!(outcome, agent_workflow::WorkflowOutcome::Waiting(ref reason) if reason.contains(detail)));
        let state = agent_workflow::read(&run).unwrap();
        assert_eq!(state.binding, original.binding);
        assert_eq!(state.calls, index as u64 + 1);
        assert_eq!(open_run(&state.checkpoint_directory, &state.binding).unwrap().phase, RunPhase::Plan);
        assert!(!run.join(format!("turns/{:06}/stdout.log", state.calls)).exists());
    }
}

#[test]
fn codex_readonly_startup_failure_waits_in_the_original_stage() {
    use std::os::unix::fs::PermissionsExt;

    let (fixture, project, mut input) = setup();
    let wrapper = fixture.0.join("codex-startup");
    fs::write(&wrapper, "#!/bin/sh\nprintf '%s\\n' 'Error: failed to initialize in-process app-server client: Read-only file system (os error 30)' >&2\nexit 1\n").unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    input["agent"]["reviewer"] = json!({"provider":"codex","program":wrapper});
    input["agent"]["max_agent_calls"] = json!(2);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let original = git(&project, &["rev-parse", "HEAD"]);
    session.start_task(id, |_| {}).unwrap().join().unwrap();

    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(checkpoint.phase, RunPhase::Plan);
    assert_eq!(state.calls, 1);
    assert_eq!(checkpoint.budget.used["calls"], 1);
    assert_eq!(state.failed_stage, None);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), original);
    let first = run.join("turns/000001");
    assert!(fs::read_to_string(first.join("stderr.log")).unwrap().contains("Read-only file system"));
    let execution: Value = serde_json::from_slice(&fs::read(first.join("execution.json")).unwrap()).unwrap();
    assert_eq!(execution["configuration_error"], "codex_readonly_startup");
    assert_eq!(execution["filesystem"]["source_read_only"], true);
    assert_eq!(execution["filesystem"]["candidate_unchanged"], true);
    let status = agent_workflow::progress(&run).unwrap();
    assert_eq!(status["recovery_wait"]["status"], "waiting");
    assert_eq!(status["recovery_wait"]["probe"]["kind"], "configuration_changed");
    assert_eq!(status["recovery_wait"]["resume_phase"], "plan");
    assert_eq!(status["recovery_wait"]["expected_calls"], 1);
}

#[test]
fn native_session_runs_real_roles_publishes_and_reopens_without_python() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let directory = data.join("native-runs").join(id);
    let state = agent_workflow::read(&directory).unwrap();
    assert_eq!(state.calls, 6);
    for (call, expected) in [
        (1, "task-decomposition"),
        (2, "task-decomposition"),
        (4, "review-evidence"),
        (5, "task-recovery"),
        (6, "review-evidence"),
    ] {
        let turn = directory.join("turns").join(format!("{call:06}"));
        let actual: Value =
            serde_json::from_slice(&fs::read(turn.join("context.json")).unwrap()).unwrap();
        assert!(
            actual["skills"]
                .as_array()
                .unwrap()
                .iter()
                .any(|skill| skill["name"] == expected),
            "turn {call}: {}",
            actual["skills"]
        );
        let prompt = fs::read_to_string(turn.join("prompt.md")).unwrap();
        let (_, input) = prompt.split_once("本轮输入：").unwrap();
        let input: Value = serde_json::from_str(input.lines().next().unwrap()).unwrap();
        assert_eq!(input["skills"], actual["skills"]);
    }
    assert_eq!(
        state
            .deliveries
            .iter()
            .filter(|row| row["kind"] == "accepted")
            .count(),
        2
    );
    assert_eq!(
        open_run(&state.checkpoint_directory, &state.binding)
            .unwrap()
            .phase,
        RunPhase::Done
    );
    assert!(!state.workspace.join("reviewer-must-not-write").exists());
    assert!(git(&project, &["log", "-1", "--pretty=%s"]).starts_with("交付原生任务"));
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    assert_eq!(reopened.list_tasks()[0]["status"], "Succeeded");
}
#[test]
fn budget_stop_keeps_saved_submission_and_resume_never_reexecutes_worker() {
    let (fixture, project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(3);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Failed");
    assert!(!project.join("app.txt").exists());
    let dir = data.join("native-runs").join(id);
    let saved = agent_workflow::read(&dir).unwrap();
    assert_eq!(saved.calls, 3);
    assert_eq!(
        open_run(&saved.checkpoint_directory, &saved.binding)
            .unwrap()
            .phase,
        RunPhase::Review
    );
    assert_eq!(
        fs::read_to_string(saved.workspace.join("app.txt")).unwrap(),
        "delivered"
    );
    // Budget is retained even when retrying through the public session.
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(agent_workflow::read(&dir).unwrap().calls, 3);
    session
        .task_operation(id, "budget", json!({"max_agent_calls":6}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded");
    assert_eq!(agent_workflow::read(&dir).unwrap().calls, 6);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn repeated_cross_phase_cycle_can_finish_after_referee_replans() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("phase-loop-auto 交付 app.txt");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let task = session.list_tasks().pop().unwrap();
    assert_eq!(task["status"], "Succeeded", "{task}");
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(checkpoint.receipts["/recovery/referee"]["action"], "replan");
    assert_eq!(checkpoint.accepted, ["BUILD", "VERIFY"]);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn repeated_cross_phase_cycle_arbitrates_once_and_survives_restart() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("phase-loop 交付 app.txt");
    input["agent"]["max_agent_calls"] = json!(100);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let blocked = agent_workflow::read(&run).unwrap();
    assert!(
        blocked.last_error.contains("裁判已介入"),
        "{}",
        blocked.last_error
    );
    assert!(blocked
        .last_error
        .contains("覆盖审核 → 实施 → 独立审查 → 需求规划"));
    assert!(blocked.calls < 50);
    assert!(!project.join("app.txt").exists());
    let referee_calls = fs::read_dir(run.join("turns"))
        .unwrap()
        .filter(|entry| {
            let path = entry.as_ref().unwrap().path().join("context.json");
            let context: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            context["stage"] == "recover"
        })
        .count();
    assert_eq!(referee_calls, 1);
    drop(session);
    let session = Session::open(&data, &[], vec![]).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(agent_workflow::read(&run).unwrap().calls, blocked.calls);
    session
        .task_operation(
            id,
            "directions",
            json!({"text":"确认结束循环，验收现有输出"}),
        )
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let task = session.list_tasks().pop().unwrap();
    assert_eq!(task["status"], "Succeeded", "{task}");
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn repeated_referee_retry_releases_pending_requirements_after_bounded_corrections() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("repeat-referee-retry 交付 app.txt");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let mut blocked = agent_workflow::read(&run).unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Failed");
    assert!(blocked.last_error.starts_with("同一候选与证据"));
    assert_eq!(blocked.calls, 8, "重复决定只能触发两次补审");
    assert!(blocked.pending.is_none());
    assert_eq!(blocked.invalid_report.as_ref().unwrap()["action"], "retry_worker");
    let draft = session.task_operation(id, "report-draft", json!({})).unwrap();
    assert_eq!(draft["stage"], "recover");

    // Reopen the same checkpoint with the old journal shape.
    drop(session);
    blocked.pending = blocked.invalid_report.take();
    blocked.pending_phase = Some(RunPhase::Recover);
    blocked.report_repairs = 0;
    fs::write(run.join("workflow.json"), serde_json::to_vec(&blocked).unwrap(),
    ).unwrap();
    let session = Session::open(&data, &[], vec![]).unwrap();
    let ruling = "裁判补充：采用已确认的替代方案";
    let result = session
        .task_operation(id, "directions", json!({"text":ruling,"require_idle":true}))
        .unwrap();
    assert_eq!(result["status"], "applied");
    let revised = agent_workflow::read(&run).unwrap();
    assert_eq!(revised.calls, blocked.calls);
    assert_ne!(revised.binding.input_revision, blocked.binding.input_revision);
    assert_eq!(revised.binding.candidate_id, blocked.binding.candidate_id);
    assert!(revised.pending.is_none());
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let task = session.list_tasks().pop().unwrap();
    assert_eq!(task["status"], "Succeeded", "{task}");
    let next: Value = serde_json::from_slice(
        &fs::read(run.join("turns/000009/context.json")).unwrap()).unwrap();
    assert_eq!(next["stage"], "plan");
    assert_eq!(next["requirement"].as_str().unwrap().matches(ruling).count(), 1
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn referee_deduplicates_equivalent_replans_and_routes_a_different_request() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("distinct-replans 交付 app.txt");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let task = session.list_tasks().pop().unwrap();
    assert_eq!(task["status"], "Succeeded", "{task}");
    let run = data.join("native-runs").join(id);
    let journal: Value =
        serde_json::from_slice(&fs::read(run.join("adaptive-recovery.json")).unwrap()).unwrap();
    let episodes = journal["episodes"].as_array().unwrap();
    assert_eq!(episodes.len(), 1);
    let reasons = episodes[0]["reasons"].as_array().unwrap();
    assert_eq!(reasons.len(), 2, "无效动作和等价请求不能占用恢复额度");
    assert!(reasons.iter().all(|reason| {
        reason
            .as_str()
            .unwrap()
            .starts_with("Some(Execute):replan:")
    }));
    assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
}

#[test]
fn requirement_changes_keep_accepted_work_and_change_input_binding() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let directory = data.join("native-runs").join(id);
    let before = agent_workflow::read(&directory).unwrap();
    session
        .task_operation(id, "directions", json!({"text":"追加失败恢复要求"}))
        .unwrap();
    let after = agent_workflow::read(&directory).unwrap();
    let checkpoint = open_run(&after.checkpoint_directory, &after.binding).unwrap();
    assert_ne!(before.binding.input_revision, after.binding.input_revision);
    assert_eq!(after.calls, before.calls);
    assert_eq!(checkpoint.accepted, vec!["BUILD", "VERIFY"]);
    assert_eq!(checkpoint.phase, RunPhase::Plan);
    assert_eq!(after.deliveries, before.deliveries);
    assert!(!directory.join("input-update.json").exists());
}

fn wait_live_worker(run: &Path) -> PathBuf {
    let call = run.join("turns/000003");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !call.join("live-input-ready").exists() {
        assert!(
            std::time::Instant::now() < until,
            "Worker 未进入等待测试输入的阶段"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    call
}
#[test]
fn running_inputs_keep_the_active_binding_and_apply_in_order_with_durable_attachments() {
    use base64::Engine;
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("live-input-block：交付 app.txt");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let handle = session.start_task(id, |_| {}).unwrap();
    let call = wait_live_worker(&run);
    let before = agent_workflow::read(&run).unwrap();
    let upload = session.service_operation("attachments-upload", json!({"name":"运行需求.txt","base64":base64::engine::general_purpose::STANDARD.encode("附件中的业务要求")})).unwrap();
    let first = session
        .task_operation(
            id,
            "directions",
            json!({"text":"运行中补充甲","attachments":[upload["id"]]}),
        )
        .unwrap();
    session
        .task_operation(id, "directions", json!({"text":"运行中补充乙"}))
        .unwrap();
    session
        .task_operation(id, "queue", json!({"text":"后续任务丙"}))
        .unwrap();
    assert_eq!(first["status"], "pending");
    assert_eq!(agent_workflow::read(&run).unwrap().binding, before.binding);
    assert_eq!(agent_workflow::read(&run).unwrap().calls, before.calls);
    assert_eq!(
        agent_workflow::pending_inputs(&run)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(session
        .task_operation(id, "budget", json!({"max_agent_calls":99}))
        .is_err());
    fs::remove_file(
        data.join("attachments")
            .join(upload["id"].as_str().unwrap()),
    )
    .unwrap();
    fs::write(call.join("live-input-release"), "continue").unwrap();
    handle.join().unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded,
        "{}",
        session.list_tasks()[0]
    );
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.last_input_id, 3);
    let replanning: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000004/context.json")).unwrap()).unwrap();
    assert_eq!(
        replanning["remaining_assignments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        replanning["receipts"]["/input/inbox-1"]["text"],
        "运行中补充甲"
    );
    let requirement = &after.config.requirement;
    assert!(requirement.find("运行中补充甲").unwrap() < requirement.find("运行中补充乙").unwrap());
    assert!(requirement.find("运行中补充乙").unwrap() < requirement.find("后续任务丙").unwrap());
    assert_eq!(requirement.matches("运行中补充甲").count(), 1);
    assert_eq!(
        fs::read_to_string(&after.config.attachments[0]).unwrap(),
        "附件中的业务要求"
    );
    assert!(after
        .deliveries
        .iter()
        .any(|r| r["kind"] == "candidate" && r["call"] == 3));
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    assert!(agent_workflow::pending_inputs(&run)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
}
#[test]
fn save_and_pause_retains_the_captured_report_then_resumes_and_acknowledges_once() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("live-input-block reuse-submitted-candidate：暂停和恢复");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    let run = data.join("native-runs").join(&id);
    let handle = session.start_task(&id, |_| {}).unwrap();
    let call = wait_live_worker(&run);
    let saved = session
        .task_operation(
            &id,
            "directions",
            json!({"text":"暂停保存的唯一要求","pause":true}),
        )
        .unwrap();
    assert_eq!(saved["pause_requested"], true);
    let inbox = fs::read(run.join("input-inbox.json")).unwrap();
    fs::write(call.join("live-input-release"), "continue").unwrap();
    handle.join().unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Paused
    );
    let paused = agent_workflow::read(&run).unwrap();
    assert!(paused.pending.is_some());
    assert_eq!(paused.calls, 3);
    assert!(!paused.config.requirement.contains("暂停保存的唯一要求"));
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    reopened.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        reopened.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
    let before = agent_workflow::read(&run).unwrap();
    assert_eq!(
        before
            .config
            .requirement
            .matches("暂停保存的唯一要求")
            .count(),
        1
    );
    assert_eq!(
        before
            .deliveries
            .iter()
            .filter(|r| r["kind"] == "candidate" && r["task_id"] == "BUILD")
            .count(),
        1
    );
    // Simulate interruption after the workflow transaction but before inbox acknowledgement.
    fs::write(run.join("input-inbox.json"), inbox).unwrap();
    assert!(matches!(
        agent_workflow::run(&run, &std::sync::atomic::AtomicU8::new(0), |_, _| {}).unwrap(),
        agent_workflow::WorkflowOutcome::Complete
    ));
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, before.calls);
    assert_eq!(after.config.requirement, before.config.requirement);
    assert!(agent_workflow::pending_inputs(&run)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
}
#[test]
fn input_submitted_at_completion_is_processed_before_the_task_leaves_running_state() {
    use auto_monitor_core::console_session::ModuleEvent;
    use std::sync::{atomic::AtomicBool, Arc};
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("live-input-block：完成边界");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    let run = data.join("native-runs").join(&id);
    let once = Arc::new(AtomicBool::new(false));
    let flag = once.clone();
    let controller = session.clone();
    let target = id.clone();
    let handle = session
        .start_task(&id, move |update| {
            if matches!(update.event, ModuleEvent::Finished { success: true, .. })
                && !flag.swap(true, Ordering::SeqCst)
            {
                assert_eq!(
                    controller
                        .task_operation(&target, "directions", json!({"text":"完成边界的追加需求"}))
                        .unwrap()["status"],
                    "pending"
                );
            }
        })
        .unwrap();
    let call = wait_live_worker(&run);
    fs::write(call.join("live-input-release"), "continue").unwrap();
    handle.join().unwrap();
    assert!(once.load(Ordering::SeqCst));
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded,
        "{}",
        session.list_tasks()[0]
    );
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(
        state
            .config
            .requirement
            .matches("完成边界的追加需求")
            .count(),
        1
    );
    assert!(agent_workflow::pending_inputs(&run)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn saved_input_is_acknowledged_even_when_worktree_preparation_needs_repair() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let before = agent_workflow::read(&run).unwrap();
    git(
        &project,
        &["worktree", "remove", before.workspace.to_str().unwrap()],
    );
    git(&project, &["branch", "-D", &before.task_branch]);
    let receipt = session
        .task_operation(id, "directions", json!({"text":"准备失败时也只保存一次"}))
        .unwrap();
    assert_eq!(receipt["saved"], true);
    assert_eq!(receipt["status"], "pending");
    assert!(receipt["application_error"]
        .as_str()
        .unwrap()
        .contains("需求已保存"));
    assert_eq!(
        agent_workflow::pending_inputs(&run)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    git(&project, &["branch", &before.task_branch, "main"]);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
    assert_eq!(
        agent_workflow::read(&run)
            .unwrap()
            .config
            .requirement
            .matches("准备失败时也只保存一次")
            .count(),
        1
    );
}

#[test]
fn concurrent_inputs_reserve_attachment_capacity_and_failed_copies_leave_no_message() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let run = data.join("native-runs").join(task["id"].as_str().unwrap());
    let source = fixture.0.join("input.txt");
    fs::write(&source, "附件").unwrap();
    assert!(agent_workflow::submit_input(
        &run,
        "directions",
        &json!({"text":"无效附件","attachment_paths":[source,fixture.0.join("missing.txt")]})
    )
    .is_err());
    assert!(agent_workflow::pending_inputs(&run)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(fs::read_dir(run.join("inputs")).unwrap().count(), 0);
    let mut handles = Vec::new();
    for i in 0..20 {
        let run = run.clone();
        let source = source.clone();
        handles.push(std::thread::spawn(move || {
            agent_workflow::submit_input(
                &run,
                "directions",
                &json!({"text":format!("并发要求 {i}"),"attachment_paths":[source]}),
            )
            .unwrap()
        }));
    }
    for handle in handles {
        handle.join().unwrap();
    }
    let pending = agent_workflow::pending_inputs(&run).unwrap();
    assert_eq!(pending.as_array().unwrap().len(), 20);
    assert!(agent_workflow::submit_input(
        &run,
        "queue",
        &json!({"text":"超限附件","attachment_paths":[source]})
    )
    .is_err());
    for (index, row) in pending.as_array().unwrap().iter().enumerate() {
        assert_eq!(row["id"], index + 1);
    }
}

#[test]
fn uploads_are_content_addressed_and_detect_tampering() {
    use base64::Engine;
    let (fixture, _, _) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let payload = json!({"name":"需求.txt","base64":base64::engine::general_purpose::STANDARD.encode("需求正文")});
    let receipt = session
        .service_operation("attachments-upload", payload.clone())
        .unwrap();
    assert_eq!(
        receipt["id"],
        session
            .service_operation("attachments-upload", payload)
            .unwrap()["id"]
    );
    let path =
        auto_monitor_core::attachments::resolve(&data, receipt["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        auto_monitor_core::attachments::extract(&path).unwrap(),
        "需求正文"
    );
    fs::write(path, "篡改内容").unwrap();
    assert!(
        auto_monitor_core::attachments::resolve(&data, receipt["id"].as_str().unwrap()).is_err()
    );
    assert!(session
        .service_operation(
            "attachments-upload",
            json!({"name":"../escape.md","base64":"YQ=="})
        )
        .is_err());
}

#[test]
fn cleanup_retains_original_evidence_and_archive_keeps_the_run() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let directory = data.join("native-runs").join(id);
    let state = agent_workflow::read(&directory).unwrap();
    assert_eq!(
        session
            .task_operation(id, "workspace-cleanup", json!({}))
            .unwrap()["already_removed"],
        true
    );
    assert!(!state.workspace.exists());
    assert!(directory.join("turns/000003/observed.log").is_file());
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    session.task_operation(id, "archive", json!({})).unwrap();
    assert!(session.list_tasks().is_empty());
    assert!(directory.join("workflow.json").is_file());
    drop(session);
    assert!(Session::open(&data, &[], vec![])
        .unwrap()
        .list_tasks()
        .is_empty());
}

#[test]
fn paseo_cleanup_waits_without_spending_calls_and_preserves_pending_report() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicU8;
    let (fixture, _project, input) = setup();
    let run = fixture.0.join("state/native-runs/task-1");
    agent_workflow::initialize(
        &run,
        "task-1",
        serde_json::from_value(input["agent"].clone()).unwrap(),
    )
    .unwrap();
    let program = fixture.0.join("paseo-test");
    let blocked = fixture.0.join("block-archive");
    fs::write(&blocked, "block").unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$2\" = archive ] && [ -f '{}' ]; then exit 7; fi\nprintf '{{}}'\n",
        blocked.display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let mut state = agent_workflow::read(&run).unwrap();
    state.calls = 9;
    state
        .sessions
        .insert("paseo:worker".into(), "agent-test".into());
    state.paseo_programs.insert("paseo:worker".into(), program);
    state.pending = Some(json!({"captured":"report"}));
    fs::write(
        run.join("workflow.json"),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();
    let control = AtomicU8::new(1);
    assert!(matches!(
        agent_workflow::run(&run, &control, |_, _| {}).unwrap(),
        agent_workflow::WorkflowOutcome::Waiting(_)
    ));
    let failed = agent_workflow::read(&run).unwrap();
    assert_eq!(failed.calls, 9);
    assert_eq!(failed.pending, state.pending);
    assert_eq!(failed.sessions, state.sessions);
    fs::remove_file(blocked).unwrap();
    assert!(matches!(
        agent_workflow::run(&run, &control, |_, _| {}).unwrap(),
        agent_workflow::WorkflowOutcome::Paused
    ));
    let resumed = agent_workflow::read(&run).unwrap();
    assert!(resumed.sessions.is_empty());
    assert!(resumed.paseo_programs.is_empty());
    assert_eq!(resumed.pending, state.pending);
    assert_eq!(resumed.calls, 9);
}

#[test]
fn legacy_continuation_exposes_imported_protocol_evidence_to_roles() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("state");
    let old = fixture.0.join("old-run");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("check.log"), "observed legacy behavior").unwrap();
    fs::write(old.join("state.json"), json!({"status":"stopped","quality_policy":{"max_tokens":5000,"max_cost_usd":2.5},"usage":{"agent_calls":7,"elapsed_s":12.5,"provider_reported":{"tokens":1234,"cost_usd":0.25,"reported_turns":6,"unreported_turns":1}},"function_tasks":{"accepted":[]}}).to_string()).unwrap();
    fs::write(old.join("protocol-pipeline.json"), json!({"candidate_id":"legacy-candidate","execution_receipts":[{"stdout":"check.log","status":"passed"}]}).to_string()).unwrap();
    let session = Session::open(&data, &[], vec![]).unwrap();
    let imported = session
        .service_operation("legacy-import", json!({"path":old}))
        .unwrap();
    let created = session
        .service_operation(
            "legacy-continue",
            json!({"task_id":imported["id"],"input":input}),
        )
        .unwrap();
    let run = data
        .join("native-runs")
        .join(created["id"].as_str().unwrap());
    let state = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    let history = &checkpoint.receipts["/legacy/evidence"];
    assert_eq!(history["protocol"]["candidate_id"], "legacy-candidate");
    assert_eq!(history["native_acceptance"], false);
    assert_eq!(state.calls, 7);
    assert_eq!(state.config.max_tokens, 5000);
    assert_eq!(state.config.max_cost_usd, 2.5);
    assert_eq!(state.provider_usage.tokens, 1234);
    assert_eq!(state.provider_usage.cost_usd, 0.25);
    assert_eq!(state.provider_usage.unknown_cost_turns, 1);
    assert_eq!(state.elapsed_seconds, 12.5);
    assert!(checkpoint.accepted.is_empty());
    assert_eq!(
        fs::read_to_string(project.join("README.md")).unwrap(),
        "original\n"
    );
    fs::remove_dir_all(old).unwrap();
    let copied = history["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["origin"] == "check.log")
        .unwrap();
    assert_eq!(
        fs::read_to_string(copied["file"].as_str().unwrap()).unwrap(),
        "observed legacy behavior"
    );
}

#[test]
#[ignore = "controlled Paseo CLI child, invoked by daemon recovery test"]
fn paseo_daemon_child() {
    let args: Vec<_> = std::env::args().collect();
    let separator = args.iter().position(|arg| arg == "--").unwrap();
    let run = Path::new(&args[separator + 1]);
    let command = &args[separator + 2];
    let output = match command.as_str() {
        "run" => {
            let prompt = args.last().unwrap();
            let (_, context) = prompt.split_once("本轮输入：").unwrap();
            let context: Value = serde_json::from_str(context.lines().next().unwrap()).unwrap();
            let mut report = context["report_template"].clone();
            if context["stage"] == "plan" {
                report["plan"] = json!([contract("BUILD", false), contract("VERIFY", true)]);
            } else {
                report["action"] = json!("accept");
                if context["stage"] == "review" {
                    report["evidence"] = context["receipts"]
                        [context["task"]["id"].as_str().unwrap()]["evidence"]
                        .clone();
                }
            }
            let call = Path::new(context["execution_root"].as_str().unwrap());
            fs::write(call.join("paseo-test-report.json"), report.to_string()).unwrap();
            json!({"agentId":format!("agent-{}",call.file_name().unwrap().to_str().unwrap()),"sessionId":"provider-session-id"})
        }
        "inspect" => json!({"status":"completed"}),
        "logs" => {
            let id = args.last().unwrap().strip_prefix("agent-").unwrap();
            let report =
                fs::read_to_string(run.join("turns").join(id).join("paseo-test-report.json"))
                    .unwrap();
            json!({"type":"assistant_message","text":report})
        }
        "agent" => {
            if args[separator + 3] == "archive" && run.join("block-archive").exists() {
                std::process::exit(7);
            }
            json!({"success":true})
        }
        other => panic!("unexpected Paseo command {other}"),
    };
    println!("PASEO_JSON {output}");
}

#[test]
fn paseo_completed_report_survives_archive_failure_without_repeating_planning() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicU8;
    let (fixture, project, mut input) = setup();
    let run = fixture.0.join("state/native-runs/task-1");
    let program = fixture.0.join("paseo-controlled");
    let executable = fixture.0.join("paseo-role-child");
    fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
    let quote = |value: &Path| format!("'{}'", value.to_string_lossy().replace('\'', "'\\''"));
    fs::write(&program, format!("#!/bin/sh\nset -eu\noutput=$({} --ignored --exact paseo_daemon_child --nocapture --quiet -- {} \"$@\")\nprintf '%s\\n' \"$output\" | sed -n 's/^PASEO_JSON //p'\n",quote(&executable),quote(&run))).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    input["agent"]["reviewer"] = json!({"program":program,"provider":"paseo","backend":"claude"});
    agent_workflow::initialize(
        &run,
        "task-1",
        serde_json::from_value(input["agent"].clone()).unwrap(),
    )
    .unwrap();
    fs::write(run.join("block-archive"), "blocked").unwrap();
    let control = AtomicU8::new(0);
    assert!(matches!(
        agent_workflow::run(&run, &control, |_, _| {}).unwrap(),
        agent_workflow::WorkflowOutcome::Waiting(_)
    ));
    let saved = agent_workflow::read(&run).unwrap();
    assert_eq!(saved.calls, 1);
    assert!(saved.pending.is_some(), "{}", saved.last_error);
    assert_eq!(saved.pending.as_ref().unwrap()["action"], "dispatch");
    assert_eq!(saved.sessions.values().next().unwrap(), "agent-000001");
    let progress = agent_workflow::progress(&run).unwrap();
    assert_eq!(progress["paseo_sessions"][0]["agent_id"], "agent-000001");
    assert_eq!(
        progress["paseo_sessions"][0]["observation"]["state"]["status"],
        "completed"
    );
    assert!(run.join("turns/000001/paseo-transcript.log").is_file());
    fs::remove_file(run.join("block-archive")).unwrap();
    assert!(matches!(
        agent_workflow::run(&run, &control, |_, _| {}).unwrap(),
        agent_workflow::WorkflowOutcome::Complete
    ));
    let saved = agent_workflow::read(&run).unwrap();
    assert_eq!(saved.calls, 6);
    assert!(saved.sessions.keys().all(|key| !key.starts_with("paseo:")));
    assert!(saved.paseo_programs.is_empty());
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    assert!(!saved.workspace.exists());
}

fn legacy_attachment(
    run: &Path,
    id: &str,
    extension: &str,
    bytes: &[u8],
    extracted: &str,
) -> Value {
    let root = run.join("requirement-files").join(id);
    fs::create_dir_all(&root).unwrap();
    let path = root.join(format!("original.{extension}"));
    let text_path = root.join("extracted.txt");
    fs::write(&path, bytes).unwrap();
    fs::write(&text_path, extracted).unwrap();
    json!({"id":id,"path":path,"text_path":text_path,"image_paths":[],"sha256":auto_monitor_core::execution_evidence::digest(bytes),"name":format!("需求.{extension}")})
}

#[test]
fn legacy_continuation_preserves_user_inputs_queue_order_and_attachments_after_source_removal() {
    let (fixture, _project, mut input) = setup();
    let data = fixture.0.join("state");
    let old = fixture.0.join("old-inputs");
    fs::create_dir_all(&old).unwrap();
    let image = legacy_attachment(&old, "image", "png", b"\x89PNG\r\n\x1a\nlegacy", "");
    let document = legacy_attachment(
        &old,
        "document",
        "txt",
        b"\xff\xfea\x00",
        "从旧文档保留的 UTF-8 需求",
    );
    let queued = legacy_attachment(
        &old,
        "queued",
        "txt",
        b"queued attachment",
        "queued attachment",
    );
    let first = json!({"id":"done","text":"已经完成的队列项","at":"2026-12-01T10:00:00Z"});
    let active = json!({"id":"active","text":"正在实施的队列需求","at":"2026-12-02T10:00:00Z","attachments":[image]});
    let pending = json!({"id":"pending","text":"后续实现 A","at":"2026-12-03T10:00:00Z","attachments":[queued]});
    let last =
        json!({"id":"last","text":"后续实现 B","at":"2026-12-04T10:00:00Z","attachments":[queued]});
    let cycles =
        json!([{"index":1,"handoff":{"queued_requirement":first,"commit":"historic-commit"}}]);
    let mut active_checkpoint = active.clone();
    active_checkpoint
        .as_object_mut()
        .unwrap()
        .remove("attachments");
    let directions = json!([{"id":"direction-1","text":"保留旧界面颜色","at":"2026-12-02T09:00:00Z","attachments":[document]}, {"id":"direction-2","text":"旧版第二次追加","at":"2026-12-02T09:30:00Z"}]);
    fs::write(old.join("state.json"),json!({"status":"stopped","requirement":"原始需求","usage":{"agent_calls":7,"elapsed_s":12.5},"function_tasks":{"accepted":[]},"active_queued_requirement":active_checkpoint,"requirement_cycles":cycles}).to_string()).unwrap();
    fs::write(
        old.join("requirement-attachments.json"),
        json!({"attachments":[image]}).to_string(),
    )
    .unwrap();
    fs::write(
        old.join("directions.json"),
        json!({"messages":directions}).to_string(),
    )
    .unwrap();
    fs::write(
        old.join("requirement-queue.json"),
        json!({"items":[first,active,pending,last]}).to_string(),
    )
    .unwrap();
    let session = Session::open(&data, &[], vec![]).unwrap();
    let imported = session
        .service_operation("legacy-import", json!({"path":old}))
        .unwrap();
    fs::remove_dir_all(&old).unwrap();
    input["agent"]["requirement"] = json!("legacy-input-check 新指令使用绿色");
    input["agent"]["max_agent_calls"] = json!(8);
    let created = session
        .service_operation(
            "legacy-continue",
            json!({"task_id":imported["id"],"input":input}),
        )
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 7);
    assert_eq!(state.elapsed_seconds, 12.5);
    let requirement = &state.config.requirement;
    assert!(
        requirement.find("保留旧界面颜色").unwrap() < requirement.find("旧版第二次追加").unwrap()
    );
    assert!(
        requirement.find("正在实施的队列需求").unwrap()
            < requirement.find("新指令使用绿色").unwrap()
    );
    assert!(!requirement.contains("已经完成的队列项"));
    assert_eq!(state.requirement_queue.len(), 2);
    assert_eq!(state.requirement_queue[0]["legacy_id"], "pending");
    assert_eq!(state.requirement_queue[1]["legacy_id"], "last");
    assert_eq!(
        state.requirement_queue[0]["legacy_at"],
        "2026-12-03T10:00:00Z"
    );
    for row in &state.requirement_queue {
        let file = row["attachments"][0].as_str().unwrap();
        assert!(Path::new(file).starts_with(run.join("inputs")));
        assert_eq!(fs::read_to_string(file).unwrap(), "queued attachment");
    }
    assert_eq!(state.config.attachments.len(), 2);
    assert!(state
        .config
        .attachments
        .iter()
        .any(|path| path.extension().unwrap() == "png"));
    assert!(state
        .config
        .attachments
        .iter()
        .any(|path| fs::read_to_string(path).ok().as_deref() == Some("从旧文档保留的 UTF-8 需求")));
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(
        checkpoint.receipts["/legacy/requirements"]["cycles"],
        cycles
    );
    assert_eq!(
        checkpoint.receipts["/legacy/requirements"]["directions"],
        directions
    );
    assert!(checkpoint.accepted.is_empty());
    assert_eq!(
        checkpoint.receipts["/legacy/requirements"]["native_acceptance"],
        false
    );
    for record in checkpoint.receipts["/legacy/requirements"]["attachments"]
        .as_object()
        .unwrap()
        .values()
    {
        for file in record["files"].as_array().unwrap() {
            assert!(Path::new(file.as_str().unwrap()).starts_with(run.join("inputs")));
        }
    }
    drop(session);
    fs::remove_dir_all(data.join("attachments")).unwrap();
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    reopened.start_task(id, |_| {}).unwrap().join().unwrap();
    let saved = agent_workflow::read(&run).unwrap();
    assert_eq!(saved.calls, 8);
    assert_eq!(saved.requirement_queue, state.requirement_queue);
    let context: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000008/context.json")).unwrap()).unwrap();
    assert_eq!(
        context["receipts"]["/legacy/requirements"]["cycles"],
        cycles
    );
    assert!(context["requirement"]
        .as_str()
        .unwrap()
        .contains("旧版第二次追加"));
    assert_eq!(context["attachments"].as_array().unwrap().len(), 2);
    let uploaded: Value = serde_json::from_slice(
        &fs::read(data.join("native-tasks").join(format!("{id}.json"))).unwrap(),
    )
    .unwrap();
    assert!(uploaded["agent"]["requirement"]
        .as_str()
        .unwrap()
        .contains("正在实施的队列需求"));
    reopened
        .task_operation(id, "budget", json!({"max_agent_calls":40}))
        .unwrap();
    reopened.start_task(id, |_| {}).unwrap().join().unwrap();
    let completed = agent_workflow::read(&run).unwrap();
    assert!(
        completed.requirement_queue.is_empty(),
        "calls={} error={}",
        completed.calls,
        completed.last_error
    );
    assert!(
        completed.config.requirement.find("后续实现 A").unwrap()
            < completed.config.requirement.find("后续实现 B").unwrap()
    );
    assert_eq!(completed.config.attachments.len(), 4);
    assert_eq!(
        open_run(&completed.checkpoint_directory, &completed.binding)
            .unwrap()
            .phase,
        RunPhase::Done
    );
}

#[test]
fn legacy_continuation_counts_new_uploads_with_inherited_queued_attachments() {
    use base64::Engine;
    let (fixture, project, mut input) = setup();
    let data = fixture.0.join("state");
    let old = fixture.0.join("old-attachment-limit");
    fs::create_dir_all(&old).unwrap();
    let attachment = legacy_attachment(&old, "queued", "txt", b"queued", "queued");
    fs::write(
        old.join("state.json"),
        json!({"status":"stopped","requirement":"需求"}).to_string(),
    )
    .unwrap();
    fs::write(
        old.join("requirement-queue.json"),
        json!({"items":[{"id":"pending","text":"后续需求","attachments":[attachment]}]})
            .to_string(),
    )
    .unwrap();
    let session = Session::open(&data, &[], vec![]).unwrap();
    let imported = session
        .service_operation("legacy-import", json!({"path":old}))
        .unwrap();
    let uploaded = session.service_operation("attachments-upload", json!({"name":"new.txt","base64":base64::engine::general_purpose::STANDARD.encode("本次新附件")})).unwrap();
    input["attachments"] = json!(vec![uploaded["id"].clone(); 20]);
    let before = git(&project, &["worktree", "list", "--porcelain"]);
    let error = session
        .service_operation(
            "legacy-continue",
            json!({"task_id":imported["id"],"input":input}),
        )
        .unwrap_err();
    assert!(error.contains("累计附件超过"), "{error}");
    assert_eq!(session.tasks().len(), 1);
    assert_eq!(git(&project, &["worktree", "list", "--porcelain"]), before);
}

#[test]
fn legacy_continuation_validates_missing_and_changed_inputs_before_creating_a_worktree() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("state");
    let old = fixture.0.join("old-broken-inputs");
    fs::create_dir_all(&old).unwrap();
    let attachment = legacy_attachment(&old, "missing", "txt", b"document", "document");
    fs::write(
        old.join("state.json"),
        json!({"status":"stopped","requirement":"需求"}).to_string(),
    )
    .unwrap();
    fs::write(
        old.join("requirement-attachments.json"),
        json!({"attachments":[attachment]}).to_string(),
    )
    .unwrap();
    fs::remove_file(attachment["path"].as_str().unwrap()).unwrap();
    let session = Session::open(&data, &[], vec![]).unwrap();
    let imported = session
        .service_operation("legacy-import", json!({"path":old}))
        .unwrap();
    let before = git(&project, &["worktree", "list", "--porcelain"]);
    let payload = json!({"task_id":imported["id"],"input":input});
    let error = session
        .service_operation("legacy-continue", payload.clone())
        .unwrap_err();
    assert!(error.contains("旧任务附件缺失"), "{error}");
    assert_eq!(session.tasks().len(), 1);
    assert!(!data.join("native-runs/task-1").exists());
    assert_eq!(git(&project, &["worktree", "list", "--porcelain"]), before);
    fs::write(attachment["path"].as_str().unwrap(), b"document").unwrap();
    let created = session
        .service_operation("legacy-continue", payload.clone())
        .unwrap();
    assert_eq!(created["id"], "task-1");
    let detail = session
        .task_operation(imported["id"].as_str().unwrap(), "detail", json!({}))
        .unwrap();
    let evidence = detail["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["origin"] == attachment["path"])
        .unwrap();
    fs::write(evidence["file"].as_str().unwrap(), b"tampered").unwrap();
    let error = session
        .service_operation("legacy-continue", payload)
        .unwrap_err();
    assert!(error.contains("摘要不匹配"), "{error}");
    assert!(!data.join("native-runs/task-2").exists());
}

fn wait_for_native(session: &Session, id: &str, predicate: impl Fn(&Value) -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        let task = session
            .list_tasks()
            .into_iter()
            .find(|task| task["id"] == id)
            .unwrap();
        if predicate(&task) {
            return;
        }
        assert!(std::time::Instant::now() < until, "{task}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
fn probe_now(run: &Path) {
    let path = run.join("recovery-wait.json");
    let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    record["next_probe_at"] = json!(0);
    let temporary = path.with_extension("test-clock");
    fs::write(&temporary, record.to_string()).unwrap();
    fs::rename(temporary, path).unwrap();
}
fn begin_native_wait(marker: &str) -> (Fixture, PathBuf, PathBuf, Session, String) {
    let (fixture, project, mut input) = setup();
    fs::write(project.join(".git/info/exclude"), "ready\n").unwrap();
    input["agent"]["requirement"] = json!(marker);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Failed");
    (fixture, project, data, session, id)
}
#[test]
fn readiness_survives_restart_and_preserves_referees_original_failed_stage() {
    let (_fixture, project, data, session, id) =
        begin_native_wait("role-failure-once wait-referee-source");
    let run = data.join("native-runs").join(&id);
    let before = agent_workflow::read(&run).unwrap();
    assert_eq!(before.calls, 4);
    assert_eq!(before.failed_stage, Some(RunPhase::Execute));
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    // An external symlink is not a valid readiness marker.
    let external = data.join("external-marker");
    fs::write(&external, "ready").unwrap();
    std::os::unix::fs::symlink(&external, project.join("ready")).unwrap();
    probe_now(&run);
    let _listener = reopened.control_listener(|_| {});
    wait_for_native(&reopened, &id, |task| {
        task["workflow"]["recovery_wait"]["last_error"]
            .as_str()
            .is_some_and(|error| error.contains("符号链接"))
    });
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 4);
    fs::remove_file(project.join("ready")).unwrap();
    fs::write(project.join("ready"), "ready").unwrap();
    probe_now(&run);
    wait_for_native(&reopened, &id, |task| task["status"] == "Succeeded");
    let saved = agent_workflow::read(&run).unwrap();
    assert_eq!(saved.calls, 9);
    assert_eq!(saved.failed_stage, Some(RunPhase::Execute));
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let context: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000005/context.json")).unwrap()).unwrap();
    assert_eq!(context["stage"], "recover");
    assert_eq!(
        context["receipts"]["/recovery/observation"]["acceptance"],
        false
    );
    assert_eq!(
        context["receipts"]["/recovery/observation"]["binding"]["input_revision"],
        before.binding.input_revision
    );
    assert_eq!(
        context["receipts"]["/recovery/wait-source"]["phase"],
        "recover"
    );
}
#[test]
fn waiting_review_respects_pause_stop_and_manual_resume_keeps_the_saved_submission() {
    for action in ["pause", "stop"] {
        let (_fixture, project, data, session, id) = begin_native_wait("wait-review-source");
        let run = data.join("native-runs").join(&id);
        session.control_task(&id, action).unwrap();
        fs::write(project.join("ready"), "ready").unwrap();
        probe_now(&run);
        let _listener = session.control_listener(|_| {});
        std::thread::sleep(std::time::Duration::from_millis(450));
        assert_eq!(agent_workflow::read(&run).unwrap().calls, 4);
        assert_eq!(
            session.list_tasks()[0]["status"],
            if action == "pause" {
                "Paused"
            } else {
                "Stopped"
            }
        );
        session.start_task(&id, |_| {}).unwrap().join().unwrap();
        assert_eq!(session.list_tasks()[0]["status"], "Succeeded");
        let saved = agent_workflow::read(&run).unwrap();
        assert_eq!(saved.calls, 7);
        let context: Value =
            serde_json::from_slice(&fs::read(run.join("turns/000005/context.json")).unwrap())
                .unwrap();
        assert_eq!(context["stage"], "review");
        assert_eq!(context["receipts"]["BUILD"]["action"], "submit");
        assert_eq!(
            context["receipts"]["/recovery/wait-source"]["phase"],
            "review"
        );
    }
}
#[test]
fn native_followup_restores_only_the_approved_file_and_resumes_the_saved_review() {
    let (fixture, project, mut input) = setup();
    fs::write(project.join(".git/info/exclude"), "ready\n").unwrap();
    fs::write(project.join("ready.example"), "committed configuration\n").unwrap();
    git(&project, &["add", "-f", "ready.example"]);
    git(&project, &["commit", "-m", "登记本地配置模板"]);
    input["agent"]["requirement"] = json!("wait-review-source");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let rule = json!({"action":"save","template":"ready.example","target":"ready"});
    for target in ["../ready", "not-ignored"] {
        assert!(session.task_operation(id, "recovery-followup", json!({"action":"save","template":"ready.example","target":target})).is_err());
    }
    session.task_operation(id, "recovery-followup", rule.clone()).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let before = agent_workflow::read(&run).unwrap();
    assert_eq!(before.calls, 4);
    assert!(!project.join("ready").exists());
    drop(session);
    let session = Session::open(&data, &[], vec![]).unwrap();
    assert_eq!(session.task_operation(id, "recovery-followup", json!({})).unwrap()["enabled"], true);
    session.task_operation(id, "recovery-followup", json!({"action":"disable"})).unwrap();
    let _listener = session.control_listener(|_| {});
    probe_now(&run);
    wait_for_native(&session, id, |task| {
        task["workflow"]["recovery_wait"]["probes"] == 1
    });
    assert!(!project.join("ready").exists());
    assert_eq!(agent_workflow::read(&run).unwrap().calls, before.calls);
    session.task_operation(id, "recovery-followup", rule).unwrap();
    probe_now(&run);
    wait_for_native(&session, id, |task| task["status"] == "Succeeded");
    assert_eq!(fs::read_to_string(project.join("ready")).unwrap(), "committed configuration\n");
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, 7);
    assert_eq!(after.binding.input_revision, before.binding.input_revision);
    let receipt = &session.list_tasks()[0]["workflow"]["recovery_followup"]["last_intervention"];
    assert_eq!(receipt["status"], "restored");
    assert_eq!(receipt["binding"], json!(before.binding));
    assert_eq!(receipt["call"], 4);
    let context: Value = serde_json::from_slice(&fs::read(run.join("turns/000005/context.json")).unwrap()).unwrap();
    assert_eq!(context["stage"], "review");
    assert_eq!(context["receipts"]["BUILD"]["action"], "submit");
    assert_eq!(context["receipts"]["/recovery/observation"]["acceptance"], false);
}
#[test]
fn increasing_budget_automatically_resumes_the_saved_candidate_without_reexecution() {
    let (fixture, project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(3);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let _listener = session.control_listener(|_| {});
    session
        .task_operation(id, "budget", json!({"max_agent_calls":6}))
        .unwrap();
    wait_for_native(&session, id, |task| task["status"] == "Succeeded");
    assert_eq!(
        agent_workflow::read(&data.join("native-runs").join(id))
            .unwrap()
            .calls,
        6
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}
#[test]
fn repeated_timer_waits_keep_their_limit_and_backoff_across_restart() {
    let (_fixture, _project, data, session, id) = begin_native_wait("wait-plan-forever");
    let run = data.join("native-runs").join(&id);
    let listener = session.control_listener(|_| {});
    for expected in 2..=4 {
        probe_now(&run);
        wait_for_native(&session, &id, |task| {
            task["status"] == "Failed" && task["workflow"]["calls"] == expected
        });
    }
    drop(listener);
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    let record: Value =
        serde_json::from_slice(&fs::read(run.join("recovery-wait.json")).unwrap()).unwrap();
    assert_eq!(record["attempts"], 3);
    assert!(record["next_probe_at"].as_u64().unwrap() > record["last_probe_at"].as_u64().unwrap());
    probe_now(&run);
    let _listener = reopened.control_listener(|_| {});
    wait_for_native(&reopened, &id, |task| {
        task["workflow"]["recovery_wait"]["last_error"]
            .as_str()
            .is_some_and(|error| error.contains("自动恢复 3 次"))
    });
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 4);
}
#[test]
fn a_wait_without_a_probe_resumes_only_after_real_configuration_changes() {
    let (_fixture, _project, data, session, id) = begin_native_wait("wait-plan-config");
    let run = data.join("native-runs").join(&id);
    probe_now(&run);
    let _listener = session.control_listener(|_| {});
    wait_for_native(&session, &id, |task| {
        !task["workflow"]["recovery_wait"]["last_probe_at"].is_null()
    });
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 1);
    let mut reviewer =
        serde_json::to_value(agent_workflow::read(&run).unwrap().config.reviewer).unwrap();
    reviewer["model"] = json!("after-config");
    session
        .task_operation(&id, "roles", json!({"reviewer":reviewer}))
        .unwrap();
    wait_for_native(&session, &id, |task| task["status"] == "Succeeded");
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 7);
}
#[test]
fn tcp_availability_only_triggers_referee_and_still_requires_real_worker_delivery() {
    let address = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    };
    let (_fixture, project, data, session, id) =
        begin_native_wait(&format!("role-failure-once wait-tcp:{address}"));
    let run = data.join("native-runs").join(&id);
    probe_now(&run);
    let _controller = session.control_listener(|_| {});
    wait_for_native(&session, &id, |task| {
        !task["workflow"]["recovery_wait"]["last_probe_at"].is_null()
    });
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 4);
    let _service = std::net::TcpListener::bind(address).unwrap();
    probe_now(&run);
    wait_for_native(&session, &id, |task| task["status"] == "Succeeded");
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 9);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn an_invalid_scheduler_record_does_not_block_explicit_resume_of_the_saved_candidate() {
    let (_fixture, project, data, session, id) = begin_native_wait("wait-review-source");
    let run = data.join("native-runs").join(&id);
    fs::write(
        run.join("recovery-wait.json"),
        "broken original scheduler record",
    )
    .unwrap();
    assert_eq!(
        session.list_tasks()[0]["workflow"]["recovery_wait"]["status"],
        "invalid"
    );
    fs::write(project.join("ready"), "ready").unwrap();
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded");
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 7);
    let archived = fs::read_dir(&run)
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("recovery-wait.invalid-")
        })
        .unwrap();
    assert_eq!(
        fs::read_to_string(archived.path()).unwrap(),
        "broken original scheduler record"
    );
}

#[test]
fn referee_service_failures_retry_readonly_with_a_limit_and_resume_after_configuration_repair() {
    let (_fixture, project, data, session, id) =
        begin_native_wait("role-failure-once referee-service-failure");
    let run = data.join("native-runs").join(&id);
    let _listener = session.control_listener(|_| {});
    for expected in 5..=7 {
        probe_now(&run);
        wait_for_native(&session, &id, |task| {
            task["status"] == "Failed" && task["workflow"]["calls"] == expected
        });
    }
    assert!(!project.join("app.txt").exists());
    probe_now(&run);
    wait_for_native(&session, &id, |task| {
        task["workflow"]["recovery_wait"]["last_error"]
            .as_str()
            .is_some_and(|error| error.contains("自动恢复 3 次"))
    });
    let mut referee =
        serde_json::to_value(agent_workflow::read(&run).unwrap().config.referee.unwrap()).unwrap();
    referee["model"] = json!("service-restored");
    session
        .task_operation(&id, "roles", json!({"referee":referee}))
        .unwrap();
    wait_for_native(&session, &id, |task| task["status"] == "Succeeded");
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 12);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

fn configure_modules(input: &mut Value) {
    input["agent"]["requirement"] = json!("multi-module 实现两个业务模块并逐条验收");
    input["agent"]["checks"] = json!({"actual-content":"role_child content assertion"});
    input["agent"]["modules"] = json!([
        {"id":"data","title":"数据模块","acceptance":["app.txt 内容正确","可读取接口结果"],"checks":["actual-content"],"files":["app.txt"]},
        {"id":"client","title":"客户端","acceptance":["client.txt 关联接口结果"],"depends_on":["data"],"checks":["actual-content"],"files":["client.txt"]}
    ]);
    input["agent"]["requirements"] = json!([
        {"id":"r-data","text":"接口可读取","module_ids":["data"],"evidence_paths":["app.txt"],"checks":["actual-content"]},
        {"id":"r-client","text":"客户端使用接口","module_ids":["data","client"],"evidence_paths":["client.txt"]}
    ]);
}

#[test]
fn multi_module_acceptance_resumes_and_preserves_accepted_evidence_on_new_requirements() {
    let (fixture, project, mut input) = setup();
    configure_modules(&mut input);
    input["agent"]["max_agent_calls"] = json!(5);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let before = agent_workflow::progress(&run).unwrap();
    assert_eq!(before["acceptance"]["modules"][0]["status"], "accepted");
    assert_eq!(before["acceptance"]["requirements"][0]["status"], "pending");
    agent_workflow::manage(&run, "budget", &json!({"max_agent_calls":30})).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let completed = agent_workflow::progress(&run).unwrap();
    for field in ["modules", "requirements"] {
        for item in completed["acceptance"][field].as_array().unwrap() {
            assert_eq!(item["status"], "accepted");
            assert!(!item["deliveries"].as_array().unwrap().is_empty());
        }
    }
    let manifest = agent_workflow::manage(&run, "delivery-manifest", &json!({})).unwrap();
    assert_eq!(manifest["acceptance"], completed["acceptance"]);
    assert!(agent_workflow::manage(&run, "checks", &json!({"checks":{}})).is_err());
    assert_eq!(agent_workflow::read(&run).unwrap().config.checks.len(), 1);
    assert_eq!(
        fs::read_to_string(project.join("client.txt")).unwrap(),
        "uses delivered API"
    );
    session
        .task_operation(
            id,
            "directions",
            json!({"text":"再次核对已有业务，不重复实施"}),
        )
        .unwrap();
    let revised = agent_workflow::progress(&run).unwrap();
    assert_eq!(revised["acceptance"]["modules"][0]["status"], "accepted");
    assert_eq!(
        revised["acceptance"]["requirements"][0]["status"],
        "pending"
    );
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(
        state.calls, 12,
        "再次验收只需规划、覆盖审核、验证和独立审查"
    );
    assert_eq!(
        state
            .deliveries
            .iter()
            .filter(|row| row["kind"] == "accepted" && row["task_id"] == "API")
            .count(),
        1
    );
    assert_eq!(
        agent_workflow::progress(&run).unwrap()["acceptance"]["requirements"][0]["status"],
        "accepted"
    );
}

#[test]
fn invalid_acceptance_configuration_creates_no_worktree() {
    let (fixture, project, input) = setup();
    let session = Session::open(&fixture.0.join("data"), &[], vec![]).unwrap();
    for case in [
        "cycle",
        "unknown-module",
        "unknown-check",
        "duplicate",
        "unsafe-evidence",
    ] {
        let mut input = input.clone();
        configure_modules(&mut input);
        match case {
            "cycle" => input["agent"]["modules"][0]["depends_on"] = json!(["client"]),
            "unknown-module" => input["agent"]["requirements"][0]["module_ids"] = json!(["absent"]),
            "unknown-check" => input["agent"]["modules"][0]["checks"] = json!(["absent"]),
            "duplicate" => input["agent"]["requirements"][1]["id"] = json!("r-data"),
            _ => input["agent"]["requirements"][0]["evidence_paths"] = json!(["../secret"]),
        }
        assert!(
            session
                .create_task(serde_json::from_value(input).unwrap())
                .is_err(),
            "{case}"
        );
        assert_eq!(
            git(&project, &["worktree", "list", "--porcelain"])
                .matches("worktree ")
                .count(),
            1
        );
    }
}

#[test]
fn invalid_module_dependencies_and_missing_requirement_coverage_do_not_reach_worker() {
    for marker in [
        "bad-module-dependency",
        "bad-requirement-coverage",
        "bad-module-coverage",
        "bad-module-check",
        "bad-requirement-kind",
    ] {
        let (fixture, _, mut input) = setup();
        configure_modules(&mut input);
        input["agent"]["requirement"] = json!(format!("multi-module {marker}"));
        input["agent"]["max_agent_calls"] = json!(1);
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let created = session
            .create_task(serde_json::from_value(input).unwrap())
            .unwrap();
        let id = created["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
        assert!(state.deliveries.is_empty());
        assert!(state.invalid_report.is_some());
        let diagnostic = format!("{} {:?}", state.last_error, state.invalid_report);
        assert!(diagnostic.contains("report-format"), "{diagnostic}");
    }
}

#[test]
fn missing_configured_evidence_is_not_accepted_even_without_auto_merge() {
    let (fixture, _, mut input) = setup();
    configure_modules(&mut input);
    input["agent"]["requirement"] = json!("multi-module missing-module-evidence");
    input["agent"]["auto_merge"] = json!(false);
    input["agent"]["max_agent_calls"] = json!(10);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let progress = agent_workflow::progress(&run).unwrap();
    assert_eq!(
        progress["acceptance"]["requirements"][0]["status"],
        "pending"
    );
    assert_eq!(progress["accepted"], json!(["API", "BUILD"]));
    let state = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(checkpoint.phase, RunPhase::Recover);
    assert_eq!(
        checkpoint.receipts["/publication/check-gate"]["attempts"],
        2
    );
    assert_eq!(
        checkpoint.receipts["/publication/check-gate"]["repairing"],
        false
    );
    assert_eq!(
        checkpoint.receipts["/publication/check-gate"]["artifacts_intact"],
        false
    );
    let calls = state.calls;
    let mut without_referee = state;
    without_referee.config.referee = None;
    fs::write(run.join("workflow.json"), serde_json::to_vec(&without_referee).unwrap()).unwrap();
    session.task_operation(id, "budget", json!({"max_agent_calls":20})).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let waiting = agent_workflow::read(&run).unwrap();
    assert_eq!(waiting.calls, calls, "缺少 Referee 时不能重试已失败的取证");
    assert!(session.list_tasks()[0]["workflow"]["recovery_wait"]["condition"]
        .as_str().unwrap().contains("配置 Referee"));
}

#[test]
fn legacy_continuation_inherits_module_and_requirement_definitions_without_claiming_acceptance() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("state");
    let old = fixture.0.join("old");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("state.json"),json!({"status":"stopped","checks":["actual command"],"modules":[{"id":"data","title":"数据模块","acceptance":["可读取数据"],"checks":["check:1"],"status":"accepted","evidence":["old.log"],"round":8}],"quality_policy":{"requirements":[{"id":"r1","text":"读取数据","module_ids":["data"],"evidence_paths":["app.txt"]}]}}).to_string()).unwrap();
    let session = Session::open(&data, &[], vec![]).unwrap();
    let imported = session
        .service_operation("legacy-import", json!({"path":old}))
        .unwrap();
    let created = session
        .service_operation(
            "legacy-continue",
            json!({"task_id":imported["id"],"input":input}),
        )
        .unwrap();
    let run = data
        .join("native-runs")
        .join(created["id"].as_str().unwrap());
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.config.modules[0]["id"], "data");
    assert!(state.config.modules[0].get("status").is_none());
    assert_eq!(state.config.requirements[0].id, "r1");
    assert_eq!(state.config.checks["check:1"], "actual command");
    let progress = agent_workflow::progress(&run).unwrap();
    assert_eq!(progress["acceptance"]["modules"][0]["status"], "pending");
    assert_eq!(
        progress["acceptance"]["requirements"][0]["status"],
        "pending"
    );
}

#[test]
fn selected_project_checks_survive_budget_resume_and_missing_dependencies_do_not_block_worker() {
    use auto_monitor_core::project_checks::{scan, ScanRequest, Selection};
    let (fixture, project, mut input) = setup();
    fs::create_dir(project.join("tests")).unwrap();
    fs::write(project.join("tests/delivery.test.cjs"),"const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs');test('delivered file',()=>assert.equal(fs.readFileSync('app.txt','utf8'),'delivered'));\n").unwrap();
    fs::write(project.join("package.json"),json!({"scripts":{"test":"node --test tests/delivery.test.cjs"},"devDependencies":{"unused-for-this-check":"1"}}).to_string()).unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "增加真实 Node 验收测试数据"]);
    let found = scan(&ScanRequest {
        cwd: project.clone(),
        task_type: "documentation".into(),
        python: String::new(),
    })
    .unwrap();
    let command = found
        .checks
        .iter()
        .find(|check| check.id == "npm-test")
        .unwrap()
        .command
        .clone();
    let selection = Selection {
        signature: found.signature,
        selected_ids: vec!["npm-test".into()],
        python: found.python,
        task_type: found.task_type,
    };
    input["agent"]["requirement"] = json!("scanned-checks 实现已有测试定义的业务");
    input["agent"]["checks"] = json!({"check:1":command});
    input["agent"]["acceptance_plan"] = json!(selection);
    input["agent"]["max_agent_calls"] = json!(3);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let before = fs::read(run.join("acceptance-preflight.json")).unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 3);
    assert!(state
        .deliveries
        .iter()
        .any(|row| row["kind"] == "candidate"));
    session
        .task_operation(id, "budget", json!({"max_agent_calls":30}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(
        fs::read(run.join("acceptance-preflight.json")).unwrap(),
        before,
        "恢复不应反复探测环境"
    );
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 6);
    assert!(state.config.acceptance_plan.is_some());
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    fs::write(
        project.join("tests/delivery.test.cjs"),
        "// source has changed after delivery",
    )
    .unwrap();
    session
        .task_operation(id, "roles", json!({"worker":state.config.worker}))
        .unwrap();
}

#[test]
fn stale_or_forged_project_check_selection_is_rejected_before_creating_worktrees() {
    use auto_monitor_core::project_checks::{scan, ScanRequest};
    let (fixture, project, mut input) = setup();
    fs::write(project.join("test.cjs"), "throw new Error('must not run')").unwrap();
    let found = scan(&ScanRequest {
        cwd: project.clone(),
        task_type: "documentation".into(),
        python: String::new(),
    })
    .unwrap();
    let command = found
        .checks
        .iter()
        .find(|check| check.id == "node-test")
        .unwrap()
        .command
        .clone();
    input["agent"]["acceptance_plan"] = json!({"signature":found.signature,"python":found.python,"task_type":"documentation","selected_ids":["node-test"]});
    input["agent"]["checks"] = json!({"check:1":command});
    let session = Session::open(&fixture.0.join("data"), &[], vec![]).unwrap();
    let mut forged = input.clone();
    forged["agent"]["checks"] = json!({"check:1":"touch forbidden"});
    assert!(session
        .create_task(serde_json::from_value(forged).unwrap())
        .unwrap_err()
        .contains("验收命令不一致"));
    fs::write(project.join("test.cjs"), "// changed").unwrap();
    assert!(session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap_err()
        .contains("重新扫描"));
    assert_eq!(
        git(&project, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    let fresh = scan(&ScanRequest {
        cwd: project.clone(),
        task_type: "documentation".into(),
        python: String::new(),
    })
    .unwrap();
    let command = fresh
        .checks
        .iter()
        .find(|check| check.id == "node-test")
        .unwrap()
        .command
        .clone();
    let mut input = serde_json::json!({"name":"检查未提交入口","agent":{"task_type":"documentation","cwd":project,"requirement":"核对已有检查","worker":{"program":std::env::current_exe().unwrap()},"reviewer":{"program":std::env::current_exe().unwrap()}}});
    input["agent"]["cwd"] = json!(project);
    input["agent"]["acceptance_plan"] = json!({"signature":fresh.signature,"python":fresh.python,"task_type":"documentation","selected_ids":["node-test"]});
    input["agent"]["checks"] = json!({"check:1":command});
    assert!(session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap_err()
        .contains("未进入任务工作副本"));
    assert_eq!(
        git(&project, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    assert!(git(&project, &["branch", "--list", "auto-monitor/*"]).is_empty());
    assert!(!project.join("forbidden").exists());
}

#[test]
fn metered_budgets_recover_captured_usage_and_preserve_the_candidate_without_replanning() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("交付 app.txt metered-usage");
    input["agent"]["max_tokens"] = json!(24);
    input["agent"]["max_cost_usd"] = json!(1.0);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!((state.calls, state.provider_usage.tokens), (2, 24));
    assert_eq!(state.provider_usage.cost_usd, 0.04);
    assert_eq!(
        open_run(&state.checkpoint_directory, &state.binding)
            .unwrap()
            .phase,
        RunPhase::Execute
    );
    assert!(!state.workspace.join("app.txt").exists());
    assert_eq!(state.usage_reports.len(), 2);
    session
        .task_operation(id, "budget", json!({"max_tokens":1000,"max_cost_usd":0.06}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!((state.calls, state.provider_usage.tokens), (3, 36));
    assert_eq!(state.provider_usage.cost_usd, 0.06);
    assert_eq!(
        open_run(&state.checkpoint_directory, &state.binding)
            .unwrap()
            .phase,
        RunPhase::Review
    );
    assert_eq!(
        fs::read_to_string(state.workspace.join("app.txt")).unwrap(),
        "delivered"
    );
    assert!(!project.join("app.txt").exists());
    let candidate = state.binding.clone();
    // Recover an unaccounted terminal log without changing the routed checkpoint or candidate.
    let mut interrupted = state.clone();
    interrupted.provider_usage.tokens = 24;
    interrupted.provider_usage.cost_usd = 0.04;
    interrupted.provider_usage.reported_turns = 2;
    interrupted.provider_usage.accounted_calls = 2;
    fs::write(
        run.join("workflow.json"),
        serde_json::to_vec(&interrupted).unwrap(),
    )
    .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let recovered = agent_workflow::read(&run).unwrap();
    assert_eq!((recovered.calls, recovered.provider_usage.tokens), (3, 36));
    assert_eq!(recovered.provider_usage.cost_usd, 0.06);
    assert_eq!(recovered.binding, candidate);
    assert_eq!(recovered.provider_usage.unknown_cost_turns, 0);
    assert!(session
        .task_operation(id, "budget", json!({"max_tokens":35}))
        .is_err());
    assert!(session
        .task_operation(id, "budget", json!({"max_cost_usd":0.05}))
        .is_err());
    drop(session);
    let session = Session::open(&data, &[], vec![]).unwrap();
    session
        .task_operation(id, "budget", json!({"max_cost_usd":1}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let completed = agent_workflow::read(&run).unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded");
    assert_eq!((completed.calls, completed.provider_usage.tokens), (6, 72));
    assert_eq!(completed.provider_usage.cost_usd, 0.12);
    assert_eq!(completed.provider_usage.accounted_calls, 6);
    assert_eq!(completed.usage_reports.len(), 6);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let mut old: Value =
        serde_json::from_slice(&fs::read(run.join("workflow.json")).unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("provider_usage");
    let original = serde_json::to_vec(&old).unwrap();
    fs::write(run.join("workflow.json"), &original).unwrap();
    let migrated = agent_workflow::read(&run).unwrap();
    assert_eq!(migrated.provider_usage.tokens, 72);
    assert_eq!(migrated.provider_usage.cost_usd, 0.12);
    assert_eq!(
        fs::read(run.join("workflow.json")).unwrap(),
        original,
        "只读查询不得写回旧检查点"
    );
}

#[test]
fn missing_cost_waits_only_when_its_limit_is_enabled_and_disabling_it_keeps_unknown_usage() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("交付 metered-usage missing-cost");
    input["agent"]["max_cost_usd"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 1);
    assert_eq!(state.provider_usage.unknown_cost_turns, 1);
    assert_eq!(state.provider_usage.unknown_token_turns, 0);
    assert!(
        session.list_tasks()[0]["workflow"]["recovery_wait"]["condition"]
            .as_str()
            .unwrap()
            .contains("未报告费用")
    );
    session
        .task_operation(id, "budget", json!({"max_cost_usd":0,"max_tokens":1000}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 6);
    assert_eq!(state.provider_usage.tokens, 72);
    assert_eq!(state.provider_usage.unknown_cost_turns, 6);
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded");
}

#[test]
fn evolution_keeps_usage_across_cycles_and_uses_the_same_journal_after_raising_caps() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("交付 metered-usage");
    input["agent"]["max_tokens"] = json!(72);
    let data = fixture.0.join("data");
    let stopped = auto_monitor_core::native_evolution::run(&data, input.clone(), 3).unwrap();
    assert_eq!(stopped["status"], "waiting");
    assert_eq!(stopped["calls"], 6);
    assert_eq!(stopped["provider_usage"]["tokens"], 72);
    assert_eq!(stopped["history"].as_array().unwrap().len(), 1);
    input["agent"]["max_tokens"] = json!(1000);
    let completed = auto_monitor_core::native_evolution::run(&data, input.clone(), 3).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 12);
    assert_eq!(completed["provider_usage"]["tokens"], 144);
    assert_eq!(completed["provider_usage"]["cost_usd"], 0.24);
    let reopened = auto_monitor_core::native_evolution::run(&data, input, 3).unwrap();
    assert_eq!(reopened["provider_usage"], completed["provider_usage"]);
}

#[test]
fn interrupted_plan_recovers_terminal_usage_and_captured_report_once_before_next_call() {
    use std::sync::atomic::AtomicU8;
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("交付 metered-usage");
    input["agent"]["max_tokens"] = json!(12);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let mut before = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&before.checkpoint_directory, &before.binding).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    before.calls = 1;
    before.active_since = Some(before.updated_at);
    save_run(&before.checkpoint_directory, &checkpoint).unwrap();
    fs::write(
        run.join("workflow.json"),
        serde_json::to_vec(&before).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        agent_workflow::run(&run, &AtomicU8::new(0), |_, _| {}).unwrap(),
        agent_workflow::WorkflowOutcome::Waiting(_)
    ));
    let recovered = agent_workflow::read(&run).unwrap();
    assert_eq!((recovered.calls, recovered.provider_usage.tokens), (1, 12));
    assert_eq!(recovered.provider_usage.cost_usd, 0.02);
    assert_eq!(recovered.provider_usage.unknown_token_turns, 0);
    assert_eq!(
        open_run(&recovered.checkpoint_directory, &recovered.binding)
            .unwrap()
            .phase,
        RunPhase::Coverage
    );
    let receipt = open_run(&recovered.checkpoint_directory, &recovered.binding).unwrap();
    assert_eq!(receipt.budget.used["tokens"], 12);
    assert_eq!(receipt.budget.used["cost_usd"], 0.02);
    assert_eq!(receipt.budget.authorized["tokens"], 12);
    assert_eq!(recovered.usage_reports.len(), 1);
    session
        .task_operation(id, "budget", json!({"max_tokens":1000}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let final_state = agent_workflow::read(&run).unwrap();
    assert_eq!(
        (final_state.calls, final_state.provider_usage.tokens),
        (6, 72)
    );
}

#[test]
fn shared_history_quota_waits_without_spending_calls_and_resumes_after_the_cap_changes() {
    let (fixture, project, mut input) = setup();
    fs::write(
        project.join(".git/quota-test.bin"),
        vec![0u8; 2 * 1024 * 1024],
    )
    .unwrap();
    input["agent"]["max_history_mb"] = json!(1);
    input["agent"]["file_size_mb"] = json!(16);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 0);
    let binding = state.binding.clone();
    let detail = session.list_tasks();
    assert_eq!(
        detail[0]["workflow"]["recovery_wait"]["probe"]["kind"],
        "shared_storage_available"
    );
    assert!(detail[0]["workflow"]["recovery_wait"]["condition"]
        .as_str()
        .unwrap()
        .contains("Git 历史已达到"));
    let observation = session
        .task_operation(id, "resource-usage", json!({}))
        .unwrap();
    assert_eq!(observation["history"]["complete"], true);
    assert!(observation["history"]["bytes"].as_u64().unwrap() >= 2 * 1024 * 1024);
    assert!(session
        .task_operation(id, "budget", json!({"max_history_mb":-1}))
        .is_err());
    session
        .task_operation(id, "budget", json!({"max_history_mb":8}))
        .unwrap();
    assert_eq!(agent_workflow::read(&run).unwrap().binding, binding);
    drop(session);
    let session = Session::open(&data, &[], vec![]).unwrap();
    let listener = session.control_listener(|_| {});
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while session.list_tasks()[0]["status"] != "Succeeded" && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    drop(listener);
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 6);
    let execution: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000003/execution.json")).unwrap())
            .unwrap();
    assert_eq!(execution["file_size_mb"], 16);
    assert_eq!(
        fs::metadata(project.join(".git/quota-test.bin"))
            .unwrap()
            .len(),
        2 * 1024 * 1024,
        "不得清理共享历史来通过配额"
    );
}
#[test]
fn shared_build_cache_quota_keeps_unknown_cache_data_and_explicit_disable_preserves_usage() {
    let (fixture, project, mut input) = setup();
    fs::write(
        project.join(".git/info/exclude"),
        "/target/auto-monitor-shared/\n",
    )
    .unwrap();
    let cache = project.join("target/auto-monitor-shared/unknown");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("large.bin"), vec![0u8; 2 * 1024 * 1024]).unwrap();
    input["agent"]["max_shared_cache_mb"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 0);
    let prune = session
        .task_operation(id, "cache-cleanup", json!({"preview":false}))
        .unwrap();
    assert_eq!(prune["repositories"][0]["result"]["removed_bytes"], 0);
    assert!(cache.join("large.bin").exists());
    session
        .task_operation(id, "budget", json!({"max_shared_cache_mb":0}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded");
    assert!(cache.join("large.bin").exists());
}
#[test]
fn process_limits_are_validated_without_charging_an_external_daemon_or_creating_a_worktree() {
    let (fixture, _, mut input) = setup();
    input["agent"]["memory_mb"] = json!(1_048_577);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    assert!(session
        .create_task(serde_json::from_value(input.clone()).unwrap())
        .is_err());
    input["agent"]["memory_mb"] = json!(256);
    input["agent"]["worker"]["provider"] = json!("paseo");
    input["agent"]["worker"]["args"] = json!([]);
    assert!(session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap_err()
        .contains("独立 daemon"));
    assert!(session.list_tasks().is_empty());
}

#[test]
fn an_active_worker_stops_for_shared_growth_and_resumes_after_space_is_released() {
    let (fixture, project, mut input) = setup();
    let cache = project.join("target/auto-monitor-shared/external-data");
    fs::create_dir_all(&cache).unwrap();
    fs::write(
        project.join(".git/info/exclude"),
        "/target/auto-monitor-shared/\n",
    )
    .unwrap();
    input["agent"]["requirement"] = json!("quota-grow-during-worker：保留候选后完成交付");
    input["agent"]["max_shared_cache_mb"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let handle = session.start_task(id, |_| {}).unwrap();
    let ready = run.join("turns/000003/quota-active-ready");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready.exists() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(ready.exists());
    assert!(
        session
            .task_operation(id, "resource-usage", json!({}))
            .is_ok(),
        "运行中应支持读取资源统计"
    );
    fs::write(cache.join("growth.bin"), vec![0u8; 2 * 1024 * 1024]).unwrap();
    handle.join().unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 3);
    assert!(!state.workspace.join("app.txt").exists());
    let execution: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000003/execution.json")).unwrap())
            .unwrap();
    assert!(execution["resource_error"]
        .as_str()
        .unwrap()
        .contains("共享编译缓存已达到"));
    fs::remove_file(cache.join("growth.bin")).unwrap();
    session
        .task_operation(id, "resource-usage", json!({}))
        .unwrap();
    let listener = session.control_listener(|_| {});
    let until = std::time::Instant::now() + std::time::Duration::from_secs(25);
    while session.list_tasks()[0]["status"] != "Succeeded" && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    drop(listener);
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 7);
}

#[test]
fn a_native_file_limit_failure_waits_for_configuration_instead_of_spending_referee_calls() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("file-limit-failure：限制恢复后完成原交付");
    input["agent"]["file_size_mb"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(
        state.calls,
        3,
        "execution={} stderr={}",
        fs::read_to_string(run.join("turns/000003/execution.json")).unwrap(),
        fs::read_to_string(run.join("turns/000003/stderr.log")).unwrap()
    );
    let execution: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000003/execution.json")).unwrap())
            .unwrap();
    assert_eq!(execution["resource_limit"], "file_size");
    assert!(
        fs::metadata(run.join("turns/000003/large-output.bin"))
            .unwrap()
            .len()
            <= 1024 * 1024
    );
    session
        .task_operation(id, "budget", json!({"file_size_mb":4}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded");
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 7);
}

#[test]
fn explicit_archive_preserves_evidence_and_restores_without_starting_work() {
    {
        let action = "archive";
        let (fixture, project, input) = setup();
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session
            .create_task(serde_json::from_value(input).unwrap())
            .unwrap();
        let id = task["id"].as_str().unwrap().to_owned();
        session.start_task(&id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(&id);
        let before = fs::read(run.join("workflow.json")).unwrap();
        let head = git(&project, &["rev-parse", "HEAD"]);
        let archived = session.task_operation(&id, action, json!({})).unwrap();
        assert_eq!(archived["evidence_retained"], true);
        assert!(archived["at"].as_u64().unwrap() > 0);
        assert!(session.list_tasks().is_empty());
        let rows = session.service_operation("archives", json!({})).unwrap();
        assert_eq!(rows["tasks"][0]["archive"]["action"], action);
        let detail = session
            .service_operation("archive-detail", json!({"task_id":id}))
            .unwrap();
        assert_eq!(detail["workflow_detail"]["workflow"]["calls"], 6);
        assert_eq!(
            detail["workflow_detail"]["checkpoint"]["accepted"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let logs=session.service_operation("archive-log",json!({"task_id":id,"module_id":"agent","attempt":1,"stream":"stdout","limit":1024})).unwrap();
        assert!(!logs["bytes"].as_array().unwrap().is_empty());
        assert!(session
            .service_operation(
                "archive-log",
                json!({"task_id":id,"module_id":"../bad","attempt":1,"stream":"stdout"})
            )
            .is_err());
        drop(session);
        let reopened = Session::open(&data, &[], vec![]).unwrap();
        reopened
            .service_operation("restore-task", json!({"task_id":id}))
            .unwrap();
        assert_eq!(reopened.list_tasks()[0]["status"], "Succeeded");
        assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
        assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
        assert!(reopened
            .service_operation("restore-task", json!({"task_id":id}))
            .is_err());
        reopened.task_operation(&id, action, json!({})).unwrap();
        assert_eq!(
            reopened.service_operation("archives", json!({})).unwrap()["total"],
            1
        );
    }
}
#[test]
fn archiving_stops_preview_and_restore_preserves_pending_inputs_without_auto_run() {
    use std::net::TcpStream;
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    let run = data.join("native-runs").join(&id);
    agent_workflow::submit_input(&run, "directions", &json!({"text":"恢复后保留的需求"})).unwrap();
    let preview = session
        .task_operation(&id, "preview-start", json!({"mode":"static"}))
        .unwrap();
    session.task_operation(&id, "archive", json!({})).unwrap();
    let address = preview["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("http://")
        .trim_end_matches('/');
    // Other parallel role tests may have forked just before Preview dropped its listener.
    // CLOEXEC closes that inherited descriptor on exec; require bounded closure, not an immediate race.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while TcpStream::connect(address).is_ok() {
        assert!(
            std::time::Instant::now() < until,
            "归档后预览监听端口未关闭"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    session
        .service_operation("restore-task", json!({"task_id":id}))
        .unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Paused
    );
    let listener = session.control_listener(|_| {});
    std::thread::sleep(std::time::Duration::from_millis(450));
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 0);
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Paused
    );
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
    drop(listener);
}
#[test]
fn malformed_archives_are_visible_and_cannot_overwrite_an_active_task() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.task_operation(id, "archive", json!({})).unwrap();
    let active = data.join("native-tasks").join(format!("{id}.json"));
    fs::write(&active, "keep active record").unwrap();
    assert!(session
        .service_operation("restore-task", json!({"task_id":id}))
        .is_err());
    assert_eq!(fs::read_to_string(active).unwrap(), "keep active record");
    fs::write(data.join("native-archive/broken.json"), "not json").unwrap();
    let rows = session.service_operation("archives", json!({})).unwrap();
    assert_eq!(rows["total"], 2);
    assert!(rows["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == "broken" && r["error"].is_string()));
    assert!(session
        .service_operation("archive-detail", json!({"task_id":"../task-1"}))
        .is_err());
}
fn pause_with_captured_worker(session: &Session, id: &str) {
    use auto_monitor_core::console_session::ModuleEvent;
    use std::sync::{atomic::AtomicBool, Arc};
    let controller = session.clone();
    let target = id.to_owned();
    let once = Arc::new(AtomicBool::new(false));
    session
        .start_task(id, move |event| {
            if let ModuleEvent::Output { bytes, .. } = event.event {
                if String::from_utf8_lossy(&bytes).contains("native-worker-evidence-saved")
                    && !once.swap(true, Ordering::SeqCst)
                {
                    controller.control_task(&target, "pause").unwrap();
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
#[test]
fn corrected_report_keeps_original_output_requires_current_binding_and_resumes_the_candidate() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    pause_with_captured_worker(&session, id);
    let run = data.join("native-runs").join(id);
    let before = agent_workflow::read(&run).unwrap();
    let raw = fs::read(run.join("turns/000003/report.json")).unwrap();
    let draft = session
        .task_operation(id, "report-draft", json!({}))
        .unwrap();
    assert_eq!(draft["can_edit"], true);
    let mut report = draft["report"].clone();
    report["candidate_id"] = json!("wrong");
    assert!(session
        .task_operation(
            id,
            "retry-report",
            json!({"report":report,"revision":draft["revision"]})
        )
        .is_err());
    assert_eq!(agent_workflow::read(&run).unwrap().pending, before.pending);
    report = draft["report"].clone();
    report["summary"] = json!("修正保存的角色结论说明");
    let saved = session
        .task_operation(
            id,
            "retry-report",
            json!({"report":report,"revision":draft["revision"]}),
        )
        .unwrap();
    assert_eq!(saved["saved"], true);
    assert!(saved["at"].as_u64().unwrap() > 0);
    assert!(session
        .task_operation(
            id,
            "retry-report",
            json!({"report":report,"revision":draft["revision"]})
        )
        .is_err());
    let audit: Value =
        serde_json::from_slice(&fs::read(run.join(saved["audit"].as_str().unwrap())).unwrap())
            .unwrap();
    assert_eq!(audit["operator"], "user");
    assert_eq!(audit["original"], before.pending.unwrap());
    assert_eq!(fs::read(run.join("turns/000003/report.json")).unwrap(), raw);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 6);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}
#[test]
fn report_correction_transaction_recovers_after_audit_write_failure() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    pause_with_captured_worker(&session, &id);
    let run = data.join("native-runs").join(&id);
    let draft = session
        .task_operation(&id, "report-draft", json!({}))
        .unwrap();
    let mut report = draft["report"].clone();
    report["summary"] = json!("恢复写入中的报告修正");
    fs::write(run.join("report-corrections"), "blocked").unwrap();
    assert!(session
        .task_operation(
            &id,
            "retry-report",
            json!({"report":report,"revision":draft["revision"]})
        )
        .is_err());
    assert!(run.join("report-update.json").is_file());
    fs::remove_file(run.join("report-corrections")).unwrap();
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    reopened.start_task(&id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        reopened.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 6);
    assert!(!run.join("report-update.json").exists());
    assert_eq!(
        fs::read_dir(run.join("report-corrections"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn an_invalid_planning_report_can_be_corrected_from_its_saved_waiting_stage() {
    let (fixture, _, mut input) = setup();
    configure_modules(&mut input);
    input["agent"]["requirement"] = json!("multi-module bad-module-coverage");
    input["agent"]["max_agent_calls"] = json!(1);
    input["agent"]["referee"] = Value::Null;
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let mut original = agent_workflow::read(&run).unwrap();
    assert!(original.pending.is_none());
    assert!(original.invalid_report.is_some());
    assert_eq!(original.invalid_report_phase, Some(RunPhase::Plan));
    original.failed_stage = Some(RunPhase::Execute);
    fs::write(run.join("workflow.json"), serde_json::to_vec(&original).unwrap()).unwrap();
    let draft = session
        .task_operation(id, "report-draft", json!({}))
        .unwrap();
    assert_eq!(draft["stage"], "plan");
    let initial_checkpoint = open_run(&original.checkpoint_directory, &original.binding).unwrap();
    let original_report = fs::read(run.join("turns/000001/report.json")).unwrap();
    let mut report = draft["report"].clone();
    report["plan"][0]["criterion_ids"] = json!(["data:1", "data:2"]);
    session
        .task_operation(
            id,
            "retry-report",
            json!({"report":report,"revision":draft["revision"]}),
        )
        .unwrap();
    let corrected = agent_workflow::read(&run).unwrap();
    assert_eq!(corrected.calls, original.calls);
    assert_eq!(corrected.elapsed_seconds, original.elapsed_seconds);
    assert_eq!(corrected.failed_stage, original.failed_stage);
    assert_eq!(corrected.pending_phase, Some(RunPhase::Plan));
    assert!(corrected.invalid_report.is_none() && corrected.invalid_report_phase.is_none());
    assert_eq!(open_run(&corrected.checkpoint_directory, &corrected.binding).unwrap().budget, initial_checkpoint.budget);
    assert_eq!(fs::read(run.join("turns/000001/report.json")).unwrap(), original_report);
    session
        .task_operation(id, "budget", json!({"max_agent_calls":30}))
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded,
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 8);
}

#[test]
fn execution_settings_reach_roles_stop_idle_or_excess_output_and_resume_without_resetting_budget() {
    for (marker, field, value, reason) in [
        ("policy-idle-once", "idle_timeout_seconds", 1, "no output"),
        (
            "policy-output-once",
            "max_output_bytes",
            1024,
            "output limit",
        ),
    ] {
        let (fixture, _, mut input) = setup();
        input["agent"]["requirement"] = json!(marker);
        input["agent"]["referee"] = Value::Null;
        input["agent"]["turn_timeout_seconds"] = json!(0);
        input["agent"][field] = json!(value);
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session
            .create_task(serde_json::from_value(input).unwrap())
            .unwrap();
        let id = task["id"].as_str().unwrap();
        let run = data.join("native-runs").join(id);
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let before = agent_workflow::read(&run).unwrap();
        assert_eq!(before.calls, 3);
        let execution: Value =
            serde_json::from_slice(&fs::read(run.join("turns/000003/execution.json")).unwrap())
                .unwrap();
        assert_eq!(execution["execution_policy"][field], value);
        assert!(
            execution["interruption"].as_str().unwrap().contains(reason),
            "{execution}"
        );
        if marker.contains("output") {
            assert!(
                fs::metadata(run.join("turns/000003/stdout.log"))
                    .unwrap()
                    .len()
                    + fs::metadata(run.join("turns/000003/stderr.log"))
                        .unwrap()
                        .len()
                    <= 1024
            );
        }
        session.task_operation(id,"execution-settings",json!({"turn_timeout_seconds":10,"idle_timeout_seconds":0,"max_output_bytes":8*1024*1024})).unwrap();
        let after = agent_workflow::read(&run).unwrap();
        assert_eq!(before.binding, after.binding);
        assert_eq!(before.calls, after.calls);
        assert_eq!(before.elapsed_seconds, after.elapsed_seconds);
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        assert_eq!(
            session.tasks()[0].status,
            auto_monitor_core::RunStatus::Succeeded,
            "{}",
            session.list_tasks()[0]
        );
        assert_eq!(agent_workflow::read(&run).unwrap().calls, 7);
    }
}
#[test]
fn bounded_transport_recovery_retries_the_reviewer_without_reexecuting_the_worker() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("policy-network-once");
    input["agent"]["referee"] = Value::Null;
    input["agent"]["network_retry_seconds"] = json!(1);
    input["agent"]["retry_delay_seconds"] = json!(0);
    input["agent"]["idle_timeout_seconds"] = json!(0);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let before = agent_workflow::read(&run).unwrap();
    assert_eq!(before.calls, 4);
    let wait: Value =
        serde_json::from_slice(&fs::read(run.join("recovery-wait.json")).unwrap()).unwrap();
    assert_eq!(wait["probe"]["kind"], "transport_retry");
    assert_eq!(wait["probe"]["seconds"], 0);
    let execution: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000004/execution.json")).unwrap())
            .unwrap();
    assert_eq!(execution["network_retry_exhausted"], true);
    let listener = session.control_listener(|_| {});
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while session.tasks()[0].status != auto_monitor_core::RunStatus::Succeeded {
        assert!(
            std::time::Instant::now() < until,
            "{}",
            session.list_tasks()[0]
        );
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    drop(listener);
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, 7);
    assert_eq!(before.binding.input_revision, after.binding.input_revision);
    assert_eq!(
        after
            .deliveries
            .iter()
            .filter(|r| r["kind"] == "candidate" && r["task_id"] == "BUILD")
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}
#[test]
fn authentication_failures_are_not_automatically_retried_as_transient_network_errors() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("policy-auth-failure");
    input["agent"]["referee"] = Value::Null;
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let wait: Value = serde_json::from_slice(
        &fs::read(data.join("native-runs").join(id).join("recovery-wait.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(wait["probe"]["kind"], "configuration_changed");
}

#[test]
fn provider_quota_waits_in_review_and_resumes_without_business_arbitration() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("policy-provider-quota");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let before = agent_workflow::read(&run).unwrap();
    let wait: Value = serde_json::from_slice(&fs::read(run.join("recovery-wait.json")).unwrap()).unwrap();
    assert_eq!(before.calls, 4);
    assert_eq!(wait["resume_phase"], "review");
    assert_eq!(wait["probe"]["kind"], "configuration_changed");
    assert!(before.last_error.contains("额度"), "{}", before.last_error);
    let mut reviewer = serde_json::to_value(&before.config.reviewer).unwrap();
    reviewer["model"] = json!("repaired");
    session.task_operation(id, "roles", json!({"reviewer":reviewer})).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(session.tasks()[0].status, auto_monitor_core::RunStatus::Succeeded);
    assert_eq!(after.calls, 7);
    assert_eq!(before.binding.input_revision, after.binding.input_revision);
    assert_eq!(after.deliveries.iter().filter(|row| row["kind"] == "candidate" && row["task_id"] == "BUILD").count(), 1);
    assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
}
#[test]
fn invalid_execution_settings_do_not_create_worktrees_or_change_saved_configuration() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    for patch in [
        json!({"max_output_bytes":0}),
        json!({"max_output_bytes":67108865}),
        json!({"idle_timeout_seconds":604801}),
        json!({"retry_delay_seconds":61}),
        json!({"network_retry_seconds":86401}),
    ] {
        let mut bad = input.clone();
        for (k, v) in patch.as_object().unwrap() {
            bad["agent"][k] = v.clone();
        }
        assert!(session
            .create_task(serde_json::from_value(bad).unwrap())
            .is_err());
        assert_eq!(
            git(&project, &["worktree", "list", "--porcelain"])
                .matches("worktree ")
                .count(),
            1
        );
    }
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let before = fs::read(run.join("workflow.json")).unwrap();
    assert!(session
        .task_operation(
            id,
            "execution-settings",
            json!({"idle_timeout_seconds":2,"max_output_bytes":0})
        )
        .is_err());
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
}

#[test]
fn transport_retry_limit_survives_reopening_and_pause_blocks_automatic_recovery() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("policy-network-always");
    input["agent"]["referee"] = Value::Null;
    input["agent"]["network_retry_seconds"] = json!(1);
    input["agent"]["retry_delay_seconds"] = json!(60);
    input["agent"]["idle_timeout_seconds"] = json!(0);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap().to_owned();
    let run = data.join("native-runs").join(&id);
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    let binding = agent_workflow::read(&run).unwrap().binding;
    session.control_task(&id, "pause").unwrap();
    probe_now(&run);
    let listener = session.control_listener(|_| {});
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 4);
    drop(listener);
    // Explicit resume retains the candidate; subsequent retries are bounded.
    session.start_task(&id, |_| {}).unwrap().join().unwrap();
    let listener = session.control_listener(|_| {});
    for calls in 6..=8 {
        probe_now(&run);
        wait_for_native(&session, &id, |task| {
            task["status"] == "Failed" && task["workflow"]["calls"] == calls
        });
    }
    drop(listener);
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    let record: Value =
        serde_json::from_slice(&fs::read(run.join("recovery-wait.json")).unwrap()).unwrap();
    assert_eq!(record["attempts"], 3);
    assert!(
        record["next_probe_at"].as_u64().unwrap() >= record["last_probe_at"].as_u64().unwrap() + 60
    );
    probe_now(&run);
    let _listener = reopened.control_listener(|_| {});
    wait_for_native(&reopened, &id, |task| {
        task["workflow"]["recovery_wait"]["last_error"]
            .as_str()
            .is_some_and(|s| s.contains("自动恢复 3 次"))
    });
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, 8);
    assert_eq!(after.binding, binding);
    assert_eq!(
        after
            .deliveries
            .iter()
            .filter(|r| r["kind"] == "candidate" && r["task_id"] == "BUILD")
            .count(),
        1
    );
}

#[test]
fn business_progress_and_immutable_git_conclusions_survive_worktree_cleanup_and_report_edits() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    assert!(session
        .task_operation(id, "business-progress", json!({}))
        .unwrap()["assignments"]
        .as_array()
        .unwrap()
        .is_empty());
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let before = fs::read(run.join("workflow.json")).unwrap();
    let index_before = fs::read(project.join(".git/index")).unwrap();
    let progress = session
        .task_operation(id, "business-progress", json!({}))
        .unwrap();
    let rows = progress["assignments"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .all(|r| r["status"] == "available" && r["accepted_at"].as_u64().is_some_and(|at| at > 0)));
    let detail = session
        .task_operation(
            id,
            "git-record",
            json!({"delivery_id":rows[0]["delivery_id"]}),
        )
        .unwrap();
    assert_eq!(detail["audit"]["status"], "verified");
    assert!(detail["patch"].as_str().unwrap().contains("+delivered"));
    assert_eq!(detail["audit"]["content"]["reviewer"]["action"], "accept");
    assert_eq!(detail["audit"]["content"]["worker"]["action"], "submit");
    assert_eq!(detail["present_in_source"], true);
    let audit_commit = detail["audit"]["commit"].as_str().unwrap();
    assert_eq!(
        git(&project, &["ls-tree", "--name-only", audit_commit]),
        "record.json"
    );
    fs::write(
        run.join("turns/000004/report.json"),
        "modified local report",
    )
    .unwrap();
    let again = session
        .task_operation(
            id,
            "git-record",
            json!({"delivery_id":rows[0]["delivery_id"]}),
        )
        .unwrap();
    assert_eq!(detail["audit"], again["audit"]);
    assert!(session
        .task_operation(
            id,
            "git-record",
            json!({"delivery_id":git(&project,&["rev-parse","HEAD"])})
        )
        .is_err());
    assert_eq!(fs::read(project.join(".git/index")).unwrap(), index_before);
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
    let workspace = agent_workflow::read(&run).unwrap().workspace;
    assert!(!workspace.exists(), "完成后应已清理已合并工作副本");
}
#[test]
fn audit_archival_and_restore_verify_the_bundle_preserve_code_and_refuse_stale_or_tampered_inputs()
{
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let before = fs::read(run.join("workflow.json")).unwrap();
    let source = git(&project, &["rev-parse", "HEAD"]);
    let index_before = fs::read(project.join(".git/index")).unwrap();
    let preview = session
        .task_operation(id, "audit-history", json!({"operation":"cleanup"}))
        .unwrap();
    assert_eq!(preview["repositories"][0]["selected"], true);
    assert!(session
        .task_operation(
            id,
            "audit-history",
            json!({"operation":"cleanup","apply":true,"revision":"stale"})
        )
        .is_err());
    let reference = preview["repositories"][0]["reference"].as_str().unwrap();
    let head = git(&project, &["rev-parse", reference]);
    let applied = session
        .task_operation(
            id,
            "audit-history",
            json!({"operation":"cleanup","apply":true,"revision":preview["revision"]}),
        )
        .unwrap();
    assert!(applied["errors"].as_array().unwrap().is_empty());
    assert!(!Command::new("git")
        .arg("-C")
        .arg(&project)
        .args(["show-ref", "--verify", reference])
        .output()
        .unwrap()
        .status
        .success());
    let progress = session
        .task_operation(id, "business-progress", json!({}))
        .unwrap();
    let delivery = &progress["assignments"][0]["delivery_id"];
    assert_eq!(
        session
            .task_operation(id, "git-record", json!({"delivery_id":delivery}))
            .unwrap()["audit"]["status"],
        "archived"
    );
    let bundle = run
        .join("git-audit-archives/main")
        .join(format!("{head}.bundle"));
    let bytes = fs::read(&bundle).unwrap();
    assert!(bytes.len() < 256 * 1024, "审计归档不应重复包含源码");
    fs::write(&bundle, b"broken pack").unwrap();
    let preview = session
        .task_operation(id, "audit-history", json!({"operation":"restore"}))
        .unwrap();
    let failed = session
        .task_operation(
            id,
            "audit-history",
            json!({"operation":"restore","apply":true,"revision":preview["revision"]}),
        )
        .unwrap();
    assert_eq!(failed["errors"].as_array().unwrap().len(), 1);
    fs::write(&bundle, bytes).unwrap();
    git(&project, &["gc", "--prune=now"]);
    let preview = session
        .task_operation(id, "audit-history", json!({"operation":"restore"}))
        .unwrap();
    let restored = session
        .task_operation(
            id,
            "audit-history",
            json!({"operation":"restore","apply":true,"revision":preview["revision"]}),
        )
        .unwrap();
    assert!(
        restored["errors"].as_array().unwrap().is_empty(),
        "{restored}"
    );
    assert_eq!(git(&project, &["rev-parse", reference]), head);
    assert_eq!(
        session
            .task_operation(id, "git-record", json!({"delivery_id":delivery}))
            .unwrap()["audit"]["status"],
        "verified"
    );
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), source);
    assert_eq!(fs::read(project.join(".git/index")).unwrap(), index_before);
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
}
#[test]
fn audit_ref_migration_preserves_checked_out_branches_and_repeats_an_interrupted_migration() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let path = run.join("git-audit.json");
    let mut index: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let reference = index["repositories"]["main"]["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    let old = reference.replace("refs/auto-monitor-audit/", "refs/heads/auto-monitor-audit/");
    let head = index["repositories"]["main"]["head"]
        .as_str()
        .unwrap()
        .to_owned();
    git(&project, &["update-ref", &old, &head]);
    git(&project, &["update-ref", "-d", &reference, &head]);
    index["repositories"]["main"]["reference"] = json!(old);
    fs::write(&path, index.to_string()).unwrap();
    let checkout = fixture.0.join("audit-checkout");
    git(
        &project,
        &[
            "worktree",
            "add",
            checkout.to_str().unwrap(),
            old.strip_prefix("refs/heads/").unwrap(),
        ],
    );
    let preview = session
        .task_operation(id, "audit-history", json!({"operation":"migrate"}))
        .unwrap();
    assert_eq!(preview["repositories"][0]["selected"], false);
    git(
        &project,
        &["worktree", "remove", checkout.to_str().unwrap()],
    );
    // Simulate a stopped migration after creating the new pin, before metadata/deleting the old pin.
    git(&project, &["update-ref", &reference, &head]);
    let preview = session
        .task_operation(id, "audit-history", json!({"operation":"migrate"}))
        .unwrap();
    assert_eq!(preview["repositories"][0]["selected"], true);
    let result = session
        .task_operation(
            id,
            "audit-history",
            json!({"operation":"migrate","apply":true,"revision":preview["revision"]}),
        )
        .unwrap();
    assert!(result["errors"].as_array().unwrap().is_empty());
    assert_eq!(git(&project, &["rev-parse", &reference]), head);
    assert!(!Command::new("git")
        .arg("-C")
        .arg(&project)
        .args(["show-ref", "--verify", &old])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(
        session
            .task_operation(id, "audit-history", json!({"operation":"migrate"}))
            .unwrap()["repositories"][0]["selected"],
        false
    );
}
#[test]
fn unfinished_deliveries_keep_their_audit_ref_and_missing_checks_do_not_become_available() {
    let (fixture, _project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(4);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let preview = session
        .task_operation(id, "audit-history", json!({"operation":"cleanup"}))
        .unwrap();
    assert_eq!(preview["repositories"][0]["selected"], false);
    assert!(preview["repositories"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("尚未完成"));
    let rows = session
        .task_operation(id, "business-progress", json!({}))
        .unwrap();
    assert_eq!(rows["assignments"][1]["status"], "pending");
}

#[test]
fn a_saved_audit_transaction_finishes_without_repeating_roles_or_changing_business_head() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let path = run.join("git-audit.json");
    let after: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut before = after.clone();
    before["repositories"]["main"]["records"]
        .as_array_mut()
        .unwrap()
        .pop();
    before["repositories"]["main"]["head"] =
        before["repositories"]["main"]["records"][0]["commit"].clone();
    let reference = after["repositories"]["main"]["reference"].as_str().unwrap();
    let original = fs::read(run.join("workflow.json")).unwrap();
    let head = git(&project, &["rev-parse", "HEAD"]);
    // Durable intent exists but the process stopped before compare-and-set of the audit ref.
    git(
        &project,
        &[
            "update-ref",
            reference,
            before["repositories"]["main"]["head"].as_str().unwrap(),
            after["repositories"]["main"]["head"].as_str().unwrap(),
        ],
    );
    fs::write(&path, before.to_string()).unwrap();
    fs::write(
        run.join("git-audit-transaction.json"),
        json!({"before":before,"after":after,"repository":"main"}).to_string(),
    )
    .unwrap();
    let preview = session
        .task_operation(id, "audit-history", json!({"operation":"migrate"}))
        .unwrap();
    let error = session
        .task_operation(
            id,
            "audit-history",
            json!({"operation":"migrate","apply":true,"revision":preview["revision"]}),
        )
        .unwrap_err();
    assert!(error.contains("重新预览"));
    assert!(!run.join("git-audit-transaction.json").exists());
    let restored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(restored, after);
    assert_eq!(
        git(&project, &["rev-parse", reference]),
        after["repositories"]["main"]["head"].as_str().unwrap()
    );
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), original);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
}

#[test]
fn automatic_turn_retention_preserves_delivery_evidence_and_resume_state() {
    let (root, project, mut input) = setup();
    input["retention"] = json!({"keep_turns":1,"auto_prune":true,"min_age_days":0});
    let directory = root.0.join("console");
    let session = Session::open(&directory, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let run = directory.join("native-runs").join(id);
    let workflow = agent_workflow::read(&run).unwrap();
    assert_eq!(workflow.calls, 6);
    let old = run.join("turns/000001/stdout.log");
    assert!(!old.exists(), "unreferenced old role log must be pruned");
    assert!(
        !run.join("turns/000001/filesystem.json").exists(),
        "old unreferenced filesystem receipts use the same retention policy"
    );
    assert!(
        run.join("turns/000003/filesystem.json").is_file(),
        "accepted Worker filesystem evidence must remain"
    );
    assert!(run.join("workflow.json").is_file());
    for delivery in &workflow.deliveries {
        for reference in delivery["evidence"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if Path::new(reference).is_absolute() {
                assert!(
                    Path::new(reference).exists(),
                    "delivery evidence must remain: {reference}"
                );
            }
        }
    }
    drop(session);
    let reopened = Session::open(&directory, &[], vec![]).unwrap();
    assert_eq!(
        reopened.tasks()[0].status,
        auto_monitor_core::RunStatus::Succeeded
    );
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 6);
}

#[test]
fn mcp_roles_complete_planning_implementation_review_and_git_delivery() {
    let (fixture, project, mut input) = setup();
    let role_child = fixture.0.join("mcp-role-child");
    fs::copy(std::env::current_exe().unwrap(), &role_child).unwrap();
    let program = fixture.0.join("mcp-model");
    let output = Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()))
        .args([
            "--edition=2021",
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/mcp_server.rs"),
            "-o",
        ])
        .arg(&program)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let config = session
        .service_operation("mcp-settings", json!({}))
        .unwrap();
    session.service_operation("mcp-save",json!({"id":"models","revision":config["new_revision"],"profile":{
        "transport":"stdio","program":program,"args":["role"],"cwd":project.canonicalize().unwrap(),
        "environment":{"MCP_ROLE_TEST":role_child},"timeout_seconds":30
    }})).unwrap();
    for role in ["worker", "reviewer", "referee"] {
        input["agent"][role] = json!({"provider":"mcp","model":"controlled-model","mcp":{"server":"models","tool":"model","arguments":{"prompt":"{prompt}","context":"{context}","read_only":"{read_only}"}}});
    }
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    for entry in fs::read_dir(data.join("native-runs").join(id).join("turns")).unwrap() {
        let entry = entry.unwrap();
        if let Ok(text) = fs::read_to_string(entry.path().join("stderr.log")) {
            eprintln!("{}: {}", entry.path().display(), text);
        }
    }
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    assert!(state.calls >= 6);
    assert!(state.deliveries.iter().any(|v| v["kind"] == "accepted"));
    assert_eq!(git(&project, &["show", "HEAD:app.txt"]), "delivered");
    let task = session.create_task(serde_json::from_value(json!({"name":"MCP 对话验证","agent":serde_json::to_value(&state).unwrap()["config"]})).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.control_task(id, "stop").unwrap();
    let run = data.join("native-runs").join(id);
    let mut raw = serde_json::to_value(agent_workflow::read(&run).unwrap()).unwrap();
    raw["last_error"] = json!("MCP diagnosis environment wait");
    fs::write(run.join("workflow.json"), serde_json::to_vec(&raw).unwrap()).unwrap();
    let revision = session.task_operation(id, "task-chat", json!({})).unwrap()["revision"].clone();
    session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"mcp-advice","text":"检查环境"})).unwrap();
    for _ in 0..400 {
        let chat = session.task_operation(id, "task-chat", json!({})).unwrap();
        if chat["busy"] == false {
            assert_eq!(chat["messages"][0]["status"], "ready", "{chat}");
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(session.task_operation(id, "task-chat", json!({})).unwrap()["messages"][0]["status"], "ready");
    let config = session.service_operation("mcp-settings", json!({})).unwrap();
    let trace = run.join("monitor-diagnoses").join(revision.as_str().unwrap())
        .join("chat/mcp-error/attempt-2/turns/000001/mcp-chat-trace.json");
    session.service_operation("mcp-save",json!({"id":"models","revision":config["servers"][0]["revision"],"profile":{
        "transport":"stdio","program":program,"args":["tool-error"],"cwd":project.canonicalize().unwrap(),
        "environment":{"MCP_TRACE":trace},"timeout_seconds":30
    }})).unwrap();
    session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"mcp-error","text":"检查失败"})).unwrap();
    for _ in 0..400 {
        if session.task_operation(id, "task-chat", json!({})).unwrap()["busy"] == false { break; }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let chat = session.task_operation(id, "task-chat", json!({})).unwrap();
    assert_eq!(chat["messages"][1]["status"], "failed", "{chat}");
    let trace: Value = serde_json::from_slice(&fs::read(trace).unwrap()).unwrap();
    let context = &trace["params"]["arguments"]["context"];
    assert!(context["evidence_index"]["file"].is_string());
    assert!(context.get("receipts").is_none());
    assert!(trace["params"]["arguments"]["prompt"].as_str().unwrap().chars().count() < 64000);
}

#[test]
fn protected_files_remain_read_only_during_real_worker_delivery() {
    let (fixture, project, mut input) = setup();
    fs::create_dir_all(project.join(".github/workflows")).unwrap();
    fs::write(project.join(".github/workflows/ci.yml"), "original CI\n").unwrap();
    git(&project, &["add", ".github"]);
    git(&project, &["commit", "-m", "准备受保护的 CI 配置测试数据"]);
    input["agent"]["requirement"] = json!("protected-files: 实现 app.txt，禁止修改 README.md");
    input["agent"]["protected_paths"] = json!(["./README.md", "not-created.txt"]);
    let data = fixture.0.join("protected-data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(
        fs::read_to_string(project.join("README.md")).unwrap(),
        "original\n"
    );
    assert_eq!(git(&project, &["show", "HEAD:app.txt"]), "delivered");
    assert!(!project.join("not-created.txt").exists());
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    assert_eq!(state.calls, 6);
    assert!(state
        .deliveries
        .iter()
        .any(|value| value["kind"] == "accepted"));
}

#[test]
fn unicode_and_quoted_filenames_complete_authorized_delivery() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("unicode-files: 交付中文、空格和引号文件名");
    let data = fixture.0.join("unicode-data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    for turn in fs::read_dir(data.join("native-runs").join(id).join("turns")).unwrap() {
        let path = turn.unwrap().path().join("stderr.log");
        if let Ok(text) = fs::read_to_string(&path) {
            eprintln!("{}: {text}", path.display());
        }
    }
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    for name in ["交付 结果.txt", "quote\"name.txt", " 前导空格.txt"] {
        assert_eq!(fs::read_to_string(project.join(name)).unwrap(), "delivered");
        assert_eq!(
            git(&project, &["show", &format!("HEAD:{name}")]),
            "delivered"
        );
    }
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    assert_eq!(state.calls, 6);
}

#[test]
fn unicode_filenames_outside_dispatch_are_rejected_before_publication() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] = json!("unicode-files-outside-scope: 只授权 app.txt");
    let head = git(&project, &["rev-parse", "HEAD"]);
    let data = fixture.0.join("unicode-rejected-data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Failed");
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
    assert!(!project.join("交付 结果.txt").exists());
    assert!(!project.join("app.txt").exists());
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    assert_eq!(state.calls, 3);
    assert!(state.workspace.join("交付 结果.txt").exists());
    assert!(!state.deliveries.iter().any(|row| row["kind"] == "accepted"));
}

#[test]
fn readonly_report_is_rejected_if_an_external_executor_changes_the_candidate() {
    let (fixture, project, mut input) = setup();
    input["agent"].as_object_mut().unwrap().remove("referee");
    let data = fixture.0.join("readonly-candidate-data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let run = data.join("native-runs").join(task["id"].as_str().unwrap());
    let head = git(&project, &["rev-parse", "HEAD"]);
    let mut output = String::new();
    let mut injected = false;
    let outcome = agent_workflow::run(
        &run,
        &std::sync::atomic::AtomicU8::new(0),
        |stream, bytes| {
            if stream == "stdout" {
                output.push_str(&String::from_utf8_lossy(bytes));
                if !injected && output.contains("native-role-report-ready:review:BUILD") {
                    // The parent represents an executor outside the child's OS boundary.
                    fs::write(
                        run.join("checkout/external-new-file.txt"),
                        "external change",
                    )
                    .unwrap();
                    injected = true;
                }
            }
        },
    )
    .unwrap();
    assert!(injected);
    assert!(matches!(
        outcome,
        agent_workflow::WorkflowOutcome::Waiting(_)
    ));
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 4);
    assert!(
        state.last_error.contains("只读角色修改了候选文件"),
        "{}",
        state.last_error
    );
    assert!(!state.deliveries.iter().any(|row| row["kind"] == "accepted"));
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        fs::read_to_string(run.join("checkout/external-new-file.txt")).unwrap(),
        "external change"
    );
    let execution: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000004/execution.json")).unwrap())
            .unwrap();
    assert_eq!(execution["filesystem"]["candidate_unchanged"], false);
}

#[test]
fn http_reviewer_stop_cancels_remote_request_and_resume_keeps_worker_candidate_and_budget() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{
            atomic::{AtomicBool, AtomicU8},
            Arc, Mutex,
        },
    };
    let (fixture, project, mut input) = setup();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
    let control = Arc::new(AtomicU8::new(0));
    let finished = Arc::new(AtomicBool::new(false));
    let trace = Arc::new(Mutex::new(Vec::new()));
    let (peer_control, peer_finished, peer_trace) =
        (control.clone(), finished.clone(), trace.clone());
    let peer = std::thread::spawn(move || {
        let mut paused_once = false;
        let mut held = Vec::new();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !peer_finished.load(Ordering::SeqCst) && std::time::Instant::now() < until {
            let (mut stream, _) = match listener.accept() {
                Ok(value) => value,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                }
                Err(error) => panic!("{error}"),
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                headers.push(byte[0]);
            }
            let headers = String::from_utf8(headers).unwrap();
            let length: usize = headers
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse().ok())
                })
                .unwrap_or(0);
            let mut bytes = vec![0; length];
            stream.read_exact(&mut bytes).unwrap();
            let message: Value = if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap()
            };
            let method = if headers.starts_with("DELETE ") {
                "DELETE"
            } else {
                message["method"].as_str().unwrap()
            };
            peer_trace
                .lock()
                .unwrap()
                .push(json!({"method":method,"message":message}));
            if [
                "notifications/initialized",
                "notifications/cancelled",
                "DELETE",
            ]
            .contains(&method)
            {
                stream
                    .write_all(
                        b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                continue;
            }
            let result = match method {
                "initialize" => json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}}}),
                "tools/list" => {
                    json!({"tools":[{"name":"review","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}]})
                }
                "tools/call" => {
                    let context = &message["params"]["arguments"]["context"];
                    let mut report = context["report_template"].clone();
                    match context["stage"].as_str().unwrap() {
                        "plan" => {
                            report["plan"] =
                                json!([contract("BUILD", false), contract("VERIFY", true)])
                        }
                        "coverage" => report["action"] = json!("accept"),
                        "review" => {
                            let workspace = Path::new(context["workspace"].as_str().unwrap());
                            assert_eq!(
                                fs::read_to_string(workspace.join("app.txt")).unwrap(),
                                "delivered"
                            );
                            if !paused_once {
                                paused_once = true;
                                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 999999\r\nConnection: close\r\n\r\n").unwrap();
                                held.push(stream);
                                peer_control.store(2, Ordering::SeqCst);
                                continue;
                            }
                            report["evidence"] = context["receipts"]
                                [context["task"]["id"].as_str().unwrap()]["evidence"]
                                .clone();
                        }
                        other => panic!("unexpected stage {other}"),
                    }
                    json!({"structuredContent":report,"content":[]})
                }
                other => panic!("unexpected method {other}"),
            };
            let body = json!({"jsonrpc":"2.0","id":message["id"],"result":result}).to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMCP-Session-Id: review-session\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let data = fixture.0.join("http-pause-data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let settings = session
        .service_operation("mcp-settings", json!({}))
        .unwrap();
    session.service_operation("mcp-save",json!({"id":"http-review","revision":settings["new_revision"],"profile":{"transport":"http","endpoint":endpoint}})).unwrap();
    input["agent"]["reviewer"] = json!({"provider":"mcp","mcp":{"server":"http-review","tool":"review","arguments":{"context":"{context}"}}});
    input["agent"].as_object_mut().unwrap().remove("referee");
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let run = data.join("native-runs").join(task["id"].as_str().unwrap());
    let stopped = agent_workflow::run(&run, &control, |_, _| {}).unwrap();
    assert!(matches!(stopped, agent_workflow::WorkflowOutcome::Stopped));
    let before = agent_workflow::read(&run).unwrap();
    assert_eq!(before.calls, 4);
    let worker_report = fs::read(run.join("turns/000003/report.json")).unwrap();
    let execution: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000004/execution.json")).unwrap())
            .unwrap();
    assert_eq!(
        execution["mcp"]["cleanup"]["cancel"]["result"]["accepted"],
        true
    );
    assert_eq!(
        execution["mcp"]["cleanup"]["session_delete"]["result"]["accepted"],
        true
    );
    assert_eq!(execution["mcp"]["cleanup"]["remote_stop_confirmed"], false);
    assert_eq!(execution["filesystem"]["candidate_unchanged"], true);
    control.store(0, Ordering::SeqCst);
    let resumed = agent_workflow::run(&run, &control, |_, _| {}).unwrap();
    finished.store(true, Ordering::SeqCst);
    peer.join().unwrap();
    assert!(matches!(resumed, agent_workflow::WorkflowOutcome::Complete));
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, 7);
    assert!(after.elapsed_seconds >= before.elapsed_seconds);
    assert_eq!(
        fs::read(run.join("turns/000003/report.json")).unwrap(),
        worker_report
    );
    assert_eq!(git(&project, &["show", "HEAD:app.txt"]), "delivered");
    let trace = trace.lock().unwrap();
    assert_eq!(
        trace
            .iter()
            .filter(|row| row["method"] == "notifications/cancelled")
            .count(),
        1
    );
    assert_eq!(
        trace
            .iter()
            .filter(|row| row["method"] == "tools/call"
                && row["message"]["params"]["arguments"]["context"]["stage"] == "plan")
            .count(),
        1
    );
}

fn independently_verified_evolution(input: &mut Value, root: &Path, mode: &str) {
    input["verification"] = json!({"checks":[{"id":"full-regression","program":std::env::current_exe().unwrap(),
        "args":["--ignored","--exact","evolution_check_child","--nocapture","--quiet","--",root,mode],"timeout_seconds":10}]});
}

#[test]
#[ignore = "native independent verification subprocess"]
fn evolution_check_child() {
    let args: Vec<_> = std::env::args().collect();
    let root = Path::new(&args[args.len() - 2]);
    let mode = args.last().unwrap().as_str();
    let workspace = std::env::current_dir().unwrap();
    assert!(
        !workspace.join("implementation-only.secret").exists(),
        "independent checks must not borrow ignored implementation files"
    );
    let cargo = PathBuf::from(std::env::var_os("CARGO_TARGET_DIR").unwrap());
    assert!(!cargo.starts_with(&workspace));
    let candidate = workspace.join("app.txt").is_file();
    if candidate {
        assert!(cargo.join("reusable-dependency").is_file());
    }
    fs::write(cargo.join("reusable-dependency"), "compiled dependency").unwrap();
    use std::io::Write;
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("independent-checks.jsonl"))
        .unwrap();
    writeln!(
        log,
        "{}",
        json!({"candidate":candidate,"cwd":workspace,"head":git(&workspace,&["rev-parse","HEAD"])})
    )
    .unwrap();
    if mode == "baseline-fail"
        || (candidate && mode == "candidate-gate" && !root.join("environment-ready").exists())
    {
        panic!("independent regression failed");
    }
    if mode == "storage" {
        fs::write(cargo.join("large-dependency"), vec![0u8; 2 * 1024 * 1024]).unwrap();
    }
    if candidate && mode == "mutate" {
        fs::write("README.md", "changed during check").unwrap();
    }
    if candidate && mode == "source-changed" && !root.join("environment-ready").exists() {
        fs::write(
            root.join("project/README.md"),
            "user edit during independent regression",
        )
        .unwrap();
        fs::write(root.join("environment-ready"), "ready").unwrap();
    }
    if candidate && mode == "pause" && !root.join("environment-ready").exists() {
        Session::request_control(&root.join("data"), "task-1", "pause").unwrap();
        fs::write(root.join("environment-ready"), "ready").unwrap();
    }
}

#[test]
fn evolution_plan_is_read_only_and_validates_the_explicit_gate() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "pass");
    let data = fixture.0.join("data");
    let before = git(&project, &["worktree", "list", "--porcelain"]);
    let result = auto_monitor_core::native_evolution::plan(&data, input.clone(), 2).unwrap();
    assert_eq!(result["status"], "planned");
    assert_eq!(result["action"], "start");
    assert_eq!(result["independent_verification"], true);
    assert!(!data.exists());
    assert_eq!(git(&project, &["worktree", "list", "--porcelain"]), before);
    assert!(git(&project, &["status", "--porcelain"]).is_empty());
    input["verification"]["checks"] = json!([]);
    assert!(auto_monitor_core::native_evolution::plan(&data, input, 2).is_err());
    assert!(!data.exists());
}

#[test]
fn evolution_baseline_failure_starts_no_models_and_keeps_the_source() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "baseline-fail");
    let before = git(&project, &["rev-parse", "HEAD"]);
    let result =
        auto_monitor_core::native_evolution::run(&fixture.0.join("data"), input, 1).unwrap();
    assert_eq!(result["status"], "waiting");
    assert_eq!(result["calls"], 0);
    assert_eq!(result["current"]["baseline"]["passed"], false);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    assert!(!git(&project, &["worktree", "list", "--porcelain"]).contains("auto-monitor-shared"));
}

#[test]
fn evolution_candidate_gate_retries_only_verification_and_merges_once() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "candidate-gate");
    let data = fixture.0.join("data");
    let before = git(&project, &["rev-parse", "HEAD"]);
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 6);
    assert_eq!(paused["current"]["baseline"]["passed"], true);
    assert_eq!(paused["current"]["candidate"]["passed"], false);
    let failed_log = PathBuf::from(
        paused["current"]["candidate"]["results"][0]["stderr"]
            .as_str()
            .unwrap(),
    );
    let failed_bytes = fs::read(&failed_log).unwrap();
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    let task = agent_workflow::read(&data.join("native-runs/task-1")).unwrap();
    fs::write(
        task.workspace.join("implementation-only.secret"),
        "must not be copied",
    )
    .unwrap();
    // Ignored or undeclared implementation state must not affect the clean verification clone.
    let mut exclude = fs::OpenOptions::new()
        .append(true)
        .open(project.join(".git/info/exclude"))
        .unwrap();
    use std::io::Write;
    writeln!(exclude, "implementation-only.secret").unwrap();
    fs::write(fixture.0.join("environment-ready"), "ready").unwrap();
    let completed = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 6);
    assert_eq!(
        fs::read(&failed_log).unwrap(),
        failed_bytes,
        "retry must retain the original failure log"
    );
    assert_ne!(
        completed["history"][0]["verification"]["candidate"]["results"][0]["stderr"]
            .as_str()
            .unwrap(),
        failed_log.to_str().unwrap()
    );
    let failed_receipt: Value = serde_json::from_slice(
        &fs::read(failed_log.parent().unwrap().join("receipt.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(failed_receipt["passed"], false);
    assert_eq!(
        completed["history"][0]["verification"]["promotion"]["status"],
        "merged"
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    let head = git(&project, &["rev-parse", "HEAD"]);
    let reopened = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(reopened["calls"], 6);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
    let rows = fs::read_to_string(fixture.0.join("independent-checks.jsonl")).unwrap();
    assert_eq!(
        rows.lines().count(),
        3,
        "baseline reused, only failed candidate rerun"
    );
    assert!(!git(&project, &["worktree", "list", "--porcelain"]).contains("auto-monitor-shared"));
}

#[test]
fn evolution_does_not_promote_a_check_that_mutates_tracked_source() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "mutate");
    let before = git(&project, &["rev-parse", "HEAD"]);
    let paused =
        auto_monitor_core::native_evolution::run(&fixture.0.join("data"), input, 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["current"]["candidate"]["results"][0]["exit_code"], 0);
    assert_eq!(
        paused["current"]["candidate"]["results"][0]["source_intact"],
        false
    );
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
}

#[test]
fn evolution_preserves_concurrent_user_edits_and_reuses_valid_receipts() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "source-changed");
    let data = fixture.0.join("data");
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 6);
    assert_eq!(
        fs::read_to_string(project.join("README.md")).unwrap(),
        "user edit during independent regression"
    );
    fs::write(project.join("README.md"), "original\n").unwrap();
    let completed = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 6);
    assert_eq!(
        fs::read_to_string(fixture.0.join("independent-checks.jsonl"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

#[test]
fn evolution_pause_before_promotion_resumes_the_same_candidate() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "pause");
    let data = fixture.0.join("data");
    let before = git(&project, &["rev-parse", "HEAD"]);
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    let policy = project.join(".auto-monitor-pipeline.json");
    fs::write(&policy, r#"{"version":1,"required_checks":["tests"]}"#).unwrap();
    let changed_policy = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(changed_policy["status"], "waiting");
    assert!(changed_policy["reason"].as_str().unwrap().contains("策略已新增、移除或变更"));
    assert_eq!(changed_policy["calls"], paused["calls"]);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    fs::remove_file(policy).unwrap();
    let completed = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 6);
}

#[test]
fn evolution_rechecks_corrupt_receipts_after_a_merge_checkpoint_interruption() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "source-changed");
    let data = fixture.0.join("data");
    let mut paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    fs::write(project.join("README.md"), "original\n").unwrap();
    let workflow = agent_workflow::read(&data.join("native-runs/task-1")).unwrap();
    let candidate = workflow
        .deliveries
        .iter()
        .rev()
        .find(|row| row["kind"] == "accepted")
        .unwrap()["commit"]
        .as_str()
        .unwrap();
    let log = paused["current"]["candidate"]["results"][0]["stdout"]
        .as_str()
        .unwrap();
    fs::write(log, "corrupted receipt").unwrap();
    paused["current"]["promotion"] =
        json!({"base":paused["current"]["source_head"],"candidate":candidate,"status":"prepared"});
    let journal = data
        .join("native-evolutions")
        .join(format!("{}.json", paused["fingerprint"].as_str().unwrap()));
    fs::write(&journal, serde_json::to_vec_pretty(&paused).unwrap()).unwrap();
    git(&project, &["merge", "--ff-only", candidate]);
    let head = git(&project, &["rev-parse", "HEAD"]);
    let completed = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 6);
    assert_eq!(
        git(&project, &["rev-parse", "HEAD"]),
        head,
        "already completed merge must not create another commit"
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("independent-checks.jsonl"))
            .unwrap()
            .lines()
            .count(),
        3,
        "valid baseline reused; corrupt candidate log must trigger a real check"
    );
}

#[test]
fn evolution_verification_obeys_storage_budget_before_any_model_call() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "storage");
    input["agent"]["max_storage_mb"] = json!(1);
    let before = git(&project, &["rev-parse", "HEAD"]);
    let data = fixture.0.join("data");
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 0);
    assert!(paused["reason"].as_str().unwrap().contains("1 MB"));
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    input["agent"]["max_storage_mb"] = json!(4);
    let completed = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 6);
}

#[test]
fn evolution_deferred_merge_preserves_the_original_publication_evidence_gate() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "pass");
    input["agent"]["requirement"] = json!("publication-proof-once：独立回归不能替代派单原始证据");
    input["agent"]["max_agent_calls"] = json!(4);
    let data = fixture.0.join("data");
    let before = git(&project, &["rev-parse", "HEAD"]);
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 4);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    let workflow = agent_workflow::read(&data.join("native-runs/task-1")).unwrap();
    assert!(workflow.config.auto_merge);
    assert!(workflow
        .deliveries
        .iter()
        .all(|row| row["kind"] != "accepted"));
    let checkpoint = open_run(&workflow.checkpoint_directory, &workflow.binding).unwrap();
    assert_eq!(
        checkpoint.receipts["/publication/check-gate"]["artifacts_intact"],
        false
    );
    input["agent"]["max_agent_calls"] = json!(30);
    let completed = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    let workflow = agent_workflow::read(&data.join("native-runs/task-1")).unwrap();
    assert!(workflow
        .deliveries
        .iter()
        .filter(|row| row["kind"] == "accepted")
        .all(|row| row["available"] == true && row["merged"] == true));
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn evolution_keeps_the_selected_fault_across_budget_resume_and_moves_to_new_evidence() {
    let (fixture, project, mut input) = setup();
    input["agent"]["requirement"] =
        json!("fault-led-evolution：优先核验已保存的恢复缺陷，仍须交付 app.txt");
    let history = fixture.0.join("history");
    let old = history.join("old-task");
    fs::create_dir_all(&old).unwrap();
    let fault = json!({"status":"failed","summary":"TypeError: checkpoint password=original-private-value"});
    fs::write(old.join("state.json"), fault.to_string()).unwrap();
    let before = fs::read(old.join("state.json")).unwrap();
    input["evidence_roots"] = json!([history]);
    input["agent"]["max_agent_calls"] = json!(3);
    let data = fixture.0.join("data");
    let plan = auto_monitor_core::native_evolution::plan(&data, input.clone(), 3).unwrap();
    assert_eq!(plan["selection"]["issue"]["kind"], "TypeError:");
    assert!(!data.exists());
    assert!(!plan.to_string().contains("original-private-value"));
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 3).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 3);
    let selected = paused["current"]["selection"].clone();
    let new = history.join("new-task");
    fs::create_dir(&new).unwrap();
    fs::write(
        new.join("guardian.json"),
        json!({"status":"restart_limit","child_pid":null,"restarts":4}).to_string(),
    )
    .unwrap();
    assert_eq!(
        auto_monitor_core::native_evolution::plan(&data, input.clone(), 3).unwrap()["selection"],
        selected,
        "new incidents must not replace the saved assignment during resume"
    );
    input["agent"]["max_agent_calls"] = json!(30);
    let completed = auto_monitor_core::native_evolution::run(&data, input.clone(), 3).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 18);
    assert_eq!(completed["history"][0]["selection"], selected);
    assert_eq!(
        completed["history"][1]["selection"]["issue"]["kind"],
        "Guardian restart limit"
    );
    assert_eq!(
        completed["history"][2]["selection"]["issue"]["kind"],
        "proactive_review"
    );
    assert_eq!(fs::read(old.join("state.json")).unwrap(), before);
    let original = git(&project, &["rev-parse", "HEAD"]);
    assert_eq!(
        auto_monitor_core::native_evolution::run(&data, input, 3).unwrap()["calls"],
        18
    );
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), original);
}

fn multi_verified_evolution(mode: &str) -> (Fixture, PathBuf, PathBuf, Value) {
    let (fixture, project, mut input) = setup();
    let api = fixture.0.join("api");
    fs::create_dir(&api).unwrap();
    git(&api, &["init", "-b", "master"]);
    git(&api, &["config", "user.name", "多仓库演进"]);
    git(&api, &["config", "user.email", "test@localhost"]);
    fs::write(api.join("README.md"), "original\n").unwrap();
    git(&api, &["add", "."]);
    git(&api, &["commit", "-m", "准备接口原分支"]);
    input["agent"]["repositories"] = json!({"api":api});
    input["agent"]["requirement"] =
        json!("multi-repository：交付接口和客户端，独立验证全部仓库后合回原分支");
    input["verification"] = json!({"checks":(["main","api"].map(|repository|json!({"id":format!("{repository}-full"),"repository":repository,
        "program":std::env::current_exe().unwrap(),"args":["--ignored","--exact","multi_evolution_check_child","--nocapture","--quiet","--",fixture.0,mode],"timeout_seconds":10})))});
    (fixture, project, api, input)
}

#[test]
#[ignore = "independent multi-repository check subprocess"]
fn multi_evolution_check_child() {
    let args: Vec<_> = std::env::args().collect();
    let root = Path::new(&args[args.len() - 2]);
    let mode = args.last().unwrap();
    let paths: BTreeMap<String, PathBuf> =
        serde_json::from_str(&std::env::var("AUTO_MONITOR_REPOSITORIES").unwrap()).unwrap();
    let repository = std::env::var("AUTO_MONITOR_REPOSITORY").unwrap();
    assert_eq!(paths.len(), 2);
    assert_eq!(
        std::env::current_dir().unwrap().canonicalize().unwrap(),
        paths[&repository].canonicalize().unwrap()
    );
    assert_ne!(paths["main"], root.join("project"));
    assert_ne!(paths["api"], root.join("api"));
    let cache = PathBuf::from(std::env::var_os("CARGO_TARGET_DIR").unwrap());
    let candidate = paths["api"].join("app.txt").exists();
    if mode == "time-budget" && repository == "main" && !candidate {
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    if candidate {
        assert_eq!(
            fs::read_to_string(paths["api"].join("app.txt")).unwrap(),
            "delivered"
        );
        assert_eq!(
            fs::read_to_string(paths["main"].join("client.txt")).unwrap(),
            "uses delivered API"
        );
        assert!(cache.join("dependency").exists());
    }
    fs::write(cache.join("dependency"), "reusable").unwrap();
    use std::io::Write;
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("multi-checks.jsonl"))
        .unwrap();
    writeln!(
        log,
        "{}",
        json!({"repository":repository,"candidate":candidate,"paths":paths,"cache":cache})
    )
    .unwrap();
    if candidate && repository == "api" && mode == "fail-api" && !root.join("ready").exists() {
        panic!("API independent regression failed");
    }
    if candidate && repository == "main" && mode == "mutate-peer" {
        fs::write(paths["api"].join("README.md"), "not allowed").unwrap();
    }
    if candidate && repository == "api" && mode == "user-edit" && !root.join("ready").exists() {
        fs::write(root.join("project/README.md"), "user changes").unwrap();
        fs::write(root.join("ready"), "ready").unwrap();
    }
    if candidate && repository == "api" && mode == "partial" && !root.join("ready").exists() {
        fs::write(
            root.join("project/.git/index.lock"),
            "simulated interrupted index operation",
        )
        .unwrap();
        fs::write(root.join("ready"), "ready").unwrap();
    }
}

#[test]
fn evolution_all_repositories_pass_before_any_source_is_merged() {
    let (fixture, project, api, input) = multi_verified_evolution("fail-api");
    let data = fixture.0.join("data");
    let main_before = git(&project, &["rev-parse", "HEAD"]);
    let api_before = git(&api, &["rev-parse", "HEAD"]);
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 8);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), main_before);
    assert_eq!(git(&api, &["rev-parse", "HEAD"]), api_before);
    assert_eq!(
        paused["current"]["candidate"]["source_heads"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        paused["current"]["candidate"]["results"][1]["repository"],
        "api"
    );
    assert_eq!(
        paused["current"]["candidate"]["results"][1]["passed"],
        false
    );
    fs::write(fixture.0.join("ready"), "ready").unwrap();
    let completed = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 8);
    for (name, root) in [("main", &project), ("api", &api)] {
        assert_eq!(
            completed["history"][0]["verification"]["promotion"]["repositories"][name]["status"],
            "merged"
        );
        assert!(!git(root, &["worktree", "list", "--porcelain"]).contains("auto-monitor-shared"));
        assert_eq!(
            fs::read_to_string(root.join("app.txt")).unwrap(),
            "delivered"
        );
    }
    assert_eq!(
        completed["history"][0]["verification"]["cleanup"]["removed"],
        true
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("multi-checks.jsonl"))
            .unwrap()
            .lines()
            .count(),
        6
    );
    assert_eq!(
        auto_monitor_core::native_evolution::run(&data, input, 1).unwrap()["calls"],
        8
    );
}

#[test]
fn evolution_rejects_an_integration_check_that_modifies_another_repository() {
    let (fixture, project, api, input) = multi_verified_evolution("mutate-peer");
    let before = [
        git(&project, &["rev-parse", "HEAD"]),
        git(&api, &["rev-parse", "HEAD"]),
    ];
    let result =
        auto_monitor_core::native_evolution::run(&fixture.0.join("data"), input, 1).unwrap();
    assert_eq!(result["status"], "waiting");
    assert_eq!(result["current"]["candidate"]["results"][0]["exit_code"], 0);
    assert_eq!(
        result["current"]["candidate"]["results"][0]["source_intact"],
        false
    );
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before[0]);
    assert_eq!(git(&api, &["rev-parse", "HEAD"]), before[1]);
}

#[test]
fn evolution_resumes_a_partial_multi_repository_promotion_without_repeating_models_or_merges() {
    let (fixture, project, api, input) = multi_verified_evolution("partial");
    let data = fixture.0.join("data");
    let main_before = git(&project, &["rev-parse", "HEAD"]);
    let api_before = git(&api, &["rev-parse", "HEAD"]);
    let mut paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 8);
    assert_eq!(
        paused["current"]["promotion"]["repositories"]["api"]["status"],
        "merged"
    );
    assert_eq!(
        paused["current"]["promotion"]["repositories"]["main"]["status"],
        "prepared"
    );
    let api_head = git(&api, &["rev-parse", "HEAD"]);
    assert_ne!(api_head, api_before);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), main_before);
    fs::remove_file(project.join(".git/index.lock")).unwrap();
    // A crash can occur after Git's merge but before its result reaches the journal.
    paused["current"]["promotion"]["repositories"]["api"]["status"] = json!("prepared");
    let journal = data
        .join("native-evolutions")
        .join(format!("{}.json", paused["fingerprint"].as_str().unwrap()));
    let mut corrupt = paused.clone();
    corrupt["current"]["promotion"]["repositories"] = json!([]);
    fs::write(&journal, serde_json::to_vec(&corrupt).unwrap()).unwrap();
    assert!(
        auto_monitor_core::native_evolution::run(&data, input.clone(), 1)
            .unwrap_err()
            .contains("检查点格式无效")
    );
    assert_eq!(git(&api, &["rev-parse", "HEAD"]), api_head);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), main_before);
    fs::write(journal, serde_json::to_vec(&paused).unwrap()).unwrap();
    let completed = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 8);
    assert_eq!(git(&api, &["rev-parse", "HEAD"]), api_head);
    assert_eq!(
        fs::read_to_string(fixture.0.join("multi-checks.jsonl"))
            .unwrap()
            .lines()
            .count(),
        4,
        "valid version-set receipts must be reused"
    );
    assert_eq!(
        completed["history"][0]["verification"]["cleanup"]["removed"],
        true
    );
}

#[test]
fn evolution_checks_all_source_workspaces_before_promoting_any_repository() {
    let (fixture, project, api, input) = multi_verified_evolution("user-edit");
    let data = fixture.0.join("data");
    let api_before = git(&api, &["rev-parse", "HEAD"]);
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(git(&api, &["rev-parse", "HEAD"]), api_before);
    assert_eq!(
        fs::read_to_string(project.join("README.md")).unwrap(),
        "user changes"
    );
    fs::write(project.join("README.md"), "original\n").unwrap();
    let completed = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 8);
    assert_eq!(
        fs::read_to_string(fixture.0.join("multi-checks.jsonl"))
            .unwrap()
            .lines()
            .count(),
        4
    );
}

#[test]
fn evolution_requires_an_explicit_check_for_every_registered_repository() {
    let (fixture, project, _api, mut input) = multi_verified_evolution("pass");
    let data = fixture.0.join("data");
    input["verification"]["checks"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(
        auto_monitor_core::native_evolution::plan(&data, input.clone(), 1)
            .unwrap_err()
            .contains("每个登记仓库")
    );
    assert!(!data.exists());
    assert_eq!(
        git(&project, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        1
    );
    input["verification"]["checks"][0]["repository"] = json!("unknown");
    assert!(auto_monitor_core::native_evolution::plan(&data, input, 1)
        .unwrap_err()
        .contains("未登记仓库"));
}

#[test]
fn evolution_verifies_peer_changes_when_the_main_repository_commit_does_not_change() {
    let (fixture, project, api, input) = multi_verified_evolution("pass");
    fs::write(project.join("app.txt"), "delivered").unwrap();
    fs::write(project.join("client.txt"), "uses delivered API").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "保留已有客户端交付"]);
    let main_before = git(&project, &["rev-parse", "HEAD"]);
    let api_before = git(&api, &["rev-parse", "HEAD"]);
    let completed =
        auto_monitor_core::native_evolution::run(&fixture.0.join("data"), input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 8);
    assert_eq!(completed["no_change"], false);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), main_before);
    assert_ne!(git(&api, &["rev-parse", "HEAD"]), api_before);
    assert_eq!(
        completed["history"][0]["verification"]["candidate"]["source_heads"]["main"],
        main_before
    );
    assert_ne!(
        completed["history"][0]["verification"]["candidate"]["source_heads"]["api"],
        api_before
    );
}

#[test]
fn evolution_plan_reports_a_dirty_additional_repository_and_starts_no_models() {
    let (fixture, _project, api, input) = multi_verified_evolution("pass");
    fs::write(api.join("README.md"), "uncommitted user changes").unwrap();
    let data = fixture.0.join("data");
    let plan = auto_monitor_core::native_evolution::plan(&data, input.clone(), 1).unwrap();
    assert_eq!(plan["source_clean"], false);
    assert_eq!(plan["source_workspaces"]["api"]["clean"], false);
    assert!(!data.exists());
    assert!(auto_monitor_core::native_evolution::run(&data, input, 1)
        .unwrap_err()
        .contains("仓库 api 的原工作区"));
    assert!(!data.join("native-runs/task-1").exists());
    assert_eq!(
        fs::read_to_string(api.join("README.md")).unwrap(),
        "uncommitted user changes"
    );
}

#[test]
fn evolution_independent_preparation_and_checks_share_the_cumulative_time_budget() {
    let (fixture, _project, _api, mut input) = multi_verified_evolution("time-budget");
    input["agent"]["max_runtime_seconds"] = json!(1);
    let data = fixture.0.join("data");
    let paused = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(paused["status"], "waiting");
    assert_eq!(paused["calls"], 0);
    assert!(paused["verification_seconds"].as_f64().unwrap() >= 1.0);
    let spent = paused["verification_seconds"].as_f64().unwrap();
    input["agent"]["max_runtime_seconds"] = json!(36000);
    let completed = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["calls"], 8);
    assert!(completed["verification_seconds"].as_f64().unwrap() > spent);
}

#[test]
fn automatic_activation_checks_accepted_native_artifacts_before_merging_source() {
    let (fixture, project, mut input) = setup();
    independently_verified_evolution(&mut input, &fixture.0, "pass");
    input["activation"] = json!({"guardian_dir":fixture.0.join("guardian"),"destination":fixture.0.join("installed"),"artifact":"out/missing-native-artifact","health_address":"127.0.0.1:8080","timeout_seconds":2});
    let before = git(&project, &["rev-parse", "HEAD"]);
    let data = fixture.0.join("data");
    let waiting = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(waiting["status"], "waiting");
    assert_eq!(waiting["calls"], 6);
    assert!(waiting["reason"]
        .as_str()
        .unwrap()
        .contains("合并前未通过启动核验"));
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
    assert!(waiting["current"]["promotion"].is_null());
    assert!(!fixture.0.join("guardian").exists());
    let repeat = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(repeat["calls"], 6);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), before);
}

#[test]
fn activation_wait_after_verified_promotion_preserves_the_merged_candidate_and_budget() {
    let (fixture, project, mut input) = setup();
    fs::write(project.join(".gitignore"), "out/\n").unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "登记原生产物输出目录"]);
    input["agent"]["requirement"] = json!("workspace-artifact：保留已合入源码并等待 Guardian 就绪");
    independently_verified_evolution(&mut input, &fixture.0, "pass");
    let guardian = fixture.0.join("missing-guardian");
    let destination = fixture.0.join("installed");
    input["activation"] = json!({"guardian_dir":guardian,"destination":destination,
        "artifact":"out/native-artifact","health_address":"127.0.0.1:8080","timeout_seconds":1});
    let data = fixture.0.join("data");
    let waiting = auto_monitor_core::native_evolution::run(&data, input.clone(), 1).unwrap();
    assert_eq!(waiting["status"], "waiting", "{waiting}");
    assert!(waiting["reason"].as_str().unwrap().contains("服务激活尚未完成"), "{waiting}");
    assert_eq!(waiting["current"]["promotion"]["status"], "merged");
    assert_eq!(waiting["calls"], 6);
    let merged = git(&project, &["rev-parse", "HEAD"]);
    assert_eq!(waiting["current"]["promotion"]["repositories"]["main"]["candidate"], merged);
    assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
    assert!(!guardian.exists());
    assert!(!destination.exists());
    let repeated = auto_monitor_core::native_evolution::run(&data, input, 1).unwrap();
    assert_eq!(repeated["status"], "waiting");
    assert_eq!(repeated["calls"], 6);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), merged);
}

#[test]
fn planned_restart_retains_the_captured_candidate_and_automatically_resumes_only_active_ai_work() {
    use auto_monitor_core::console_session::ModuleEvent;
    use std::sync::{atomic::AtomicBool, mpsc, Arc};
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let active = session
        .create_task(serde_json::from_value(input.clone()).unwrap())
        .unwrap();
    let id = active["id"].as_str().unwrap().to_owned();
    let mut second = input;
    second["name"] = json!("用户暂停的任务");
    let paused = session
        .create_task(serde_json::from_value(second).unwrap())
        .unwrap();
    let paused_id = paused["id"].as_str().unwrap();
    session.control_task(paused_id, "pause").unwrap();
    let (sender, receiver) = mpsc::channel();
    let once = Arc::new(AtomicBool::new(false));
    let observer = session.clone();
    let worker = session
        .start_task(&id, move |event| {
            if let ModuleEvent::Output { bytes, .. } = event.event {
                if String::from_utf8_lossy(&bytes).contains("native-worker-evidence-saved")
                    && !once.swap(true, Ordering::SeqCst)
                {
                    sender.send(()).unwrap();
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    while !observer.is_shutting_down() {
                        assert!(std::time::Instant::now() < until);
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
            }
        })
        .unwrap();
    receiver
        .recv_timeout(std::time::Duration::from_secs(20))
        .unwrap();
    session.prepare_restart().unwrap();
    worker.join().unwrap();
    let run = data.join("native-runs").join(&id);
    let before = agent_workflow::read(&run).unwrap();
    assert_eq!(before.calls, 3);
    assert!(before.pending.is_some());
    let report = fs::read(run.join("turns/000003/report.json")).unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Interrupted");
    // Repeated exit events must not discard the original handoff.
    session.prepare_restart().unwrap();
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    assert_eq!(reopened.list_tasks()[0]["status"], "Interrupted");
    assert_eq!(reopened.list_tasks()[1]["status"], "Paused");
    assert_eq!(reopened.resume_interrupted(|_| {}).unwrap(), 1);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while reopened.list_tasks()[0]["status"] != "Succeeded" {
        assert!(
            std::time::Instant::now() < until,
            "{:?}",
            reopened.list_tasks()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(after.calls, 6);
    assert!(after.elapsed_seconds >= before.elapsed_seconds);
    assert_eq!(
        fs::read(run.join("turns/000003/report.json")).unwrap(),
        report
    );
    assert_eq!(
        agent_workflow::read(&data.join("native-runs").join(paused_id))
            .unwrap()
            .calls,
        0
    );
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    assert!(!data.join("native-restart.json").exists());
}

#[test]
fn permanent_deletion_removes_task_evidence_branches_and_archives_but_preserves_delivered_source() {
    for archived in [false, true] {
        let (fixture, project, input) = setup();
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let created = session
            .create_task(serde_json::from_value(input.clone()).unwrap())
            .unwrap();
        let id = created["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let run = data.join("native-runs").join(id);
        let state = agent_workflow::read(&run).unwrap();
        let head = git(&project, &["rev-parse", "HEAD"]);
        let branch = state.task_branch;
        fs::create_dir_all(run.join("git-audit-archives")).unwrap();
        fs::write(
            run.join("git-audit-archives/old.zip"),
            "internal evidence backup",
        )
        .unwrap();
        if archived {
            session.task_operation(id, "archive", json!({})).unwrap();
            let preview = session
                .service_operation("delete-preview", json!({"task_id":id}))
                .unwrap();
            assert_eq!(preview["permanent"], true);
            let result = session
                .service_operation(
                    "delete-archive",
                    json!({"task_id":id,"revision":preview["revision"]}),
                )
                .unwrap();
            assert_eq!(result["evidence_retained"], false);
        } else {
            let result = session.task_operation(id, "delete", json!({})).unwrap();
            assert_eq!(result["archived"], false);
        }
        for path in [
            run,
            data.join("native-logs").join(id),
            data.join("native-archive").join(format!("{id}.json")),
            data.join("native-tasks").join(format!("{id}.json")),
            data.join("native-control").join(format!("{id}.json")),
            data.join("native-delete"),
        ] {
            assert!(!path.exists(), "{}", path.display());
        }
        assert_eq!(
            git(
                &project,
                &[
                    "for-each-ref",
                    "--format=%(refname)",
                    &format!("refs/heads/{branch}")
                ]
            ),
            ""
        );
        assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
        assert_eq!(
            fs::read_to_string(project.join("app.txt")).unwrap(),
            "delivered"
        );
        assert!(session.list_tasks().is_empty());
        assert_eq!(
            session.service_operation("archives", json!({})).unwrap()["total"],
            0
        );
        assert!(session
            .service_operation("restore-task", json!({"task_id":id}))
            .is_err());
        let next = session
            .create_task(serde_json::from_value(input).unwrap())
            .unwrap();
        assert_eq!(
            next["id"], "task-2",
            "deleted task identity must never be reused"
        );
    }
}
#[test]
fn permanent_deletion_discards_only_its_unmerged_worktree_and_preserves_shared_attachment_inputs() {
    use base64::Engine;
    let (fixture, project, mut input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let upload=auto_monitor_core::attachments::upload(&data,&json!({"name":"requirement.txt","base64":base64::engine::general_purpose::STANDARD.encode(b"shared requirement")})).unwrap();
    input["attachments"] = json!([upload["id"]]);
    let first = session
        .create_task(serde_json::from_value(input.clone()).unwrap())
        .unwrap();
    let second = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = first["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let workflow = agent_workflow::read(&run).unwrap();
    let head = git(&project, &["rev-parse", "HEAD"]);
    fs::write(
        workflow.workspace.join("uncommitted.txt"),
        "discard task work",
    )
    .unwrap();
    session.task_operation(id, "delete", json!({})).unwrap();
    assert!(!workflow.workspace.exists());
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
    let attachment = data
        .join("attachments")
        .join(upload["id"].as_str().unwrap());
    assert!(attachment.is_file());
    session
        .task_operation(second["id"].as_str().unwrap(), "delete", json!({}))
        .unwrap();
    assert!(!attachment.exists());
}

#[test]
fn ordinary_directory_delivers_without_creating_a_git_repository() {
    let (fixture, project, input) = setup();
    fs::remove_dir_all(project.join(".git")).unwrap();
    fs::write(project.join("notes.txt"), "用户已有文件").unwrap();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert!(!project.join(".git").exists());
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    assert_eq!(
        fs::read_to_string(project.join("notes.txt")).unwrap(),
        "用户已有文件"
    );
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    assert_eq!(state.directory_project.as_ref().unwrap().path, project);
    assert!(state
        .deliveries
        .iter()
        .filter(|row| row["kind"] == "accepted")
        .all(|row| row["written_to_directory"] == true && row["merged"] == false));
    session
        .task_operation(
            id,
            "directions",
            json!({"text":"directory-resume：保留成果并再次核对"}),
        )
        .unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    session.task_operation(id, "delete", json!({})).unwrap();
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
    assert!(!project.join(".git").exists());
}

#[test]
fn ordinary_directory_preserves_external_edits() {
    let (fixture, project, input) = setup();
    fs::remove_dir_all(project.join(".git")).unwrap();
    fs::write(project.join("app.txt"), "initial").unwrap();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    fs::write(project.join("app.txt"), "用户在任务运行期间修改").unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_ne!(session.list_tasks()[0]["status"], "Succeeded");
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "用户在任务运行期间修改"
    );
    assert!(!project.join(".git").exists());
}

#[test]
fn automatic_check_discovery_needs_no_user_selection_and_never_executes_project_code() {
    let (fixture, project, input) = setup();
    fs::write(
        project.join("automatic.test.cjs"),
        "require('node:fs').writeFileSync('scan-side-effect','must not run during discovery');",
    )
    .unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "添加只读发现测试准备"]);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let run = data.join("native-runs").join(id);
    let context: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000001/context.json")).unwrap()).unwrap();
    assert_eq!(context["project_check_discovery"]["executed"], false);
    assert!(context["project_check_discovery"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["id"] == "node-test"));
    assert_eq!(context["checks"], json!({}));
    assert!(!project.join("scan-side-effect").exists());
    let state = agent_workflow::read(&run).unwrap();
    assert!(state.config.acceptance_plan.is_none());
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
}

#[test]
fn no_existing_checks_still_delivers_with_role_defined_verification() {
    let (fixture, _project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let run = data.join("native-runs").join(id);
    let context: Value =
        serde_json::from_slice(&fs::read(run.join("turns/000001/context.json")).unwrap()).unwrap();
    assert!(context["project_check_discovery"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["id"] == "git-diff"));
    let state = agent_workflow::read(&run).unwrap();
    assert!(state
        .execution_receipts
        .iter()
        .any(|r| r.check_id == "actual-content"));
    assert!(state
        .deliveries
        .iter()
        .filter(|row| row["kind"] == "accepted")
        .all(|row| row["available"] == true));
}

fn wait_input_review(session: &Session) -> Value {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let rows = session.list_tasks()[0]["workflow"]["input_reviews"]
            .as_array()
            .unwrap()
            .clone();
        if let Some(row) = rows.last().filter(|r| r["status"] != "analyzing") {
            return row.clone();
        }
        assert!(std::time::Instant::now() < until, "analysis did not finish");
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}
#[test]
fn reviewer_intake_analyzes_before_enqueue_preserves_original_and_is_idempotent() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let before = fs::read(run.join("workflow.json")).unwrap();
    let request =
        json!({"id":"a".repeat(64),"text":"slow-analysis：新增运营报表，不能删掉现有需求"});
    let result = session
        .task_operation(id, "review-input", request.clone())
        .unwrap();
    assert_eq!(result["status"], "analyzing");
    assert!(agent_workflow::pending_inputs(&run)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
    assert_eq!(wait_input_review(&session)["status"], "queued");
    let pending = agent_workflow::pending_inputs(&run).unwrap();
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert!(pending[0]["text"]
        .as_str()
        .unwrap()
        .contains("用户原始需求"));
    assert!(pending[0]["text"]
        .as_str()
        .unwrap()
        .contains("不能删掉现有需求"));
    assert_eq!(
        pending[0]["review"]["requirements"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
    assert_eq!(
        fs::read_to_string(project.join("README.md")).unwrap(),
        "original\n"
    );
    session.task_operation(id, "review-input", request).unwrap();
    assert_eq!(wait_input_review(&session)["status"], "queued");
    assert_eq!(
        agent_workflow::pending_inputs(&run)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let view = session.list_tasks();
    assert_eq!(view[0]["workflow"]["total_usage"]["calls"], 1);
    assert_eq!(view[0]["workflow"]["calls"], 0);
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    assert_eq!(
        reopened.list_tasks()[0]["workflow"]["input_reviews"][0]["status"],
        "queued"
    );
}

#[test]
fn reviewer_intake_rejects_reused_request_ids_when_attachments_change() {
    use base64::Engine;
    let (fixture, _project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let upload = |content: &[u8]| {
        session.service_operation("attachments-upload",json!({"name":"需求.txt","base64":base64::engine::general_purpose::STANDARD.encode(content)})).unwrap()["id"].clone()
    };
    let first = upload(b"original requirement");
    let replacement = upload(b"changed requirement");
    let request = json!({"id":"f".repeat(64),"text":"新增报表","attachments":[first]});
    session
        .task_operation(id, "review-input", request.clone())
        .unwrap();
    assert_eq!(wait_input_review(&session)["status"], "queued");
    let mut changed = request.clone();
    changed["attachments"] = json!([replacement]);
    assert!(session
        .task_operation(id, "review-input", changed)
        .unwrap_err()
        .contains("附件已变化"));
    let mut removed = request.clone();
    removed["attachments"] = json!([]);
    assert!(session
        .task_operation(id, "review-input", removed)
        .unwrap_err()
        .contains("附件已变化"));
    // Identical content and an explicit retry both reuse the original queue
    // entry and never spend another model call.
    assert_eq!(
        session.task_operation(id, "review-input", request).unwrap()["status"],
        "queued"
    );
    assert_eq!(
        session
            .task_operation(id, "retry-input-review", json!({"id":"f".repeat(64)}))
            .unwrap()["status"],
        "queued"
    );
    let pending = agent_workflow::pending_inputs(&data.join("native-runs").join(id)).unwrap();
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert_eq!(
        session.list_tasks()[0]["workflow"]["total_usage"]["calls"],
        1
    );
}
#[test]
fn reviewer_intake_failure_and_budget_are_recoverable_without_enqueueing_raw_text() {
    let (fixture, _project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(1);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let request = json!({"id":"b".repeat(64),"text":"needs-clarification：新增报表"});
    session.task_operation(id, "review-input", request).unwrap();
    assert_eq!(wait_input_review(&session)["status"], "failed");
    assert!(agent_workflow::pending_inputs(&run)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
    session
        .task_operation(id, "retry-input-review", json!({"id":"b".repeat(64)}))
        .unwrap();
    assert_eq!(wait_input_review(&session)["status"], "failed");
    assert_eq!(
        session.list_tasks()[0]["workflow"]["total_usage"]["calls"],
        1
    );
    let mut roles = agent_workflow::read(&run).unwrap().config.reviewer;
    roles.model = "repaired".into();
    session
        .task_operation(id, "roles", json!({"reviewer":roles}))
        .unwrap();
    session
        .task_operation(
            id,
            "budget",
            json!({"max_agent_calls":5,"max_runtime_seconds":36000,"max_storage_mb":20480}),
        )
        .unwrap();
    session
        .task_operation(id, "retry-input-review", json!({"id":"b".repeat(64)}))
        .unwrap();
    assert_eq!(wait_input_review(&session)["status"], "queued");
    assert_eq!(
        session.list_tasks()[0]["workflow"]["total_usage"]["calls"],
        2
    );
    assert_eq!(
        agent_workflow::pending_inputs(&run)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn reviewer_intake_runs_while_worker_is_active_without_changing_its_binding() {
    let (fixture, _project, mut input) = setup();
    input["agent"]["requirement"] = json!("live-input-block：交付并保留现场");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let worker = session.start_task(id, |_| {}).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !run.join("turns/000003/live-input-ready").exists() {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let before = agent_workflow::read(&run).unwrap();
    session
        .task_operation(
            id,
            "review-input",
            json!({"id":"c".repeat(64),"text":"运行中新增报表，继续保留 Worker 候选"}),
        )
        .unwrap();
    assert_eq!(wait_input_review(&session)["status"], "queued");
    let during = agent_workflow::read(&run).unwrap();
    assert_eq!(during.binding, before.binding);
    assert_eq!(during.calls, 3);
    assert_eq!(during.active_since, before.active_since);
    assert_eq!(session.list_tasks()[0]["status"], "Running");
    fs::write(run.join("turns/000003/live-input-release"), "continue").unwrap();
    worker.join().unwrap();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(
        agent_workflow::read(&run)
            .unwrap()
            .deliveries
            .iter()
            .filter(|r| r["kind"] == "candidate" && r["task_id"] == "BUILD")
            .count(),
        1
    );
}

#[test]
fn reviewer_intake_can_be_cancelled_without_enqueueing_or_modifying_source() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    session
        .task_operation(
            id,
            "review-input",
            json!({"id":"d".repeat(64),"text":"slow-analysis：准备需求后取消"}),
        )
        .unwrap();
    session
        .task_operation(id, "cancel-input-review", json!({}))
        .unwrap();
    assert_eq!(wait_input_review(&session)["status"], "failed");
    assert!(agent_workflow::pending_inputs(&run)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(
        fs::read_to_string(project.join("README.md")).unwrap(),
        "original\n"
    );
    assert_eq!(session.list_tasks()[0]["status"], "Pending");
}

#[test]
fn relative_artifact_reports_route_without_reexecuting_worker_and_keep_resolution_audit(){
 let(fixture,project,mut input)=setup();input["agent"]["requirement"]=json!("relative-artifact-report：交付 app.txt 并保留原始日志");
 let data=fixture.0.join("data");let session=Session::open(&data,&[],vec![]).unwrap();let task=session.create_task(serde_json::from_value(input).unwrap()).unwrap();let id=task["id"].as_str().unwrap();session.start_task(id,|_|{}).unwrap().join().unwrap();let run=data.join("native-runs").join(id);let state=agent_workflow::read(&run).unwrap();assert_eq!(session.list_tasks()[0]["status"],"Succeeded","{}",state.last_error);assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(),"delivered");
 let checkpoint=open_run(&state.checkpoint_directory,&state.binding).unwrap();let audits:Vec<_>=checkpoint.receipts.iter().filter(|(k,_)|k.starts_with("/evidence/path-resolution/")).collect();assert!(!audits.is_empty());
 for(_,audit)in audits{for change in audit["changes"].as_array().unwrap(){assert!(Path::new(change["absolute"].as_str().unwrap()).is_absolute());assert!(!Path::new(change["original"].as_str().unwrap()).is_absolute());}}
 assert_eq!(state.report_repairs,0);assert!(state.calls<=6,"unexpected repeated calls: {}",state.calls);
}

#[test]
fn business_status_uses_required_final_checks_and_exposes_main_delivery(){
 let(fixture,project,mut input)=setup();input["agent"]["auto_merge"]=json!(false);let data=fixture.0.join("data");let session=Session::open(&data,&[],vec![]).unwrap();let task=session.create_task(serde_json::from_value(input).unwrap()).unwrap();let id=task["id"].as_str().unwrap();session.start_task(id,|_|{}).unwrap().join().unwrap();let run=data.join("native-runs").join(id);let workflow=run.join("workflow.json");let mut state:Value=serde_json::from_slice(&fs::read(&workflow).unwrap()).unwrap();let deliveries=state["deliveries"].as_array_mut().unwrap();let delivery=deliveries.iter_mut().find(|r|r["kind"]=="accepted").unwrap();let task_id=delivery["task_id"].clone();delivery["checks"].as_array_mut().unwrap().push(json!({"check_id":"preparation-attempt-1","status":"failed","exit_code":1}));fs::write(&workflow,serde_json::to_vec(&state).unwrap()).unwrap();
 let business=session.task_operation(id,"business-progress",json!({})).unwrap();let row=business["assignments"].as_array().unwrap().iter().find(|r|r["id"]==task_id).unwrap();assert_eq!(row["status"],"available");assert_eq!(row["merged"],true);assert_eq!(business["auto_merge"],true);assert!(business["task_branch"].as_str().unwrap().starts_with("auto-monitor/"));assert!(project.join("app.txt").exists());assert!(row["checks"].as_array().unwrap().iter().any(|r|r["check_id"]=="preparation-attempt-1"&&r["status"]=="failed"));
 let delivery=state["deliveries"].as_array_mut().unwrap().iter_mut().find(|r|r["task_id"]==task_id&&r["kind"]=="accepted").unwrap();delivery["checks"].as_array_mut().unwrap().push(json!({"check_id":"actual-content","status":"failed","exit_code":1}));fs::write(&workflow,serde_json::to_vec(&state).unwrap()).unwrap();let business=session.task_operation(id,"business-progress",json!({})).unwrap();assert_eq!(business["assignments"].as_array().unwrap().iter().find(|r|r["id"]==task_id).unwrap()["status"],"partial");
}

#[test]
fn each_accepted_assignment_reaches_main_before_the_next_assignment_runs() {
    for legacy in [false, true] {
        let (fixture, project, mut input) = setup();
        git(&project, &["branch", "-m", "main", "master"]);
        let original = git(&project, &["rev-parse", "master"]);
        input["agent"]["auto_merge"] = json!(false);
        input["agent"]["max_agent_calls"] = json!(4);
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let created = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = created["id"].as_str().unwrap();
        let run = data.join("native-runs").join(id);
        assert_eq!(git(&project, &["branch", "--show-current"]), "master");
        if legacy {
            // A saved pre-upgrade workflow still names master and disables merging.
            let path = run.join("workflow.json");
            let mut saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            saved["source_branch"] = json!("master");
            saved["repository_workspaces"]["main"]["source_branch"] = json!("master");
            saved["config"]["auto_merge"] = json!(false);
            fs::write(path, serde_json::to_vec(&saved).unwrap()).unwrap();
        }
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let first = agent_workflow::read(&run).unwrap();
        assert_eq!(first.calls, 4, "{}", first.last_error);
        let checkpoint = open_run(&first.checkpoint_directory, &first.binding).unwrap();
        assert_eq!(checkpoint.accepted, ["BUILD"]);
        assert_eq!(first.source_branch, "main");
        assert!(first.config.auto_merge);
        assert_eq!(first.repository_workspaces["main"].source_branch, "main");
        let delivery = first.deliveries.iter().find(|r| r["kind"] == "accepted").unwrap();
        assert_eq!(delivery["merged"], true);
        assert_eq!(git(&project, &["rev-parse", "main"]), delivery["commit"].as_str().unwrap());
        assert_eq!(git(&project, &["rev-parse", "master"]), original);
        assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
        let calls = first.calls;
        drop(session);
        let reopened = Session::open(&data, &[], vec![]).unwrap();
        reopened.task_operation(id, "budget", json!({"max_agent_calls":30})).unwrap();
        reopened.start_task(id, |_| {}).unwrap().join().unwrap();
        let completed = agent_workflow::read(&run).unwrap();
        assert_eq!(reopened.list_tasks()[0]["status"], "Succeeded", "{}", completed.last_error);
        assert_eq!(completed.calls, calls + 2);
        assert!(completed.deliveries.iter().filter(|r| r["kind"] == "accepted").all(|r| r["merged"] == true));
        assert_eq!(git(&project, &["rev-parse", "master"]), original);
        assert!(git(&project, &["status", "--porcelain"]).is_empty());
    }
}

#[test]
fn main_publication_preserves_other_branches_and_waits_for_dirty_or_occupied_checkouts() {
    for mode in ["existing", "diverged", "dirty", "occupied"] {
        let (fixture, project, input) = setup();
        let original = git(&project, &["rev-parse", "HEAD"]);
        git(&project, &["branch", "master"]);
        if mode == "diverged" {
            fs::write(project.join("operator.txt"), "保留 main 的提交").unwrap();
            git(&project, &["add", "."]);
            git(&project, &["commit", "-m", "记录 main 上的独立修改"]);
        }
        git(&project, &["switch", "master"]);
        if mode == "occupied" {
            git(&project, &["worktree", "add", fixture.0.join("main-peer").to_str().unwrap(), "main"]);
        }
        if mode == "dirty" {
            fs::write(project.join("operator.txt"), "保留我的内容").unwrap();
        }
        let session = Session::open(&fixture.0.join("data"), &[], vec![]).unwrap();
        let result = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = result["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        if mode == "existing" || mode == "diverged" {
            assert_eq!(git(&project, &["branch", "--show-current"]), "main");
        } else {
            let state = agent_workflow::read(&fixture.0.join("data/native-runs").join(id)).unwrap();
            assert!(!state.deliveries.iter().any(|r|r["kind"] == "accepted"));
            assert!(!state.last_error.is_empty());
            assert!(!project.join("app.txt").exists());
            assert_eq!(git(&project, &["branch", "--show-current"]), "master");
            if mode == "dirty" {
                assert_eq!(fs::read_to_string(project.join("operator.txt")).unwrap(), "保留我的内容");
                fs::remove_file(project.join("operator.txt")).unwrap();
            } else {
                git(&project, &["worktree", "remove", fixture.0.join("main-peer").to_str().unwrap()]);
            }
            let calls = state.calls;
            session.start_task(id, |_| {}).unwrap().join().unwrap();
            let resumed = agent_workflow::read(&fixture.0.join("data/native-runs").join(id)).unwrap();
            assert_eq!(session.list_tasks()[0]["status"], "Succeeded", "{}", resumed.last_error);
            assert_eq!(resumed.calls, calls + 2, "不得重复已捕获的实施和审查");
        }
        if mode == "diverged" {
            assert_eq!(fs::read_to_string(project.join("operator.txt")).unwrap(), "保留 main 的提交");
        }
        assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered");
        assert_eq!(git(&project, &["rev-parse", "master"]), original);
    }
}

#[test]
fn removed_master_resolves_to_main_only_with_accepted_delivery_and_preserves_reports() {
    let (fixture, project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let created = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = created["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let path = run.join("workflow.json");
    let original: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut legacy = original.clone();
    legacy["source_branch"] = json!("master");
    legacy["repository_workspaces"]["main"]["source_branch"] = json!("master");
    let save = |value: &Value| fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
    save(&legacy);
    let bytes = fs::read(&path).unwrap();
    let resolved = agent_workflow::read(&run).unwrap();
    assert_eq!(resolved.source_branch, "main");
    assert_eq!(resolved.repository_workspaces["main"].source_branch, "main");
    assert_eq!(fs::read(&path).unwrap(), bytes, "读取不改写现场文件");
    let progress = session.task_operation(id, "business-progress", json!({})).unwrap();
    assert_eq!(progress["source_branch"], "main");
    assert!(matches!(agent_workflow::run(&run, &std::sync::atomic::AtomicU8::new(0), |_, _| {}).unwrap(), agent_workflow::WorkflowOutcome::Complete));
    let resumed = agent_workflow::read(&run).unwrap();
    assert_eq!(resumed.calls, original["calls"].as_u64().unwrap());
    assert_eq!(resumed.deliveries, serde_json::from_value::<Vec<Value>>(original["deliveries"].clone()).unwrap());
    assert_eq!(session.list_tasks()[0]["status"], "Succeeded");

    // A retained source ref, unrelated main, absent proof, and a pending intent must not migrate.
    git(&project, &["branch", "master"]);
    save(&legacy);
    assert_eq!(agent_workflow::read(&run).unwrap().source_branch, "master");
    git(&project, &["branch", "-D", "master"]);
    let mut no_proof = legacy.clone();
    no_proof["deliveries"] = json!([]);
    save(&no_proof);
    assert_eq!(agent_workflow::read(&run).unwrap().source_branch, "master");
    save(&legacy);
    fs::write(run.join("source-publication.json"), "preserve pending intent").unwrap();
    assert_eq!(agent_workflow::read(&run).unwrap().source_branch, "master");
    fs::remove_file(run.join("source-publication.json")).unwrap();
    git(&project, &["switch", "-c", "operator"]);
    assert_eq!(agent_workflow::read(&run).unwrap().source_branch, "master");
    git(&project, &["switch", "main"]);
    let base = git(&project, &["rev-list", "--max-parents=0", "HEAD"]);
    git(&project, &["reset", "--hard", &base]);
    assert_eq!(agent_workflow::read(&run).unwrap().source_branch, "master");
    // Legacy workflows without the repository map use the same proof.
    git(&project, &["reset", "--hard", original["deliveries"].as_array().unwrap().iter().rev().find(|r|r["kind"]=="accepted").unwrap()["commit"].as_str().unwrap()]);
    legacy["repository_workspaces"] = json!({});
    save(&legacy);
    assert_eq!(agent_workflow::read(&run).unwrap().source_branch, "main");
}

#[test]
fn business_delivery_exposes_results_and_deduplicates_only_successful_workspace_artifacts() {
    let (fixture, _, mut input) = setup();
    input["agent"]["requirement"] = json!("relative-artifact-report：交付 app.txt 并保留原始日志");
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    let before = fs::read(run.join("workflow.json")).unwrap();
    let result = session.task_operation(id, "business-progress", json!({})).unwrap();
    for row in result["assignments"].as_array().unwrap() {
        let assignment = checkpoint.tasks.iter().find(|task|task.id == row["id"].as_str().unwrap()).unwrap();
        assert_eq!(row["outputs"], assignment.contract["outputs"]);
        assert_eq!(row["summary"], checkpoint.receipts[&assignment.id]["summary"]);
        assert_eq!(row["files"], json!(["app.txt"]));
    }
    assert_eq!(result["assignments"][1]["kind"], "verification");
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
    let mut saved: Value = serde_json::from_slice(&before).unwrap();
    let delivery = saved["deliveries"].as_array_mut().unwrap().iter_mut().find(|row|row["kind"]=="accepted").unwrap();
    delivery["checks"].as_array_mut().unwrap().extend([
        json!({"status":"passed","exit_code":0,"artifacts":[state.workspace.join("app.txt"),state.workspace.join("app.txt"),state.workspace.join("../outside.txt"),fixture.0.join("outside.txt"),state.workspace,17]}),
        json!({"status":"failed","exit_code":1,"artifacts":[state.workspace.join("failed.txt")]}),
        json!({"status":"passed","exit_code":1,"artifacts":[state.workspace.join("nonzero.txt")]})
    ]);
    fs::write(run.join("workflow.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
    let result = session.task_operation(id, "business-progress", json!({})).unwrap();
    assert_eq!(result["assignments"][0]["files"], json!(["app.txt"]));
}

#[test]
fn task_chat_codex_runs_host_commands_and_formal_operations() {
    let (fixture, _project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(100);
    let program = fixture.0.join("chat-codex.py");
    let binary = std::env::current_exe().unwrap();
    let script = format!(r#"#!/usr/bin/python3
import json,pathlib,subprocess,sys
prompt=sys.stdin.read()
args=sys.argv[1:]
context=json.loads((pathlib.Path(args[args.index('-o')+1]).parent/'context.json').read_text())
assert args[args.index('--sandbox')+1]=='danger-full-access'
assert not any(a.startswith('default_permissions=') for a in args)
root=pathlib.Path(context['execution_root'])
assert context['read_only'] is False
assert json.loads((root/'filesystem.json').read_text())['mechanism']=='host'
(root/'host-command.txt').write_text('executed')
subprocess.run([{binary},'--ignored','--exact','role_child','--nocapture','--quiet','--',str(root/'context.json'),args[args.index('-o')+1]],check=True)
"#, binary=serde_json::to_string(&binary).unwrap());
    fs::write(&program,script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&program,fs::Permissions::from_mode(0o755)).unwrap();
    input["agent"]["reviewer"] = json!({"program":program,"provider":"codex","connection_mode":"cli"});
    let data=fixture.0.join("data");
    let session=Session::open(&data,&[],vec![]).unwrap();
    let task=session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id=task["id"].as_str().unwrap();
    session.control_task(id,"stop").unwrap();
    for (index,question) in ["chat-bad-order","chat-recursive","chat-stop","chat-start"].iter().enumerate() {
        let revision=session.task_operation(id,"task-chat",json!({})).unwrap()["revision"].clone();
        let selected = session.task_operation(id,"task-chat",json!({"action":"send","revision":revision,"id":format!("case-{index}"),"text":question})).unwrap()["session"].clone();
        let mut result=Value::Null;
        for _ in 0..400 {
            result=session.task_operation(id,"task-chat",json!({"session":selected})).unwrap();
            if result["busy"]==false {break;}
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(result["busy"],false,"{result}");
        let messages=result["messages"].as_array().unwrap();
        let message=messages.iter().find(|row|row["text"]==*question).unwrap();
        if message["status"] == "failed" && index >= 2 {
            let directory=Path::new(message["logs"].as_str().unwrap());
            for entry in fs::read_dir(directory).unwrap() {
                let stderr=entry.unwrap().path().join("turns/000001/stderr.log");
                if stderr.exists() { eprintln!("{}",fs::read_to_string(stderr).unwrap()); }
            }
        }
        if index<2 {assert_eq!(message["status"],"failed","{message}");} else {assert_eq!(message["status"],"ready","{message}");}
        if index==3 {session.control_task(id,"stop").unwrap();}
    }
}

#[test]
fn task_chat_executes_in_current_worktree_and_retains_changes() {
    let (fixture, _project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.control_task(id, "stop").unwrap();
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    fs::write(state.workspace.join("existing.txt"), "保留用户文件").unwrap();
    let revision = session.task_operation(id, "task-chat", json!({})).unwrap()["revision"].clone();
    let request = json!({"action":"send","revision":revision,"id":"write","text":"write-chat-file"});
    session.task_operation(id, "task-chat", request.clone()).unwrap();
    let mut result = Value::Null;
    for _ in 0..400 {
        result = session.task_operation(id, "task-chat", json!({})).unwrap();
        if result["busy"] == false { break; }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(result["messages"][0]["status"], "failed", "{result}");
    assert_eq!(fs::read_to_string(state.workspace.join("chat-result.txt")).unwrap(), "对话实际写入");
    assert_eq!(fs::read_to_string(state.workspace.join("existing.txt")).unwrap(), "保留用户文件");
    let status_path = run.join("monitor-diagnoses").join(revision.as_str().unwrap()).join("chat/write/status.json");
    let mut status = Value::Null;
    for _ in 0..200 {
        status = serde_json::from_slice(&fs::read(&status_path).unwrap()).unwrap();
        if status["task_operations"].as_array().is_some_and(|rows| rows.len() == 2) { break; }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(status["task_operations"][0]["action"], "budget");
    assert!(status["task_operations"][1]["error"].is_string());
    let saved = agent_workflow::read(&run).unwrap();
    assert_eq!(saved.config.max_agent_calls, 123);
    assert_eq!(saved.binding, state.binding);
    assert_eq!(saved.calls, state.calls);
    session.task_operation(id, "task-chat", request).unwrap();
    assert_eq!(session.task_operation(id, "task-chat", json!({})).unwrap()["messages"].as_array().unwrap().len(), 1);
}

#[test]
fn task_chat_reuses_native_analysis_and_recovers_saved_conversation() {
    let (fixture, _project, mut input) = setup();
    input["agent"]["max_agent_calls"] = json!(200);
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    assert_eq!(session.task_operation(id, "task-chat", json!({})).unwrap()["read_only"], false);
    session.control_task(id, "stop").unwrap();
    let run = data.join("native-runs").join(id);
    let mut workflow: Value = serde_json::from_slice(&fs::read(run.join("workflow.json")).unwrap()).unwrap();
    workflow["last_error"] = json!("HTTP 401 Authorization: Bearer sk-secret-example-token");
    let checkpoint_path = workflow["checkpoint_directory"].as_str().unwrap();
    let checkpoint_path = PathBuf::from(checkpoint_path);
    let binding = serde_json::from_value(workflow["binding"].clone()).unwrap();
    let mut checkpoint = open_run(&checkpoint_path, &binding).unwrap();
    checkpoint.phase = RunPhase::Plan;
    save_run(&checkpoint_path, &checkpoint).unwrap();
    fs::write(run.join("workflow.json"), serde_json::to_vec(&workflow).unwrap()).unwrap();
    let get = || session.task_operation(id, "task-chat", json!({})).unwrap();
    let initial = get();
    assert!(session.task_operation(id, "task-chat", json!({"action":"send","revision":"stale","id":"stale","text":"hi"})).unwrap_err().contains("版本"));
    assert!(!initial["reason"].as_str().unwrap().contains("sk-secret-example-token"));
    let revision = initial["revision"].clone();
    let send = |key: &str, text: &str| session.task_operation(id, "task-chat",
        json!({"action":"send","revision":revision,"id":key,"text":text}));
    assert!(session.task_operation(id, "task-chat", json!({"action":"invalid"})).is_err());
    assert!(session.task_operation(id, "task-chat", json!({"action":"cancel"})).is_err());
    assert!(send("first", "slow-analysis").unwrap()["busy"].as_bool().unwrap());
    assert!(send("first", "slow-analysis").is_ok());
    assert!(send("first", "conflict").is_err());
    assert_eq!(send("other", "another").unwrap()["messages"][1]["status"], "queued");
    assert!(session.task_operation(id, "monitor-diagnosis", json!({"action":"analyze"})).is_ok());
    assert!(session.start_task(id, |_| {}).is_err());
    for action in ["retry-report", "roles", "budget", "replan-recovery", "delete", "directions", "review-input", "checks", "queue-remove", "queue-move", "approve-plan", "approve-module", "resume-wait"] {
        let error = session.task_operation(id, action, json!({"checks":{"existing":"true"},"index":0,"from":0,"to":0})).unwrap_err();
        assert!(error.contains("分析"), "{action}: {error}");
    }
    assert!(session.task_operation(id, "cancel-input-review", json!({})).is_err());
    session.task_operation(id, "task-chat", json!({"action":"cancel"})).unwrap();
    let wait = || {
        for _ in 0..200 {
            let value = get();
            if value["busy"] == false { return value; }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("对话超时");
    };
    assert_eq!(wait()["messages"][0]["status"], "failed");
    assert_eq!(wait()["messages"][1]["status"], "failed");
    send("second", "详细步骤").unwrap();
    assert_eq!(wait()["messages"][2]["status"], "ready");
    let create = session.task_operation(id, "task-chat", json!({"action":"create","revision":revision,"id":"session-one"})).unwrap();
    let selected = create["session"].clone();
    assert_eq!(create["messages"], json!([]));
    assert_eq!(session.task_operation(id, "task-chat", json!({"action":"create","revision":revision,"id":"session-one"})).unwrap()["session"], selected);
    assert!(session.task_operation(id, "task-chat", json!({"action":"create","revision":"obsolete","id":"bad"})).is_err());
    assert!(session.task_operation(id, "task-chat", json!({"session":"../bad"})).is_err());
    let history = || session.task_operation(id, "task-chat", json!({"session":selected})).unwrap();
    for number in 0..21 {
        session.task_operation(id, "task-chat", json!({"action":"send","session":selected,"revision":revision,"id":format!("message-{number}"),"text":format!("问题{number}")})).unwrap();
        for _ in 0..400 {
            if history()["busy"] == false { break; }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(history()["messages"][number]["status"], "ready");
    }
    let compacted = history();
    assert_eq!(compacted["messages"].as_array().unwrap().len(), 21);
    assert_eq!(compacted["compression"]["through_sequence"], 16);
    let session_root = run.join("monitor-diagnoses").join(revision.as_str().unwrap()).join("chat-sessions/session-one");
    let request: Value = serde_json::from_slice(&fs::read(session_root.join("chat/message-20/request.json")).unwrap()).unwrap();
    assert_eq!(request["diagnosis"]["conversation"]["messages"].as_array().unwrap().len(), 4);
    assert!(request["diagnosis"]["conversation"]["compression"]["summary"].is_string());
    let restored_messages = session.task_operation(id, "task-chat", json!({"session":selected})).unwrap();
    assert_eq!(restored_messages["compression"], compacted["compression"]);
    for (case, question) in [("fail-compact", "normal"), ("good", "fail-answer"), ("slow-compact", "normal"), ("slow-compact-io", "normal")] {
        let name = format!("case-{case}");
        let created = session.task_operation(id, "task-chat", json!({"action":"create","id":name,"revision":revision})).unwrap();
        let selected = created["session"].clone();
        let directory = run.join("monitor-diagnoses").join(revision.as_str().unwrap()).join("chat-sessions").join(name);
        for n in 1..=12 {
            let path = directory.join("chat").join(format!("seed-{n}")); fs::create_dir_all(&path).unwrap();
            fs::write(path.join("request.json"), serde_json::to_vec(&json!({"id":format!("seed-{n}"),"sequence":n,"text":case})).unwrap()).unwrap();
            fs::write(path.join("status.json"), r#"{"status":"ready","summary":"事实","requirements":["验证"]}"#).unwrap();
        }
        session.task_operation(id, "task-chat", json!({"action":"send","id":"question","session":selected,"revision":revision,"text":question})).unwrap();
        if case.starts_with("slow-compact") {
            for _ in 0..200 { if directory.join("chat/question/compact/request.json").exists() { break; } std::thread::sleep(std::time::Duration::from_millis(10)); }
            if case == "slow-compact" { session.task_operation(id, "task-chat", json!({"action":"cancel"})).unwrap(); }
            else {
                fs::create_dir(directory.join("compression.json")).unwrap();
                for _ in 0..400 { if get()["busy"] == false { break; } std::thread::sleep(std::time::Duration::from_millis(25)); }
                fs::remove_dir(directory.join("compression.json")).unwrap();
            }
        }
        let mut result = Value::Null;
        for _ in 0..400 {
            result = session.task_operation(id, "task-chat", json!({"session":selected})).unwrap();
            if result["busy"] == false { break; }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(result["messages"][12]["status"], "failed");
        assert_eq!(directory.join("compression.json").exists(), case == "good");
        let calls: Value = serde_json::from_slice(&fs::read(run.join("input-review-ledger.json")).unwrap()).unwrap();
        if case == "good" {
            session.task_operation(id, "task-chat", json!({"action":"send","id":"retry","session":selected,"revision":revision,"text":"正常重试"})).unwrap();
            for _ in 0..400 { if session.task_operation(id,"task-chat",json!({"session":selected})).unwrap()["busy"] == false { break; } std::thread::sleep(std::time::Duration::from_millis(25)); }
            let after: Value = serde_json::from_slice(&fs::read(run.join("input-review-ledger.json")).unwrap()).unwrap();
            assert_eq!(after["calls"].as_u64().unwrap(), calls["calls"].as_u64().unwrap()+1);
        }
        session.task_operation(id,"task-chat",json!({"action":"delete","session":selected,"revision":revision})).unwrap();
    }
    session.task_operation(id, "task-chat", json!({"action":"delete","session":selected,"revision":revision})).unwrap();
    assert!(!session_root.exists());
    assert_eq!(get()["messages"].as_array().unwrap().len(), 3);
    let run = data.join("native-runs").join(id);
    let chat = run.join("monitor-diagnoses").join(revision.as_str().unwrap()).join("chat");
    // Simulate a process exit after request publication but before status publication.
    let saved = chat.join("interrupted"); fs::create_dir_all(&saved).unwrap();
    fs::write(saved.join("request.json"), serde_json::to_vec(&json!({"id":"interrupted","sequence":4,"text":"保留原请求"})).unwrap()).unwrap();
    let value = get();
    assert_eq!(value["messages"][3]["status"], "failed");
    fs::write(saved.join("status.json"), r#"{"status":"analyzing"}"#).unwrap();
    assert_eq!(get()["messages"][3]["status"], "failed");
    send("after-restart", "继续追问").unwrap();
    assert_eq!(wait()["messages"][4]["status"], "ready");
    let stale: Value = serde_json::from_slice(&fs::read(saved.join("status.json")).unwrap()).unwrap();
    assert_eq!(stale["status"], "failed");
    let workflow = agent_workflow::read(&run).unwrap();
    assert_eq!(workflow.calls, 0);
    let ledger: Value = serde_json::from_slice(&fs::read(run.join("input-review-ledger.json")).unwrap()).unwrap();
    assert!(ledger["calls"].as_u64().unwrap() >= 1);
    drop(session);
    let restored = Session::open(&data, &[], vec![]).unwrap();
    let history = restored.task_operation(id, "task-chat", json!({})).unwrap();
    assert_eq!(history["messages"].as_array().unwrap().len(), 5);
    assert_eq!(history["messages"][2]["summary"], "建议 详细步骤");
    restored.shutdown().unwrap();
    assert!(restored.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"closed","text":"hi"})).unwrap_err().contains("退出"));
    drop(restored);
    let record_path = data.join("native-tasks").join(format!("{id}.json"));
    let mut record: Value = serde_json::from_slice(&fs::read(&record_path).unwrap()).unwrap();
    record["task"]["status"] = json!("Failed");
    fs::write(&record_path, serde_json::to_vec(&record).unwrap()).unwrap();
    let failed = Session::open(&data, &[], vec![]).unwrap();
    assert_eq!(failed.task_operation(id, "monitor-diagnosis", json!({})).unwrap()["status"], "idle");
    failed.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"failed-task","text":"slow-analysis"})).unwrap();
    assert!(failed.task_operation(id, "monitor-diagnosis", json!({"action":"analyze"})).unwrap_err().contains("分析"));
    failed.shutdown().unwrap();
}

#[test]
fn task_chat_externalizes_large_evidence_and_explains_executor_overflow() {
    let (fixture, _project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.control_task(id, "stop").unwrap();
    let run = data.join("native-runs").join(id);
    let mut state = agent_workflow::read(&run).unwrap();
    state.last_error = "环境工具待配置".into();
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    checkpoint.receipts.insert("/historical/evidence".into(), json!({"body":"完整证据".repeat(400000)}));
    save_run(&state.checkpoint_directory, &checkpoint).unwrap();
    fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let before = fs::read(run.join("workflow.json")).unwrap();
    let get = || session.task_operation(id, "task-chat", json!({})).unwrap();
    let revision = get()["revision"].clone();
    let wait = || {
        for _ in 0..400 {
            let value = get();
            if value["busy"] == false { return value; }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("对话未完成");
    };
    for (key, question) in [("large", "请分析当前失败"), ("overflow", "simulate-context-overflow"), ("retry", "请分析当前失败")] {
        session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":key,"text":question})).unwrap();
        let value = wait();
        let message = value["messages"].as_array().unwrap().last().unwrap();
        if key == "overflow" {
            assert_eq!(message["status"], "failed");
            assert!(message["error"].as_str().unwrap().contains("上下文超限"));
        } else { assert_eq!(message["status"], "ready", "{message}"); }
    }
    let chat = run.join("monitor-diagnoses").join(revision.as_str().unwrap()).join("chat/large");
    let attempt = fs::read_dir(&chat).unwrap().map(|entry| entry.unwrap().path()).find(|path|path.file_name().unwrap().to_string_lossy().starts_with("attempt-")).unwrap();
    let turn = attempt.join("turns/000001");
    assert!(fs::read_to_string(turn.join("prompt.md")).unwrap().chars().count() < 64000);
    let context: Value = serde_json::from_slice(&fs::read(turn.join("context.json")).unwrap()).unwrap();
    let evidence: Value = serde_json::from_slice(&fs::read(context["evidence_index"]["file"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(evidence["input_analysis"]["diagnosis"]["receipts"]["/historical/evidence"], checkpoint.receipts["/historical/evidence"]);
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
    state.last_error = "<".repeat(7900);
    fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let revision = get()["revision"].clone();
    session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"escape","text":"<".repeat(7900)})).unwrap();
    let escaped = wait();
    assert_eq!(escaped["messages"][0]["status"], "ready", "{escaped}");
    let directory = run.join("monitor-diagnoses").join(revision.as_str().unwrap()).join("chat/escape");
    let attempt = fs::read_dir(&directory).unwrap().map(|entry|entry.unwrap().path()).find(|path|path.file_name().unwrap().to_string_lossy().starts_with("attempt-")).unwrap();
    let turn = attempt.join("turns/000001");
    assert!(turn.join("diagnostic-instructions.md").exists());
    assert!(fs::read_to_string(turn.join("prompt.md")).unwrap().chars().count() < 64000);
    let mut raw = serde_json::to_value(&state).unwrap();
    raw["binding"]["input_revision"] = json!("large-binding".repeat(7000));
    // Preserve checkpoint binding while making the diagnostic role contract oversized.
    raw["last_error"] = json!("bounded failure");
    fs::write(run.join("workflow.json"), serde_json::to_vec(&raw).unwrap()).unwrap();
    let binding = serde_json::from_value(raw["binding"].clone()).unwrap();
    let mut oversized = checkpoint.clone();
    oversized.binding = binding;
    for entry in fs::read_dir(&state.checkpoint_directory).unwrap() {
        let path = entry.unwrap().path();
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(mut record) = serde_json::from_slice::<Value>(&bytes) {
                if record.get("checkpoint").is_some() {
                    record["checkpoint"] = serde_json::to_value(&oversized).unwrap();
                    fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
                }
            }
        }
    }
    let revision = get()["revision"].clone();
    session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"rejected","text":"当前问题"})).unwrap();
    let rejected = wait();
    assert!(rejected["messages"][0]["error"].as_str().unwrap().contains("精简后的角色合同"), "{rejected}");
}

#[test]
fn referee_environment_advice_validates_options_without_changing_the_business_checkpoint() {
    for invalid in [false,true] {
        let (fixture, _, mut input) = setup();
        input["agent"]["max_agent_calls"] = json!(1);
        if invalid { input["agent"]["requirement"] = json!("invalid-recovery-options"); }
        let data = fixture.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
        let id = task["id"].as_str().unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        session.task_operation(id, "budget", json!({"max_agent_calls":20})).unwrap();
        let run = data.join("native-runs").join(id);
        let before = agent_workflow::read(&run).unwrap();
        let checkpoint = fs::read(before.checkpoint_directory.join("state.json")).unwrap();
        session.task_operation(id, "monitor-diagnosis", json!({"action":"analyze"})).unwrap();
        let mut result = Value::Null;
        for _ in 0..200 {
            result = session.task_operation(id, "monitor-diagnosis", json!({})).unwrap();
            if result["status"] != "analyzing" { break; }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(result["status"], if invalid {"failed"} else {"ready"}, "{result}");
        if invalid { assert!(result["error"].as_str().unwrap().contains("结构化恢复选项")); }
        else { assert_eq!(result["recovery_options"]["options"][0]["action"], "open_execution_settings"); }
        assert_eq!(agent_workflow::read(&run).unwrap().calls, before.calls);
        assert_eq!(fs::read(before.checkpoint_directory.join("state.json")).unwrap(), checkpoint);
    }
}

#[test]
fn recovery_menu_rejects_a_stale_wait_then_resumes_the_bound_wait() {
    let (_fixture, _, data, session, id) = begin_native_wait("wait-review-source");
    let status = session.task_operation(&id, "recovery-status", json!({})).unwrap();
    let run = data.join("native-runs").join(&id);
    assert!(session.task_operation(&id, "resume-wait", json!({"recovery_revision":"old"})).unwrap_err().contains("等待条件已变化"));
    session.task_operation(&id, "resume-wait", json!({"recovery_revision":status["revision"]})).unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_ne!(open_run(&state.checkpoint_directory, &state.binding).unwrap().phase, RunPhase::Waiting);
}

#[test]
fn task_chat_routes_requirements_and_uses_per_message_models() {
    let (fixture, _project, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.control_task(id, "stop").unwrap();
    let run = data.join("native-runs").join(id);
    let before = agent_workflow::read(&run).unwrap();
    let revision = session.task_operation(id, "task-chat", json!({})).unwrap()["revision"].clone();
    let request = json!({"action":"send","revision":revision,"id":"route-input","text":"route-new-requirement","execution_options":{"model":"chat-selected","reasoning_effort":"high"}});
    session.task_operation(id, "task-chat", request.clone()).unwrap();
    let mut view = Value::Null;
    for _ in 0..400 {
        view = session.task_operation(id, "task-chat", json!({})).unwrap();
        if view["busy"] == false && !agent_workflow::pending_inputs(&run).unwrap().as_array().unwrap().is_empty() { break; }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(view["messages"][0]["status"], "ready", "{view}");
    assert!(view["messages"][0]["steps"].to_string().contains("review-input"));
    let after = agent_workflow::read(&run).unwrap();
    assert_eq!(agent_workflow::pending_inputs(&run).unwrap().as_array().unwrap().len(), 1);
    assert_eq!(after.config.reviewer.model, before.config.reviewer.model);
    assert_eq!(after.config.reviewer.reasoning_effort, before.config.reviewer.reasoning_effort);
    assert_eq!(after.calls, before.calls);
    session.task_operation(id, "task-chat", request.clone()).unwrap();
    let mut changed = request.clone(); changed["execution_options"]["model"] = json!("other");
    assert!(session.task_operation(id, "task-chat", changed).is_err());
    for (index, options) in [json!([]),json!({"model":4}),json!({"model":"bad\nmodel"}),json!({"reasoning_effort":"invalid"}),json!({"permissions":"none"})].into_iter().enumerate() {
        let mut invalid = request.clone(); invalid["id"] = json!(format!("invalid-{index}")); invalid["execution_options"] = options;
        assert!(session.task_operation(id, "task-chat", invalid).is_err());
    }
    assert!(session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"long-model","text":"hi","execution_options":{"model":"m".repeat(257)}})).is_err());
    let command = session.create_task(serde_json::from_value(json!({"name":"command","modules":[{"name":"noop","program":"/bin/true","cwd":fixture.0}]})).unwrap()).unwrap();
    assert!(session.task_operation(command["id"].as_str().unwrap(), "task-chat", json!({})).is_err());
    let workflow_path = run.join("workflow.json");
    fs::rename(&workflow_path, run.join("workflow-saved.json")).unwrap();
    assert!(session.task_operation(id, "task-chat", json!({})).unwrap()["read_only"] == true);
    assert!(session.task_operation(id, "task-chat", json!({"action":"send"})).is_err());
    fs::rename(run.join("workflow-saved.json"), &workflow_path).unwrap();
    // A running checkpoint permits snapshot analysis and requirement intake.
    let mut persisted: Value = serde_json::from_slice(&fs::read(run.join("workflow.json")).unwrap()).unwrap();
    persisted["active_since"] = json!(1);
    fs::write(run.join("workflow.json"), serde_json::to_vec(&persisted).unwrap()).unwrap();
    let revision = session.task_operation(id, "task-chat", json!({})).unwrap()["revision"].clone();
    session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"running-route","text":"route-new-requirement","execution_options":{"model":"chat-selected","reasoning_effort":"high"}})).unwrap();
    for _ in 0..400 {
        view = session.task_operation(id, "task-chat", json!({})).unwrap();
        if view["busy"] == false && agent_workflow::pending_inputs(&run).unwrap().as_array().unwrap().len() == 2 { break; }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(agent_workflow::pending_inputs(&run).unwrap().as_array().unwrap().len(), 2, "{view}");
    let messages = view["messages"].as_array().unwrap();
    let message = messages.iter().find(|row| row["id"] == "running-route").unwrap();
    assert_eq!(message["status"], "ready");
    let saved: Value = serde_json::from_slice(&fs::read(Path::new(message["logs"].as_str().unwrap()).join("request.json")).unwrap()).unwrap();
    assert_eq!(saved["execution_mode"], "analyze");
}

#[test]
fn chat_reports_stdout_provider_failure_and_accepts_pending_messages() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.control_task(id, "stop").unwrap();
    let revision = session.task_operation(id, "task-chat", json!({})).unwrap()["revision"].clone();
    let send = |key: &str, text: &str| session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":key,"text":text}));
    send("error", "simulate-503").unwrap();
    let wait = || {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            let view = session.task_operation(id, "task-chat", json!({})).unwrap();
            if view["busy"] == false { break view; }
            assert!(std::time::Instant::now() < until, "{view}");
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    };
    let failed = wait();
    let error = failed["messages"][0]["error"].as_str().unwrap();
    assert!(error.contains("503 Service Unavailable"), "{error}");
    assert!(error.contains("synthetic-request-503"), "{error}");
    assert!(!error.contains("None"), "{error}");
    let message_logs = PathBuf::from(failed["messages"][0]["logs"].as_str().unwrap());
    let attempt = fs::read_dir(message_logs).unwrap().filter_map(Result::ok).map(|entry|entry.path()).find(|path|path.join("turns/000001/execution.json").is_file()).unwrap();
    let execution: Value = serde_json::from_slice(&fs::read(attempt.join("turns/000001/execution.json")).unwrap()).unwrap();
    assert!(execution["error"].as_str().unwrap().contains("synthetic-request-503"), "{execution}");

    send("slow", "slow-analysis").unwrap();
    let queued = send("next", "后续问题").unwrap();
    assert_eq!(queued["messages"][2]["status"], "queued");
    assert!(send("next", "后续问题").is_ok());
    assert!(send("next", "冲突内容").is_err());
    let completed = wait();
    assert_eq!(completed["messages"][1]["status"], "ready", "{completed}");
    assert_eq!(completed["messages"][2]["status"], "ready", "{completed}");
    let history_session = completed["session"].clone();
    let original_path = PathBuf::from(completed["messages"][0]["logs"].as_str().unwrap()).join("request.json");
    let original_bytes = fs::read(&original_path).unwrap();
    let run = data.join("native-runs").join(id);
    for step in 0..2 {
        let mut state = agent_workflow::read(&run).unwrap();
        state.last_error = format!("新轮次故障 {step}");
        fs::write(run.join("workflow.json"),serde_json::to_vec(&state).unwrap()).unwrap();
        let history = session.task_operation(id,"task-chat",json!({"session":history_session})).unwrap();
        assert_eq!(history["read_only"],true);
        assert_eq!(history["can_continue"],true);
        assert!(session.task_operation(id,"task-chat",json!({"action":"send","session":history_session,"revision":revision,"id":format!("old-{step}"),"text":"过期版本"})).is_err());
        session.task_operation(id,"task-chat",json!({"action":"send","session":history_session,"revision":history["current_revision"],"id":format!("continue-{step}"),"text":"继续当前问题"})).unwrap();
        loop {
            let view=session.task_operation(id,"task-chat",json!({"session":history_session})).unwrap();
            if view["busy"]==false {
                let row=view["messages"].as_array().unwrap().last().unwrap();
                assert_eq!(row["status"],"ready","{view}");
                let request: Value=serde_json::from_slice(&fs::read(Path::new(row["logs"].as_str().unwrap()).join("request.json")).unwrap()).unwrap();
                assert_eq!(request["revision"],history["current_revision"]);
                assert_eq!(request["diagnosis"]["error"],state.last_error);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(fs::read(&original_path).unwrap(),original_bytes);
    }
    let before = agent_workflow::read(&run).unwrap();
    let current = session.task_operation(id,"task-chat",json!({"session":history_session})).unwrap();
    session.task_operation(id,"task-chat",json!({"action":"send","session":history_session,"revision":current["current_revision"],"id":"stale-operation","text":"stale-operations"})).unwrap();
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
    loop {
        let view=session.task_operation(id,"task-chat",json!({"session":history_session})).unwrap();
        if view["messages"].as_array().unwrap().last().unwrap()["status"]=="analyzing" { break; }
        assert!(std::time::Instant::now()<deadline);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(session.start_task(id, |_| {}).is_err());
    let mut changed=before.clone(); changed.last_error="同binding和calls的新故障".into();
    fs::write(run.join("workflow.json"),serde_json::to_vec(&changed).unwrap()).unwrap();
    loop {
        let view=session.task_operation(id,"task-chat",json!({"session":history_session})).unwrap();
        if view["busy"]==false {
            let row=view["messages"].as_array().unwrap().last().unwrap();
            assert_eq!(row["status"],"failed","{view}");
            assert!(row["error"].as_str().unwrap().contains("版本"));
            break;
        }
        assert!(std::time::Instant::now()<deadline);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(agent_workflow::read(&run).unwrap().config.max_agent_calls,before.config.max_agent_calls);


}

#[test]
fn chat_running_marker_keeps_analysis_readonly_and_tasks_independent() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let a = session.create_task(serde_json::from_value(input.clone()).unwrap()).unwrap();
    let b = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let aid = a["id"].as_str().unwrap(); let bid = b["id"].as_str().unwrap();
    for id in [aid,bid] { session.control_task(id,"stop").unwrap(); }
    let run = data.join("native-runs").join(aid);
    let mut state = agent_workflow::read(&run).unwrap();
    state.active_since = Some(1);
    fs::write(run.join("workflow.json"),serde_json::to_vec(&state).unwrap()).unwrap();
    let send = |id: &str,key: &str,text: &str| {
        let revision = session.task_operation(id,"task-chat",json!({})).unwrap()["revision"].clone();
        session.task_operation(id,"task-chat",json!({"action":"send","revision":revision,"id":key,"text":text})).unwrap()
    };
    send(aid,"running","slow-analysis");
    send(bid,"parallel","其他任务独立处理");
    let until=std::time::Instant::now()+std::time::Duration::from_secs(15);
    loop {
        let view=session.task_operation(bid,"task-chat",json!({})).unwrap();
        if view["busy"]==false { assert_eq!(view["messages"][0]["status"],"ready","{view}"); break; }
        assert!(std::time::Instant::now()<until);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let view=session.task_operation(aid,"task-chat",json!({})).unwrap();
    assert_eq!(view["busy"],true,"other task must finish before the slow analysis");
    session.task_operation(aid,"task-chat",json!({"action":"cancel"})).unwrap();
    while session.task_operation(aid,"task-chat",json!({})).unwrap()["busy"]==true {
        assert!(std::time::Instant::now()<until);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let logs=PathBuf::from(view["messages"][0]["logs"].as_str().unwrap());
    let request:Value=serde_json::from_slice(&fs::read(logs.join("request.json")).unwrap()).unwrap();
    assert_eq!(request["execution_mode"],"analyze");
    assert_eq!(agent_workflow::read(&run).unwrap().binding,state.binding);
}

#[test]
fn chat_restarts_durable_pending_messages_after_reopening() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.control_task(id, "stop").unwrap();
    let view = session.task_operation(id, "task-chat", json!({})).unwrap();
    session.task_operation(id, "task-chat", json!({"action":"send","revision":view["revision"],"id":"original","text":"slow-analysis"})).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let completed = loop {
        let view = session.task_operation(id, "task-chat", json!({})).unwrap();
        if view["busy"] == false { break view; }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    let original = PathBuf::from(completed["messages"][0]["logs"].as_str().unwrap());
    let pending = original.parent().unwrap().join("pending");
    let mut request: Value = serde_json::from_slice(&fs::read(original.join("request.json")).unwrap()).unwrap();
    request["id"] = json!("pending");
    request["sequence"] = json!(2);
    fs::create_dir(&pending).unwrap();
    fs::write(pending.join("request.json"), serde_json::to_vec(&request).unwrap()).unwrap();
    fs::write(pending.join("status.json"), br#"{"status":"queued"}"#).unwrap();
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    let resumed = reopened.task_operation(id, "task-chat", json!({"session":completed["session"]})).unwrap();
    assert_eq!(resumed["busy"], true);
    loop {
        let view = reopened.task_operation(id, "task-chat", json!({"session":completed["session"]})).unwrap();
        if view["busy"] == false {
            assert_eq!(view["messages"][1]["status"], "ready", "{view}");
            assert_eq!(view["messages"].as_array().unwrap().len(), 2);
            assert_eq!(view["messages"][0], completed["messages"][0]);
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

#[test]
fn chat_retains_operation_error_when_status_storage_becomes_unreadable() {
    let (fixture, _, input) = setup();
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(input).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session.control_task(id, "stop").unwrap();
    let revision = session.task_operation(id, "task-chat", json!({})).unwrap()["revision"].clone();
    session.task_operation(id, "task-chat", json!({"action":"send","revision":revision,"id":"broken-storage","text":"slow-analysis"})).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let directory = loop {
        let view = session.task_operation(id, "task-chat", json!({})).unwrap();
        if view["messages"][0]["status"] == "analyzing" { break PathBuf::from(view["messages"][0]["logs"].as_str().unwrap()); }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    fs::remove_file(directory.join("status.json")).unwrap();
    fs::create_dir(directory.join("status.json")).unwrap();
    while !data.join("native-runs").join(id).join("chat-queue-error.json").is_file() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let error: Value = serde_json::from_slice(&fs::read(directory.join("task-operation-error.json")).unwrap()).unwrap();
    assert!(!error["error"].as_str().unwrap().is_empty());
    assert!(directory.join("request.json").is_file());
    assert!(session.task_operation(id, "task-chat", json!({})).is_err());
}
