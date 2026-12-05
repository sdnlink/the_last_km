use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use auto_monitor_core::{
    control::CONTROL_FILE,
    run_checkpoint::{
        create_run, open_run, RunBinding, RunBudget, RunCheckpoint, RunPhase, RunTask,
        CHECKPOINT_FILE, ROUTING_FILE,
    },
    supervisor::{advance_role, route_report, ReportRole, ReportRoute, RoleAdvance, RouteError},
};
use serde_json::{json, Value};

struct RunDirectory(PathBuf);

impl RunDirectory {
    fn new() -> Self {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "role-pause-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for RunDirectory {
    fn drop(&mut self) {
        if std::env::var_os("S10_KEEP_FIXTURE").is_none() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn report(action: &str) -> Value {
    json!({
        "version": 1, "action": action, "summary": "角色回执",
        "task_id": "FIRST", "candidate_id": "candidate-A", "input_revision": "revision-A",
        "wait_condition": "", "requests": [], "evidence": [], "blockers": [],
        "module_ids": [], "retired_task_ids": [], "plan": [], "modules": [],
        "execution_results": [], "issue_resolutions": []
    })
}

#[test]
fn reopened_pause_holds_through_corruption_then_resumes_original_reviewer() {
    let directory = RunDirectory::new();
    let path = &directory.0;
    let binding = RunBinding {
        run_id: "pause-fixture".into(),
        candidate_id: "candidate-A".into(),
        input_revision: "revision-A".into(),
    };
    let budget = RunBudget {
        authorized: json!({"agent_calls": 12}).as_object().unwrap().clone(),
        used: json!({"agent_calls": 1}).as_object().unwrap().clone(),
    };
    create_run(
        path,
        &RunCheckpoint {
            binding: binding.clone(),
            phase: RunPhase::Execute,
            tasks: vec![RunTask {
                id: "FIRST".into(),
                depends_on: vec![],
                contract: Default::default(),
            }],
            accepted: vec![],
            budget: budget.clone(),
            receipts: Default::default(),
        },
    )
    .unwrap();

    let worker_calls = path.join("worker-calls");
    let reviewer_calls = path.join("reviewer-calls");
    let worker = || {
        assert!(!worker_calls.exists());
        fs::write(&worker_calls, b"FIRST\n").unwrap();
        let mut input = report("submit");
        input["execution_results"] = json!([
            {"check_id": "fixture", "command": "fixture", "exit_code": 7,
             "status": "failed", "stdout": "原始输出\n", "stderr": "error\n", "artifacts": []}
        ]);
        let raw = format!(" \n{}\r\n", serde_json::to_string_pretty(&input).unwrap());
        fs::write(path.join("worker-report.json"), &raw).unwrap();
        (input, raw)
    };
    let (expected, original) = worker();
    assert!(matches!(
        route_report(path, &binding, ReportRole::Worker, &original).unwrap(),
        ReportRoute::Review(_)
    ));
    assert_eq!(
        open_run(path, &binding).unwrap().receipts["FIRST"],
        expected
    );

    let reviewer = |actual_binding: &RunBinding, task: &str, raw: &str| {
        assert_eq!(actual_binding, &binding);
        assert_eq!(task, "FIRST");
        assert_eq!(raw.as_bytes(), original.as_bytes());
        assert!(!reviewer_calls.exists(), "Reviewer called twice");
        fs::write(&reviewer_calls, b"FIRST\n").unwrap();
        fs::write(path.join("reviewer-input.json"), raw).unwrap();
        Ok(report("accept").to_string())
    };

    let control = path.join(CONTROL_FILE);
    fs::write(
        &control,
        br#"{"action":"pause","metadata":{"key":1,"values":[null,true,-2,0.5,"note",{"key":2}]}}"#,
    )
    .unwrap();
    for _ in 0..2 {
        assert_eq!(
            advance_role(path, &binding, reviewer).unwrap(),
            RoleAdvance::Paused
        );
        let reopened = open_run(path, &binding).unwrap();
        assert_eq!(reopened.phase, RunPhase::Paused);
        assert_eq!(reopened.receipts["FIRST"], expected);
        assert_eq!(reopened.budget, budget);
        assert!(reopened.accepted.is_empty());
        assert!(!reviewer_calls.exists());
    }

    let checkpoint = fs::read(path.join(CHECKPOINT_FILE)).unwrap();
    let journal = fs::read(path.join(ROUTING_FILE)).unwrap();
    for damaged in [
        &b"{"[..],
        &br#"{"action":"pause","action":"continue"}"#[..],
        &br#"{"action":"unknown"}"#[..],
        &vec![b' '; 4097][..],
        &br#"{"action":"continue","metadata":{"key":1,"key":2}}"#[..],
        &br#"{"action":"continue","metadata":[[{"key":1,"\u006bey":2}]]}"#[..],
    ] {
        fs::write(&control, damaged).unwrap();
        assert!(
            matches!(
                advance_role(path, &binding, reviewer),
                Err(RouteError::Control { .. })
            ),
            "accepted malformed control: {:?}",
            String::from_utf8_lossy(damaged)
        );
        assert!(!reviewer_calls.exists());
        assert_eq!(fs::read(&control).unwrap(), damaged);
        assert_eq!(fs::read(path.join(CHECKPOINT_FILE)).unwrap(), checkpoint);
        assert_eq!(fs::read(path.join(ROUTING_FILE)).unwrap(), journal);
        assert_eq!(open_run(path, &binding).unwrap().phase, RunPhase::Paused);
    }

    // The source continue command clears the request by removing the file.
    fs::remove_file(&control).unwrap();
    assert!(matches!(
        advance_role(path, &binding, reviewer).unwrap(),
        RoleAdvance::Reviewed(ReportRoute::Transition {
            phase: RunPhase::Done,
            ..
        })
    ));
    assert_eq!(
        advance_role(path, &binding, reviewer).unwrap(),
        RoleAdvance::Idle(RunPhase::Done)
    );
    let complete = open_run(path, &binding).unwrap();
    assert_eq!(complete.accepted, ["FIRST"]);
    assert_eq!(complete.receipts["FIRST"], expected);
    assert_eq!(complete.budget, budget);
    assert_eq!(fs::read(worker_calls).unwrap(), b"FIRST\n");
    assert_eq!(fs::read(reviewer_calls).unwrap(), b"FIRST\n");
    assert_eq!(
        fs::read(path.join("reviewer-input.json")).unwrap(),
        original.as_bytes()
    );
}
