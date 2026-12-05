use auto_monitor_core::planning::{order_plan, remember_draft, restore_draft};
use auto_monitor_core::protocol::{parse_report, ExpectedBindings, ProtocolReport, ProtocolStage};
use auto_monitor_core::run_checkpoint::{create_run, open_run, RunCheckpoint, RunPhase};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQUENCE: AtomicUsize = AtomicUsize::new(0);

struct RunDirectory(PathBuf);

impl RunDirectory {
    fn new() -> Self {
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("plan-draft-{}-{sequence}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for RunDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn report(revision: &str, plan: Value) -> Value {
    json!({
        "version": 1, "action": "dispatch", "summary": "可修订草案",
        "task_id": "", "candidate_id": "", "input_revision": revision,
        "wait_condition": "", "requests": [], "blockers": [], "evidence": [],
        "module_ids": [], "modules": [], "retired_task_ids": [],
        "execution_results": [], "issue_resolutions": [], "plan": plan
    })
}

fn parse(report: &Value, revision: &str) -> ProtocolReport {
    parse_report(
        &report.to_string(),
        ProtocolStage::Plan,
        ExpectedBindings {
            task_id: "",
            candidate_id: "",
            input_revision: revision,
        },
    )
    .unwrap()
}

#[test]
fn rejected_forward_dependency_draft_reopens_for_repair_without_authorization() {
    let run = RunDirectory::new();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding": {"run_id": "draft-run", "candidate_id": "", "input_revision": "A"},
        "phase": "plan", "tasks": [], "accepted": [], "receipts": {},
        "budget": {"authorized": {"calls": 5}, "used": {"calls": 1}}
    }))
    .unwrap();
    create_run(&run.0, &checkpoint).unwrap();
    let verify = json!({
        "id": "VERIFY", "depends_on": ["IMPLEMENT"], "objective": "校验原始字节",
        "test_files": ["tests/verify.rs"], "dispatch_requirements": {"workspace": "project_worktree", "tests": []}
    });
    let rejected = report(
        "A",
        json!([
            verify,
            {"id": "IMPLEMENT", "depends_on": ["MISSING"], "objective": "实现"}
        ]),
    );
    let error = order_plan(rejected["plan"].as_array().unwrap(), &Default::default()).unwrap_err();
    assert!(error.to_string().contains("MISSING"));
    assert!(!remember_draft(&run.0, &parse(&rejected, "A"))
        .unwrap()
        .is_approved());

    let reopened = restore_draft(&run.0, "A").unwrap().unwrap();
    assert_eq!(reopened.report(), &rejected);
    assert!(!reopened.is_approved());
    let repaired = json!({"id": "IMPLEMENT", "depends_on": [], "objective": "修订后的实现"});
    let revised = report("A", json!([{"id": "VERIFY"}, repaired]));
    let expanded = remember_draft(&run.0, &parse(&revised, "A")).unwrap();
    let expected = report("A", json!([verify, repaired]));
    assert_eq!(expanded.report(), &expected);
    assert_eq!(
        restore_draft(&run.0, "A").unwrap().unwrap().report(),
        &expected
    );
    assert!(!expanded.is_approved());
    let resumed = open_run(&run.0, &checkpoint.binding).unwrap();
    assert_eq!(resumed, checkpoint);
    assert_eq!(resumed.phase, RunPhase::Plan);
    assert!(resumed.next_pending().is_none());
}

#[test]
fn new_input_cannot_expand_an_old_reference() {
    let run = RunDirectory::new();
    assert!(restore_draft(&run.0, "A").unwrap().is_none());
    let old = report(
        "A",
        json!([{"id": "VERIFY", "depends_on": [], "objective": "旧合同"}]),
    );
    remember_draft(&run.0, &parse(&old, "A")).unwrap();
    assert!(restore_draft(&run.0, "B").unwrap().is_none());
    assert_eq!(restore_draft(&run.0, "A").unwrap().unwrap().report(), &old);

    let new = report("B", json!([{"id": "VERIFY"}]));
    let unresolved = remember_draft(&run.0, &parse(&new, "B")).unwrap();
    assert_eq!(unresolved.report(), &new);
    assert!(!unresolved.is_approved());
    assert_eq!(restore_draft(&run.0, "B").unwrap().unwrap().report(), &new);
    assert!(restore_draft(&run.0, "A").unwrap().is_none());
}

#[test]
fn damaged_draft_is_reported_and_preserved() {
    let run = RunDirectory::new();
    let original = report("A", json!([{"id": "VERIFY", "depends_on": []}]));
    remember_draft(&run.0, &parse(&original, "A")).unwrap();
    let file = fs::read_dir(&run.0)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let damaged = b"{\"input_revision\":\"A\",\"plan\":[";
    fs::write(&file, damaged).unwrap();
    assert!(restore_draft(&run.0, "A").is_err());
    assert!(remember_draft(&run.0, &parse(&original, "A")).is_err());
    assert_eq!(fs::read(&file).unwrap(), damaged);
}
