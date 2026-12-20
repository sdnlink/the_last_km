// AM-CONTRACT FLOW-10: 裁决只对当前绑定和活动后继生效。 验收 FLOW2。
//! Route a bound Referee decision back to the run coordinator.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::{parse_report, ExpectedBindings, ProtocolError, ProtocolStage};
use crate::run_checkpoint::{open_run, save_run, RunBinding, RunCheckpoint, RunPhase};
use crate::storage::replace_run_file;
use crate::supervisor::{publication_gate, RouteError};

const REFEREE_DECISION: &str = "/recovery/referee";
pub(crate) const WORKER_REPLAN: &str = "/recovery/worker-replan";

pub(crate) fn worker_replan_pending(state: &RunCheckpoint) -> bool {
    state.receipts.get(WORKER_REPLAN).is_some_and(|report| {
        report["candidate_id"] == state.binding.candidate_id
            && report["input_revision"] == state.binding.input_revision
            && state.next_pending().is_some_and(|task| report["task_id"] == task.id)
    })
}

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
    let (route, state) = prepare_recovery(directory, binding, failed_stage, raw_report)?;
    save_run(directory, &state).map_err(RouteError::Checkpoint)?;
    Ok(route)
}

pub(crate) fn prepare_recovery(
    directory: &Path,
    binding: &RunBinding,
    failed_stage: FailedStage,
    raw_report: &str,
) -> Result<(RecoveryRoute, RunCheckpoint), RouteError> {
    publication_gate(directory, binding, &binding.input_revision, &Value::Null)?;
    let mut state = open_run(directory, binding).map_err(RouteError::Checkpoint)?;
    if state.phase != RunPhase::Recover {
        return Err(invalid_recovery(
            "Referee decision requires the recover phase",
        ));
    }
    // A Worker cannot turn its own blocked execution into a Reviewer retry,
    // including after the outer workflow journal was interrupted.
    let failed_stage = if worker_replan_pending(&state) { FailedStage::Execute } else { failed_stage };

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
        _ => {
            return Err(invalid_recovery("human escalation is handled by the task controller",
            ))
        }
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
        state.receipts.remove(WORKER_REPLAN);
    }
    state.phase = crate::workflow_routes::transition(RunPhase::Recover, "Referee", action, phase)
        .map_err(|error| invalid_recovery(&error))?;
    state
        .receipts
        .insert(REFEREE_DECISION.into(), report.into_value());
    Ok((RecoveryRoute {
        binding: binding.clone(),
        target,
        requests,
    },
        state,
    ))
}

pub(crate) fn retry_reason(failed_stage: Option<RunPhase>, report: &Value) -> String {
    let action = report["action"].as_str().expect("validated action");
    let reason = format!("{failed_stage:?}:{action}");
    if action != "replan" {
        return reason;
    }
    let mut requests: Vec<_> = report["requests"]
        .as_array()
        .expect("validated requests")
        .iter()
        .filter_map(Value::as_str)
        .map(|request| request.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|request| !request.is_empty())
        .collect();
    requests.sort_unstable();
    requests.dedup();
    let fingerprint = crate::execution_evidence::digest(
        &serde_json::to_vec(&requests).expect("serializable requests"),
    );
    format!("{reason}:{fingerprint}")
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_route: Option<RouteAdmission>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RouteAdmission {
    call: u64,
    reason_index: usize,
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
    admit(directory.as_ref(), tree_key, failure, None)
}

pub(crate) fn admit_route_retry(
    directory: &Path,
    tree_key: &str,
    failure: &str,
    call: u64,
) -> io::Result<RetryAdmission> {
    admit(directory, tree_key, failure, Some(call))
}

fn admit(
    directory: &Path,
    tree_key: &str,
    failure: &str,
    call: Option<u64>,
) -> io::Result<RetryAdmission> {
    if !valid_retry_key(tree_key) || failure.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "retry requires a tree key and a failure reason",
        ));
    }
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
                last_route: None,
            });
            journal.episodes.last_mut().expect("just inserted episode")
        }
    };
    let used = episode.reasons.len();
    let status = if let Some(index) = episode.reasons.iter().position(|reason| reason == &failure) {
        // The controller can resume a saved report after admission but before
        // committing its phase transition. The same call reuses its charge.
        if episode
            .last_route
            .as_ref()
            .is_some_and(|route| call == Some(route.call) && index == route.reason_index) {
        RetryStatus::Admitted
        } else {
            RetryStatus::DuplicateFailure
        }
    } else if used >= RETRY_LIMIT {
        RetryStatus::Exhausted
    } else {
        episode.reasons.push(failure);
        episode.status = EpisodeStatus::Repairing;
        if let Some(call) = call {
            episode.last_route = Some(RouteAdmission {
                call,
                reason_index: used,
            });
        }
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
                || episode.last_route
                    .as_ref()
                    .is_some_and(|route| route.reason_index >= episode.reasons.len())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replan_retry_identity_ignores_request_order_and_spacing_but_tracks_changed_work() {
        let report = |requests| serde_json::json!({"action":"replan","requests":requests});
        let first = retry_reason(
            Some(RunPhase::Review),
            &report(vec!["修正 断言", "补充\n边界测试"]),
        );
        assert_eq!(
            first,
            retry_reason(
                Some(RunPhase::Review),
                &report(vec![" 补充 边界测试 ", "修正  断言", "修正 断言", "  "])
            )
        );
        assert_ne!(
            first,
            retry_reason(
                Some(RunPhase::Review),
                &report(vec!["修正 断言", "补充故障恢复测试"])
            )
        );
        assert_ne!(
            first,
            retry_reason(
                Some(RunPhase::Execute),
                &report(vec!["修正 断言", "补充 边界测试"])
            )
        );
        assert_eq!(
            retry_reason(None, &serde_json::json!({"action":"wait"})),
            "None:wait"
        );
    }

    #[test]
    fn restarting_a_saved_referee_call_reuses_its_retry_admission() {
        let directory = std::env::temp_dir().join(format!(
            "auto-monitor-route-retry-{}-{}",
            std::process::id(),
            RETRY_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        let first = admit_route_retry(&directory, "tree", "replan", 8).unwrap();
        let saved = fs::read(directory.join("adaptive-recovery.json")).unwrap();
        let replayed = admit_route_retry(&directory, "tree", "replan", 8).unwrap();
        let duplicate = admit_route_retry(&directory, "tree", "replan", 9).unwrap();
        let after = fs::read(directory.join("adaptive-recovery.json")).unwrap();
        fs::remove_dir_all(directory).unwrap();

        assert_eq!(
            first,
            RetryAdmission {
                status: RetryStatus::Admitted,
                used: 1
            }
        );
        assert_eq!(replayed, first);
        assert_eq!(
            duplicate,
            RetryAdmission {
                status: RetryStatus::DuplicateFailure,
                used: 1
            }
        );
        assert_eq!(saved, after);
    }
}
