use auto_monitor_core::run_checkpoint::{
    create_run, open_run, save_routing, save_run, CheckpointError, RunBinding, RunCheckpoint,
    RunPhase, CHECKPOINT_FILE, ROUTING_FILE,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQUENCE: AtomicUsize = AtomicUsize::new(0);

struct RunDir(PathBuf);

impl RunDir {
    fn new() -> Self {
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("run-checkpoint-{}-{sequence}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn review_checkpoint() -> RunCheckpoint {
    serde_json::from_value(json!({
        "binding": {"run_id": "run-A", "candidate_id": "candidate-1", "input_revision": "input-1"},
        "phase": "review",
        "tasks": [
            {"id": "FIRST", "depends_on": [], "objective": "检查文件"},
            {"id": "SECOND", "depends_on": ["FIRST"], "objective": "读取结果"}
        ],
        "accepted": [],
        "budget": {
            "authorized": {"seconds": 89.75, "calls": 8},
            "used": {"seconds": 19.5, "calls": 2}
        },
        "receipts": {"FIRST": {"exit_code": 7, "status": "failed", "stdout": "first.raw", "stderr": "中文\n"}}
    }))
    .unwrap()
}

fn first_accepted(previous: &RunCheckpoint) -> RunCheckpoint {
    let mut next = previous.clone();
    next.phase = RunPhase::Execute;
    next.accepted.push("FIRST".into());
    next
}

fn disk(directory: &Path, file: &str) -> Value {
    serde_json::from_slice(&fs::read(directory.join(file)).unwrap()).unwrap()
}

#[test]
fn durable_route_ahead_of_checkpoint_recovers_acceptance_without_duplicate() {
    let dir = RunDir::new();
    let previous = review_checkpoint();
    create_run(&dir.0, &previous).unwrap();
    let original_state = fs::read(dir.0.join(CHECKPOINT_FILE)).unwrap();
    let state = disk(&dir.0, CHECKPOINT_FILE);
    assert_eq!(state["checkpoint"]["phase"], "review");
    assert_eq!(state["checkpoint"]["accepted"], json!([]));
    assert_eq!(
        open_run(&dir.0, &previous.binding)
            .unwrap()
            .next_pending()
            .unwrap()
            .id,
        "FIRST"
    );

    let accepted = first_accepted(&previous);
    // Deliberately stop after the production journal write, before checkpoint replacement.
    save_routing(&dir.0, &accepted).unwrap();
    let route = fs::read(dir.0.join(ROUTING_FILE)).unwrap();
    let journal = disk(&dir.0, ROUTING_FILE);
    assert_eq!(journal["generation"], 1);
    assert_eq!(journal["checkpoint"]["accepted"], json!(["FIRST"]));
    assert_eq!(journal["checkpoint"]["phase"], "execute");
    drop(accepted);

    for _ in 0..2 {
        let recovered = open_run(&dir.0, &previous.binding).unwrap();
        assert_eq!(recovered.phase, RunPhase::Execute);
        assert_eq!(recovered.accepted, ["FIRST"]);
        assert_eq!(recovered.next_pending().unwrap().id, "SECOND");
        assert_eq!(recovered.next_pending().unwrap().depends_on, ["FIRST"]);
        assert_eq!(recovered.tasks[0].contract["objective"], "检查文件");
        assert_eq!(
            json!(recovered.budget),
            json!({
                "authorized": {"seconds": 89.75, "calls": 8}, "used": {"seconds": 19.5, "calls": 2}
            })
        );
        assert_eq!(
            json!(recovered.receipts),
            json!({
                "FIRST": {"exit_code": 7, "status": "failed", "stdout": "first.raw", "stderr": "中文\n"}
            })
        );
        assert_eq!(
            fs::read(dir.0.join(CHECKPOINT_FILE)).unwrap(),
            original_state
        );
        assert_eq!(fs::read(dir.0.join(ROUTING_FILE)).unwrap(), route);
    }

    let mut recovered = open_run(&dir.0, &previous.binding).unwrap();
    save_run(&dir.0, &recovered).unwrap();
    assert_eq!(disk(&dir.0, CHECKPOINT_FILE), journal);
    recovered.accepted.push("SECOND".into());
    recovered.phase = RunPhase::Done;
    recovered.budget.used.insert("calls".into(), json!(3));
    recovered
        .receipts
        .insert("SECOND".into(), json!({"exit_code": 0}));
    save_run(&dir.0, &recovered).unwrap();
    let done = open_run(&dir.0, &previous.binding).unwrap();
    assert_eq!(done, recovered);
    assert_eq!(done.accepted, ["FIRST", "SECOND"]);
    assert!(done.next_pending().is_none());
    assert_eq!(disk(&dir.0, CHECKPOINT_FILE), disk(&dir.0, ROUTING_FILE));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn wrong_binding_rejects_checkpoint_and_foreign_journal_without_writing() {
    let dir = RunDir::new();
    let previous = review_checkpoint();
    create_run(&dir.0, &previous).unwrap();
    save_routing(&dir.0, &first_accepted(&previous)).unwrap();
    let original = fs::read(dir.0.join(CHECKPOINT_FILE)).unwrap();
    let route = fs::read(dir.0.join(ROUTING_FILE)).unwrap();
    for (expected, name) in [
        (
            RunBinding {
                run_id: "other-run".into(),
                ..previous.binding.clone()
            },
            "run_id",
        ),
        (
            RunBinding {
                candidate_id: "other-candidate".into(),
                ..previous.binding.clone()
            },
            "candidate_id",
        ),
        (
            RunBinding {
                input_revision: "other-input".into(),
                ..previous.binding.clone()
            },
            "input_revision",
        ),
    ] {
        assert!(matches!(
            open_run(&dir.0, &expected),
            Err(CheckpointError::BindingMismatch { path, field })
                if path == dir.0.join(CHECKPOINT_FILE) && field == name
        ));
        assert_eq!(fs::read(dir.0.join(CHECKPOINT_FILE)).unwrap(), original);
        assert_eq!(fs::read(dir.0.join(ROUTING_FILE)).unwrap(), route);
    }

    let mut foreign = disk(&dir.0, ROUTING_FILE);
    foreign["checkpoint"]["binding"]["candidate_id"] = json!("foreign-candidate");
    let foreign = serde_json::to_vec(&foreign).unwrap();
    fs::write(dir.0.join(ROUTING_FILE), &foreign).unwrap();
    assert!(matches!(
        open_run(&dir.0, &previous.binding),
        Err(CheckpointError::BindingMismatch { path, field: "candidate_id" })
            if path == dir.0.join(ROUTING_FILE)
    ));
    assert_eq!(fs::read(dir.0.join(CHECKPOINT_FILE)).unwrap(), original);
    assert_eq!(fs::read(dir.0.join(ROUTING_FILE)).unwrap(), foreign);
}

#[test]
fn corrupt_files_are_neither_repaired_nor_hidden_by_the_other_record() {
    for file in [CHECKPOINT_FILE, ROUTING_FILE] {
        let dir = RunDir::new();
        let previous = review_checkpoint();
        create_run(&dir.0, &previous).unwrap();
        save_routing(&dir.0, &first_accepted(&previous)).unwrap();
        let broken_path = dir.0.join(file);
        let other_path = dir.0.join(if file == CHECKPOINT_FILE {
            ROUTING_FILE
        } else {
            CHECKPOINT_FILE
        });
        let other = fs::read(&other_path).unwrap();
        let broken = b"{\"version\":1,\"checkpoint\":";
        fs::write(&broken_path, broken).unwrap();
        assert!(matches!(
            open_run(&dir.0, &previous.binding),
            Err(CheckpointError::Json { path, .. }) if path == broken_path
        ));
        assert!(save_run(&dir.0, &previous).is_err());
        assert_eq!(fs::read(&broken_path).unwrap(), broken);
        assert_eq!(fs::read(&other_path).unwrap(), other);
    }
}

#[test]
fn semantic_corruption_and_stale_writes_do_not_discard_acceptances() {
    let dir = RunDir::new();
    let previous = review_checkpoint();
    create_run(&dir.0, &previous).unwrap();
    let accepted = first_accepted(&previous);
    save_run(&dir.0, &accepted).unwrap();
    let original = fs::read(dir.0.join(CHECKPOINT_FILE)).unwrap();
    let route_path = dir.0.join(ROUTING_FILE);
    let route = fs::read(&route_path).unwrap();
    assert!(matches!(
        save_run(&dir.0, &previous),
        Err(CheckpointError::Invalid { .. })
    ));
    assert!(create_run(&dir.0, &previous).is_err());
    assert_eq!(fs::read(&route_path).unwrap(), route);
    assert_eq!(open_run(&dir.0, &previous.binding).unwrap(), accepted);

    let mut conflicting = disk(&dir.0, ROUTING_FILE);
    conflicting["checkpoint"]["phase"] = json!("review");
    let conflict_bytes = serde_json::to_vec(&conflicting).unwrap();
    fs::write(&route_path, &conflict_bytes).unwrap();
    assert!(matches!(
        open_run(&dir.0, &previous.binding),
        Err(CheckpointError::Invalid { .. })
    ));
    assert_eq!(fs::read(&route_path).unwrap(), conflict_bytes);

    conflicting["generation"] = json!(2);
    conflicting["checkpoint"]["accepted"] = json!(["FIRST", "FIRST"]);
    let duplicate_bytes = serde_json::to_vec(&conflicting).unwrap();
    fs::write(&route_path, &duplicate_bytes).unwrap();
    assert!(matches!(
        open_run(&dir.0, &previous.binding),
        Err(CheckpointError::Invalid { .. })
    ));
    assert_eq!(fs::read(&route_path).unwrap(), duplicate_bytes);
    assert_eq!(fs::read(dir.0.join(CHECKPOINT_FILE)).unwrap(), original);
}
