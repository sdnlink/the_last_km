use std::{env, fs, io::Write, path::Path, process::Command};

use auto_monitor_core::{
    protocol::ProtocolError,
    run_checkpoint::{
        create_run, open_run, RunBinding, RunBudget, RunCheckpoint, RunPhase, RunTask,
    },
    supervisor::{
        route_report, route_revision, ReportRole, ReportRoute, RouteError, WorkerRevision,
    },
};
use serde_json::{json, Value};

fn report(action: &str) -> Value {
    json!({
        "version": 1, "action": action, "summary": "Local role fixture",
        "task_id": "FIRST", "candidate_id": "candidate-A", "input_revision": "revision-A",
        "wait_condition": "", "requests": [], "evidence": [], "blockers": [],
        "module_ids": [], "retired_task_ids": [], "plan": [], "modules": [],
        "execution_results": [], "issue_resolutions": []
    })
}

#[test]
#[ignore = "explicitly launched by the local Worker fixture"]
fn worker_child() {
    let directory = env::var_os("S07_FIXTURE_DIRECTORY").unwrap();
    let directory = Path::new(&directory);
    let mode = env::var("S07_FIXTURE_MODE").unwrap();
    let mut calls = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(directory.join("worker-calls.txt"))
        .unwrap();
    writeln!(calls, "{mode}").unwrap();
    if mode == "resume" {
        fs::write(directory.join("raw.txt"), b"rows=256 mode=bloom").unwrap();
    }
}

struct LocalWorker<'a> {
    directory: &'a Path,
}

impl LocalWorker<'_> {
    fn submit(&self, revision: Option<&WorkerRevision>) -> Value {
        let mode = if let Some(revision) = revision {
            assert_eq!(revision.binding.run_id, "local-run");
            assert_eq!(revision.task_id, "FIRST");
            assert_eq!(revision.binding.candidate_id, "candidate-A");
            assert_eq!(revision.binding.input_revision, "revision-A");
            assert_eq!(
                revision.requests,
                [
                    " 准备测试目录 ",
                    "修复配置",
                    "补采 rows=256 mode=bloom 原件"
                ]
            );
            assert_eq!(revision.previous_submission, report("submit"));
            "resume"
        } else {
            "initial"
        };
        let executable = env::current_exe().unwrap();
        let args = ["--ignored", "--exact", "worker_child"];
        let output = Command::new(&executable)
            .args(args)
            .env("S07_FIXTURE_DIRECTORY", self.directory)
            .env("S07_FIXTURE_MODE", mode)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let mut submission = report("submit");
        if revision.is_some() {
            let evidence = self.directory.join("raw.txt");
            fs::write(self.directory.join("worker.stdout"), output.stdout).unwrap();
            fs::write(self.directory.join("worker.stderr"), output.stderr).unwrap();
            submission["execution_results"] = json!([{
                "check_id": "local-fixture", "command": format!("{executable:?} {}", args.join(" ")),
                "exit_code": output.status.code(), "status": "passed",
                "stdout": self.directory.join("worker.stdout"),
                "stderr": self.directory.join("worker.stderr"),
                "artifacts": [evidence]
            }]);
        }
        submission
    }
}

#[test]
fn revision_returns_to_original_worker_and_reviewer_reads_original_file() {
    let root = env::var_os("S07_OBSERVATION_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let directory = root.join(format!("review-requests-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let binding = RunBinding {
        run_id: "local-run".into(),
        candidate_id: "candidate-A".into(),
        input_revision: "revision-A".into(),
    };
    create_run(
        &directory,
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

    let worker = LocalWorker {
        directory: &directory,
    };
    let original = worker.submit(None);
    let submit = |submission: &Value| {
        let ReportRoute::Review(input) = route_report(
            &directory,
            &binding,
            ReportRole::Worker,
            &submission.to_string(),
        )
        .unwrap() else {
            panic!("Worker submission did not reach Reviewer");
        };
        assert_eq!(input.value(), submission);
        input
    };
    let first_review = submit(&original);
    assert_eq!(first_review.value()["execution_results"], json!([]));
    assert!(!directory.join("raw.txt").exists());
    let mut revise = report("revise");
    revise["requests"] = json!([
        " 准备测试目录 ",
        "修复配置",
        "补采 rows=256 mode=bloom 原件"
    ]);
    let pending = open_run(&directory, &binding).unwrap();
    for field in ["task_id", "candidate_id", "input_revision"] {
        let mut wrong = revise.clone();
        wrong[field] = json!("unbound");
        assert!(matches!(
            route_revision(&directory, &binding, &wrong.to_string()),
            Err(RouteError::Protocol(ProtocolError::BindingMismatch))
        ));
        assert_eq!(open_run(&directory, &binding).unwrap(), pending);
    }
    assert!(matches!(
        route_revision(&directory, &binding, &report("accept").to_string()),
        Err(RouteError::Protocol(ProtocolError::InvalidAction))
    ));
    assert_eq!(open_run(&directory, &binding).unwrap(), pending);
    let revision = route_revision(&directory, &binding, &revise.to_string()).unwrap();
    let resumed = open_run(&directory, &binding).unwrap();
    assert_eq!(resumed.phase, RunPhase::Execute);
    assert_eq!(resumed.receipts["FIRST"], original);
    assert!(resumed.accepted.is_empty());
    assert_eq!(
        fs::read(directory.join("worker-calls.txt")).unwrap(),
        b"initial\n"
    );
    assert!(!directory.join("raw.txt").exists());

    let second_review = submit(&worker.submit(Some(&revision)));
    let received = second_review.value();
    assert_eq!(received["execution_results"][0]["exit_code"], 0);
    let artifact = received["execution_results"][0]["artifacts"][0]
        .as_str()
        .unwrap();
    assert_eq!(Path::new(artifact), directory.join("raw.txt"));
    assert_eq!(fs::read(artifact).unwrap(), b"rows=256 mode=bloom");
    assert_eq!(
        fs::read(directory.join("worker-calls.txt")).unwrap(),
        b"initial\nresume\n"
    );
    assert!(!directory.join("field-handoff.json").exists());

    let ReportRoute::Transition { phase, .. } = route_report(
        &directory,
        &binding,
        ReportRole::Reviewer,
        &report("accept").to_string(),
    )
    .unwrap() else {
        panic!("Reviewer acceptance did not advance");
    };
    assert_eq!(phase, RunPhase::Done);
    assert_eq!(
        open_run(&directory, &binding).unwrap().receipts["FIRST"],
        *received
    );
    if env::var_os("S07_OBSERVATION_DIR").is_none() {
        fs::remove_dir_all(directory).unwrap();
    }
}
