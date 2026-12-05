#![cfg(target_os = "linux")]

use auto_monitor_core::{
    agent_workflow,
    console_session::{CreateTask, Session},
    run_checkpoint::{open_run, RunPhase},
};
use serde_json::{json, Value};
use std::{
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
    let input = json!({"name":"完整原生开发闭环","agent":{"requirement":"实现 app.txt 内容 delivered 并实测后发布","cwd":project,"worker":role,"reviewer":role,"referee":role,"max_agent_calls":30,"auto_merge":true}});
    (Fixture(root.clone()), project, input)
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
    let context: Value = serde_json::from_slice(&fs::read(&args[args.len() - 2]).unwrap()).unwrap();
    let report_path = Path::new(args.last().unwrap());
    let root = Path::new(context["workspace"].as_str().unwrap());
    let mut report = context["report_template"].clone();
    let needs_revision = context["requirement"]
        .as_str()
        .unwrap()
        .contains("review-revision-once");
    let has_feedback = context["receipts"]["/review/BUILD"]["action"] == "revise";
    let missing_proof = context["requirement"]
        .as_str()
        .unwrap()
        .contains("publication-proof-once")
        && context["task"]["id"] == "BUILD"
        && !has_feedback;
    let expected = if needs_revision && (has_feedback || context["task"]["id"] == "VERIFY") {
        "delivered-v2"
    } else {
        "delivered"
    };
    if context["repair_only"] == true {
        assert_eq!(
            fs::read_to_string(root.join("app.txt")).unwrap(),
            "delivered"
        );
        report = context["invalid_report"].clone();
        report["version"] = json!(1);
        fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
        return;
    }
    match context["stage"].as_str().unwrap() {
        "plan" => {
            report["plan"] = json!([contract("BUILD", false), contract("VERIFY", true)]);
        }
        "coverage" => {
            report["action"] = json!("accept");
        }
        "execute" | "merge_execute" => {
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
            if context["task"]["id"] == "BUILD" && context["task"]["kind"] != "verification" {
                fs::write(root.join("app.txt"), expected).unwrap();
            }
            if context["stage"] == "merge_execute" {
                assert!(fs::write(root.join("must-stay-readonly"), "invalid").is_err());
            }
            assert_eq!(fs::read_to_string(root.join("app.txt")).unwrap(), expected);
            let log = report_path.parent().unwrap().join("observed.log");
            fs::write(&log, "assert app.txt == delivered: passed\n").unwrap();
            report["execution_results"] = json!([{"check_id":"actual-content","command":"role_child content assertion","status":"passed","exit_code":0,"stdout":log,"stderr":"","artifacts":[log]}]);
            report["evidence"] = json!([log]);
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
            println!("native-worker-evidence-saved");
        }
        "review" | "merge_review" => {
            assert_eq!(fs::read_to_string(root.join("app.txt")).unwrap(), expected);
            let task = context["task"]["id"].as_str().unwrap();
            let receipt = &context["receipts"][task];
            assert_eq!(receipt["execution_results"][0]["status"], "passed");
            let log = receipt["execution_results"][0]["stdout"].as_str().unwrap();
            if !missing_proof {
                assert!(fs::read_to_string(log).unwrap().contains("passed"));
            }
            assert!(fs::write(root.join("reviewer-must-not-write"), "invalid").is_err());
            report["evidence"] = json!([log]);
            if needs_revision && context["task"]["id"] == "BUILD" && !has_feedback {
                report["action"] = json!("revise");
                report["requests"] = json!(["将 app.txt 实际结果修正为 delivered-v2，并重新验证"]);
            }
            if missing_proof
                && context["receipts"]["/publication/check-gate"]["status"] == "not_ready"
            {
                report["action"] = json!("revise");
                report["requests"] = json!(["补交真实检查的原始日志，再申请合并"]);
            }
        }
        "recover" => {
            report["action"] = json!("retry_worker");
            report["requests"] = json!(["修复本轮临时执行失败，沿原派单继续"]);
        }
        stage => panic!("unexpected stage {stage}"),
    }
    if context["requirement"]
        .as_str()
        .unwrap()
        .contains("malformed-report")
        && context["stage"] == "execute"
        && context["task"]["id"] == "BUILD"
    {
        report["version"] = json!(0);
    }
    fs::write(report_path, serde_json::to_vec(&report).unwrap()).unwrap();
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
        "master"
    );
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
        checkpoint.receipts["/publication/check-gate"]["artifacts_intact"],
        false
    );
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
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 9);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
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
    input["agent"]["requirement"] = json!("role-failure-once 后完成原派单");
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
    let context: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("turns/000004/context.json")).unwrap())
            .unwrap();
    assert_eq!(context["stage"], "recover");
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
    assert_eq!(state.calls, 7);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered"
    );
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
        session.task_operation(id, "cleanup", json!({})).unwrap()["already_removed"],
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
