//! Route a bound Referee decision back to the run coordinator.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::{parse_report, ExpectedBindings, ProtocolError, ProtocolStage};
use crate::run_checkpoint::{open_run, save_run, RunBinding, RunPhase};
use crate::storage::replace_run_file;
use crate::supervisor::{publication_gate, RouteError};

const REFEREE_DECISION: &str = "/recovery/referee";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailedStage {
    Plan,
    Coverage,
    Execute,
    Review,
}

#[derive(Debug, PartialEq)]
pub enum RecoveryTarget {
    Worker { task_id: String },
    Reviewer { task_id: String, submission: Value },
    Planner,
    Wait { condition: String },
}

#[derive(Debug, PartialEq)]
pub struct RecoveryRoute {
    pub binding: RunBinding,
    pub target: RecoveryTarget,
    pub requests: Vec<String>,
}

/// Apply one decision from the Referee channel. The coordinator supplies the
/// original failed stage, serializes this transition with other routes, and
/// delivers the result to the role already assigned to this run.
pub fn route_recovery(
    directory: impl AsRef<Path>,
    binding: &RunBinding,
    failed_stage: FailedStage,
    raw_report: &str,
) -> Result<RecoveryRoute, RouteError> {
    let directory = directory.as_ref();
    publication_gate(directory, binding, &binding.input_revision, &Value::Null)?;
    let mut state = open_run(directory, binding).map_err(RouteError::Checkpoint)?;
    if state.phase != RunPhase::Recover {
        return Err(invalid_recovery(
            "Referee decision requires the recover phase",
        ));
    }

    let task = state.next_pending();
    let task_id = task.map_or("", |task| task.id.as_str());
    let expected = ExpectedBindings {
        task_id,
        candidate_id: &binding.candidate_id,
        input_revision: &binding.input_revision,
    };
    let report =
        parse_report(raw_report, ProtocolStage::Recover, expected).map_err(RouteError::Protocol)?;
    let value = report.value();
    let action = value["action"].as_str().expect("validated action");
    if matches!(action, "retry_worker" | "retry_reviewer") {
        if matches!(failed_stage, FailedStage::Plan | FailedStage::Coverage) {
            return Err(invalid_recovery(
                "planning or coverage recovery requires replan or wait",
            ));
        }
        if task.is_none() || binding.candidate_id.trim().is_empty() {
            return Err(invalid_recovery(
                "no bound assignment to retry; use replan or wait",
            ));
        }
    }

    let (phase, target) = match action {
        "retry_worker" => (
            RunPhase::Execute,
            RecoveryTarget::Worker {
                task_id: task_id.into(),
            },
        ),
        "retry_reviewer" => {
            // route_report advances to Review only after saving a Worker submit.
            // An Execute failure may still have the prior round's receipt.
            if failed_stage != FailedStage::Review {
                return Err(RouteError::NoBoundSubmission);
            }
            let submission = state.receipts.get(task_id).filter(|receipt| {
                receipt["action"] == "submit"
                    && parse_report(&receipt.to_string(), ProtocolStage::Execute, expected).is_ok()
            });
            (
                RunPhase::Review,
                RecoveryTarget::Reviewer {
                    task_id: task_id.into(),
                    submission: submission.ok_or(RouteError::NoBoundSubmission)?.clone(),
                },
            )
        }
        "replan" => (RunPhase::Plan, RecoveryTarget::Planner),
        "wait" => (
            RunPhase::Waiting,
            RecoveryTarget::Wait {
                condition: value["wait_condition"]
                    .as_str()
                    .expect("validated condition")
                    .into(),
            },
        ),
        _ => return Err(invalid_recovery("human escalation is handled by the task controller")),
    };
    let requests = serde_json::from_value(value["requests"].clone()).expect("validated requests");
    if action == "wait" {
        state.receipts.insert(
            "/recovery/wait-source".into(),
            serde_json::json!({"phase":"recover","report":value}),
        );
    }
    if action == "replan" {
        crate::agent_workflow::phase_progress::begin_replan(&mut state);
    }
    if action != "wait" {
        crate::agent_workflow::managed_limits::record_ruling(&mut state, action == "replan")
            .map_err(|error| invalid_recovery(&error))?;
    }
    state.phase = phase;
    state
        .receipts
        .insert(REFEREE_DECISION.into(), report.into_value());
    save_run(directory, &state).map_err(RouteError::Checkpoint)?;
    Ok(RecoveryRoute {
        binding: binding.clone(),
        target,
        requests,
    })
}

fn invalid_recovery(message: &str) -> RouteError {
    RouteError::Protocol(ProtocolError::InvalidFormat(message.into()))
}

const RETRY_LIMIT: usize = 3;
const MAX_LEGACY_RETRIES: usize = 4;
const MAX_EPISODES: usize = 64;
const MAX_JOURNAL_BYTES: u64 = 256 * 1024;
const MAX_REASON_CHARS: usize = 2000;
static RETRY_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RetryStatus {
    Admitted,
    DuplicateFailure,
    Exhausted,
    JournalFull,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryAdmission {
    pub status: RetryStatus,
    pub used: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RetryJournal {
    version: u8,
    episodes: Vec<RetryEpisode>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RetryEpisode {
    key: String,
    reasons: Vec<String>,
    status: EpisodeStatus,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum EpisodeStatus {
    Repairing,
    Recovered,
}

/// Charge a retry to a stable tree key in the run's adaptive-recovery journal.
/// Use the same key on every attempt for that tree. When continuing a legacy
/// episode, pass its original stored fingerprint. Supply a redacted failure
/// reason suitable for persistence. At most three distinct failures are
/// admitted per key. A malformed journal or a persistence error denies admission
/// by returning an error.
pub fn admit_retry(
    directory: impl AsRef<Path>,
    tree_key: &str,
    failure: &str,
) -> io::Result<RetryAdmission> {
    if !valid_retry_key(tree_key) || failure.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "retry requires a tree key and a failure reason",
        ));
    }
    let directory = directory.as_ref();
    let journal_path = directory.join("adaptive-recovery.json");
    // The lock has a stable pathname across atomic replacements and is released on exit.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("adaptive-recovery.lock"))?;
    lock.lock()?;
    let mut journal = read_retry_journal(&journal_path)?;
    let failure: String = failure.chars().take(MAX_REASON_CHARS).collect();

    let episode = match journal
        .episodes
        .iter()
        .position(|item| item.key == tree_key)
    {
        Some(index) => &mut journal.episodes[index],
        None if journal.episodes.len() >= MAX_EPISODES => {
            return Ok(RetryAdmission {
                status: RetryStatus::JournalFull,
                used: 0,
            });
        }
        None => {
            journal.episodes.push(RetryEpisode {
                key: tree_key.into(),
                reasons: Vec::new(),
                status: EpisodeStatus::Repairing,
            });
            journal.episodes.last_mut().expect("just inserted episode")
        }
    };
    let used = episode.reasons.len();
    let status = if episode.reasons.contains(&failure) {
        RetryStatus::DuplicateFailure
    } else if used >= RETRY_LIMIT {
        RetryStatus::Exhausted
    } else {
        episode.reasons.push(failure);
        episode.status = EpisodeStatus::Repairing;
        let mut bytes = serde_json::to_vec(&journal).map_err(invalid_retry_journal)?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_JOURNAL_BYTES {
            return Ok(RetryAdmission {
                status: RetryStatus::JournalFull,
                used,
            });
        }
        write_retry_journal(directory, &journal_path, &bytes)?;
        return Ok(RetryAdmission {
            status: RetryStatus::Admitted,
            used: used + 1,
        });
    };
    Ok(RetryAdmission { status, used })
}

fn valid_retry_key(key: &str) -> bool {
    !key.trim().is_empty() && key.chars().count() <= 64
}

fn read_retry_journal(path: &Path) -> io::Result<RetryJournal> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(RetryJournal {
                version: 1,
                episodes: Vec::new(),
            });
        }
        Err(error) => return Err(error),
        Ok(info) if !info.is_file() || info.len() > MAX_JOURNAL_BYTES => {
            return Err(invalid_retry_journal("unsafe adaptive recovery journal"));
        }
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_JOURNAL_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_JOURNAL_BYTES {
        return Err(invalid_retry_journal(
            "adaptive recovery journal exceeds 256 KiB",
        ));
    }
    let journal: RetryJournal = serde_json::from_slice(&bytes).map_err(invalid_retry_journal)?;
    let mut keys = HashSet::new();
    if journal.version != 1
        || journal.episodes.len() > MAX_EPISODES
        || journal.episodes.iter().any(|episode| {
            let mut reasons = HashSet::new();
            !valid_retry_key(&episode.key)
                || !keys.insert(&episode.key)
                || episode.reasons.len() > MAX_LEGACY_RETRIES
                || episode.reasons.iter().any(|reason| {
                    reason.chars().count() > MAX_REASON_CHARS || !reasons.insert(reason)
                })
        })
    {
        return Err(invalid_retry_journal(
            "invalid adaptive recovery episode or version",
        ));
    }
    Ok(journal)
}

fn invalid_retry_journal(problem: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, problem.to_string())
}

fn write_retry_journal(directory: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (temporary, mut file) = loop {
        let sequence = RETRY_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = directory.join(format!(
            ".adaptive-recovery-{}-{sequence}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| replace_run_file(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result?;
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    Ok(())
}
