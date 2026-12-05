use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use auto_monitor_core::recovery::{admit_retry, RetryAdmission, RetryStatus};
use serde_json::{json, Value};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const LEGACY_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct Run(PathBuf);

impl Run {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "auto-monitor-s15-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn journal(&self) -> PathBuf {
        self.0.join("adaptive-recovery.json")
    }

    fn attempt(&self, tree: &str, failure: &str, status: RetryStatus, used: usize) {
        assert_eq!(
            admit_retry(&self.0, tree, failure).unwrap(),
            RetryAdmission { status, used }
        );
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn same_tree_has_three_distinct_retries_across_process_restart() {
    use RetryStatus::*;
    let run = Run::new();
    run.attempt("tree-a", "failure α", Admitted, 1);
    let initial = fs::read(run.journal()).unwrap();

    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "reopened_budget_fixture"])
        .env("S15_REOPEN_RUN", &run.0)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(fs::read(run.0.join("after-duplicate")).unwrap(), initial);

    let saved = fs::read(run.journal()).unwrap();
    let record: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(
        record,
        json!({"version":1,"episodes":[
            {"key":"tree-a","reasons":["failure α","failure β","failure γ"],"status":"repairing"}
        ]})
    );
    run.attempt("tree-a", "failure δ", Exhausted, 3);
    run.attempt("tree-a", "failure α", DuplicateFailure, 3);
    assert_eq!(fs::read(run.journal()).unwrap(), saved);
    run.attempt("tree-b", "failure α", Admitted, 1);
    run.attempt("tree-a", "failure δ", Exhausted, 3);
}

#[test]
#[ignore = "launched by same_tree_has_three_distinct_retries_across_process_restart"]
fn reopened_budget_fixture() {
    use RetryStatus::*;
    let path = PathBuf::from(std::env::var_os("S15_REOPEN_RUN").unwrap());
    assert_eq!(
        admit_retry(&path, "tree-a", "failure α").unwrap(),
        RetryAdmission {
            status: DuplicateFailure,
            used: 1
        }
    );
    fs::copy(
        path.join("adaptive-recovery.json"),
        path.join("after-duplicate"),
    )
    .unwrap();
    assert_eq!(
        admit_retry(&path, "tree-a", "failure β").unwrap(),
        RetryAdmission {
            status: Admitted,
            used: 2
        }
    );
    assert_eq!(
        admit_retry(&path, "tree-a", "failure γ").unwrap(),
        RetryAdmission {
            status: Admitted,
            used: 3
        }
    );
}

#[test]
fn legacy_four_charge_episode_stays_exhausted() {
    let run = Run::new();
    let legacy = json!({"version":1,"episodes":[
        {"key":LEGACY_KEY,"reasons":["one","two","three","four"],"status":"recovered"}
    ]});
    let bytes = serde_json::to_vec_pretty(&legacy).unwrap();
    fs::write(run.journal(), &bytes).unwrap();
    run.attempt(LEGACY_KEY, "new", RetryStatus::Exhausted, 4);
    assert_eq!(fs::read(run.journal()).unwrap(), bytes);
    run.attempt("new-tree", "one", RetryStatus::Admitted, 1);
    let saved: Value = serde_json::from_slice(&fs::read(run.journal()).unwrap()).unwrap();
    assert_eq!(saved["episodes"][0], legacy["episodes"][0]);
}

#[test]
fn corrupt_journal_denies_admission_and_preserves_bytes() {
    let run = Run::new();
    for original in [
        b"{".as_slice(),
        br#"{"version":2,"episodes":[]}"#,
        br#"{"version":1,"episodes":[{"key":"tree","reasons":[],"status":"bad"}]}"#,
        br#"{"version":1,"episodes":[{"key":"tree","reasons":["a"],"reasons":[],"status":"repairing"}]}"#,
    ] {
        fs::write(run.journal(), original).unwrap();
        assert_eq!(
            admit_retry(&run.0, "tree", "failed").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(run.journal()).unwrap(), original);
    }
}

#[test]
fn concurrent_calls_charge_at_most_three() {
    let run = Run::new();
    let path: &Path = &run.0;
    let start = std::sync::Barrier::new(7);
    let results = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..7)
            .map(|index| {
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    admit_retry(path, "tree", &format!("failure {index}")).unwrap()
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect::<Vec<_>>()
    });
    let mut admitted: Vec<_> = results
        .iter()
        .filter(|r| r.status == RetryStatus::Admitted)
        .map(|r| r.used)
        .collect();
    admitted.sort_unstable();
    assert_eq!(admitted, [1, 2, 3]);
    assert_eq!(
        results
            .iter()
            .filter(|r| **r
                == RetryAdmission {
                    status: RetryStatus::Exhausted,
                    used: 3
                })
            .count(),
        4
    );
}
