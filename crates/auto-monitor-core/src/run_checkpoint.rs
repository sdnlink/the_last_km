// AM-CONTRACT FLOW-05: 提供稳定的检查点阶段标识，与现有 JSON 一致。 验收 FLOW1。
//! Durable run state. The coordinator serializes writes for each run directory.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::storage::replace_run_file;

pub const CHECKPOINT_FILE: &str = "state.json";
pub const ROUTING_FILE: &str = "routing.json";
const FORMAT_VERSION: u32 = 1;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RunBinding {
    pub run_id: String,
    pub candidate_id: String,
    pub input_revision: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    Plan,
    SpecCheck,
    PlanAssignments,
    Coverage,
    Execute,
    Verify,
    Review,
    Rebuttal,
    Arbitrate,
    ArbitrationCheck,
    Integrate,
    Recover,
    MergeExecute,
    MergeReview,
    Waiting,
    Paused,
    Stopped,
    Done,
}

impl RunPhase {
    pub(crate) fn workflow_stage(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::SpecCheck => "spec_check",
            Self::PlanAssignments => "plan_assignments",
            Self::Coverage => "coverage",
            Self::Execute => "execute",
            Self::Verify => "verify",
            Self::Review => "review",
            Self::Rebuttal => "rebuttal",
            Self::Arbitrate => "arbitrate",
            Self::ArbitrationCheck => "arbitration_check",
            Self::Integrate => "integrate",
            Self::Recover => "recover",
            Self::MergeExecute => "merge_execute",
            Self::MergeReview => "merge_review",
            Self::Waiting => "waiting",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
            Self::Done => "done",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RunTask {
    pub id: String,
    pub depends_on: Vec<String>,
    /// Additional contract fields, preserved across recovery.
    #[serde(flatten)]
    pub contract: Map<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RunBudget {
    pub authorized: Map<String, Value>,
    pub used: Map<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RunCheckpoint {
    pub binding: RunBinding,
    pub phase: RunPhase,
    pub tasks: Vec<RunTask>,
    /// Task IDs in the order of their independent acceptance.
    pub accepted: Vec<String>,
    pub budget: RunBudget,
    pub receipts: BTreeMap<String, Value>,
}

impl RunCheckpoint {
    /// Return the first unaccepted task whose dependencies have been accepted.
    pub fn next_pending(&self) -> Option<&RunTask> {
        let accepted: HashSet<&str> = self.accepted.iter().map(String::as_str).collect();
        let invalidated = self
            .receipts
            .get("/contract/revalidation")
            .and_then(|receipt| receipt["pending"].as_object());
        let ready = |task: &&RunTask| {
            !accepted.contains(task.id.as_str())
                && task.depends_on.iter().all(|id| {
                    if !accepted.contains(id.as_str()) {
                        return false;
                    }
                    // A repair/verification assignment may replace the
                    // stale acceptance only when it covers its criteria.
                    invalidated
                        .and_then(|nodes| nodes.get(id))
                        .and_then(Value::as_array)
                        .is_none_or(|criteria| {
                            criteria.iter().all(|criterion| {
                                task.contract
                                    .get("criterion_ids")
                                    .and_then(Value::as_array)
                                    .is_some_and(|scope| scope.contains(criterion))
                            })
                        })
                })
        };
        if self.receipts.contains_key(crate::agent_workflow::plan_approval::REQUIRED) {
            self.tasks.iter().find(|task| !accepted.contains(task.id.as_str())).filter(ready)
        } else {
            self.tasks.iter().find(ready)
        }
    }

    fn validate(&self) -> Result<(), String> {
        if self.binding.run_id.trim().is_empty() || self.binding.input_revision.trim().is_empty() {
            return Err("run_id and input_revision must be present".into());
        }
        let mut tasks = BTreeMap::new();
        for task in &self.tasks {
            if task.id.trim().is_empty()
                || task.contract.contains_key("id")
                || task.contract.contains_key("depends_on")
                || tasks.contains_key(task.id.as_str())
            {
                return Err(format!("invalid or duplicate task {:?}", task.id));
            }
            // The plan supplied to the checkpoint is already in dependency order.
            if let Some(id) = task
                .depends_on
                .iter()
                .find(|id| !tasks.contains_key(id.as_str()))
            {
                return Err(format!(
                    "task {:?} has an unavailable dependency {id:?}",
                    task.id
                ));
            }
            tasks.insert(task.id.as_str(), task);
        }
        let mut accepted = HashSet::new();
        for id in &self.accepted {
            let Some(task) = tasks.get(id.as_str()) else {
                return Err(format!("accepted task {id:?} is missing from the ledger"));
            };
            if accepted.contains(id.as_str())
                || !task
                    .depends_on
                    .iter()
                    .all(|dependency| accepted.contains(dependency.as_str()))
            {
                return Err(format!("invalid acceptance order for task {id:?}"));
            }
            accepted.insert(id.as_str());
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum CheckpointError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    Invalid {
        path: PathBuf,
        reason: String,
    },
    BindingMismatch {
        path: PathBuf,
        field: &'static str,
    },
}

impl std::fmt::Display for CheckpointError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { path, source } => write!(formatter, "{}: {source}", path.display()),
            Self::Json { path, source } => {
                write!(formatter, "{}: invalid JSON: {source}", path.display())
            }
            Self::Invalid { path, reason } => write!(formatter, "{}: {reason}", path.display()),
            Self::BindingMismatch { path, field } => {
                write!(formatter, "{}: mismatched {field}", path.display())
            }
        }
    }
}

impl std::error::Error for CheckpointError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Json { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Record {
    version: u32,
    generation: u64,
    checkpoint: RunCheckpoint,
}

/// Initialize a run in an existing directory. An existing record is never replaced.
pub fn create_run(
    directory: impl AsRef<Path>,
    checkpoint: &RunCheckpoint,
) -> Result<(), CheckpointError> {
    let directory = directory.as_ref();
    let path = directory.join(CHECKPOINT_FILE);
    for file in [&path, &directory.join(ROUTING_FILE)] {
        match fs::symlink_metadata(file) {
            Ok(_) => return Err(invalid(file, "run record already exists")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(CheckpointError::Io {
                    path: file.clone(),
                    source,
                })
            }
        }
    }
    validate(&path, checkpoint)?;
    write_record(
        &path,
        &Record {
            version: FORMAT_VERSION,
            generation: 0,
            checkpoint: checkpoint.clone(),
        },
    )
}

/// Read the latest committed state for the exact binding. Recovery performs no writes.
pub fn open_run(
    directory: impl AsRef<Path>,
    expected: &RunBinding,
) -> Result<RunCheckpoint, CheckpointError> {
    Ok(load_latest(directory.as_ref(), expected)?.checkpoint)
}

/// Commit the next state to the routing journal. It may be recovered even if
/// the coordinator is interrupted before refreshing the checkpoint file.
pub fn save_routing(
    directory: impl AsRef<Path>,
    checkpoint: &RunCheckpoint,
) -> Result<(), CheckpointError> {
    commit_route(directory.as_ref(), checkpoint).map(|_| ())
}

/// Commit the routing state, then refresh the checkpoint. If the second write
/// fails after the first succeeds, reopen the run to obtain the committed state.
pub fn save_run(
    directory: impl AsRef<Path>,
    checkpoint: &RunCheckpoint,
) -> Result<(), CheckpointError> {
    let directory = directory.as_ref();
    let record = commit_route(directory, checkpoint)?;
    write_record(&directory.join(CHECKPOINT_FILE), &record)
}

fn commit_route(directory: &Path, checkpoint: &RunCheckpoint) -> Result<Record, CheckpointError> {
    let previous = load_latest(directory, &checkpoint.binding)?;
    let path = directory.join(ROUTING_FILE);
    validate(&path, checkpoint)?;
    if !checkpoint
        .accepted
        .starts_with(&previous.checkpoint.accepted)
    {
        return Err(invalid(&path, "routing would discard existing acceptances"));
    }
    if *checkpoint == previous.checkpoint {
        return Ok(previous);
    }
    let generation = previous
        .generation
        .checked_add(1)
        .ok_or_else(|| invalid(&path, "routing generation overflow"))?;
    let record = Record {
        version: FORMAT_VERSION,
        generation,
        checkpoint: checkpoint.clone(),
    };
    write_record(&path, &record)?;
    Ok(record)
}

fn load_latest(directory: &Path, expected: &RunBinding) -> Result<Record, CheckpointError> {
    let state = read_record(&directory.join(CHECKPOINT_FILE), expected)?;
    let path = directory.join(ROUTING_FILE);
    let route = match read_record(&path, expected) {
        Ok(route) => route,
        Err(CheckpointError::Io { source, .. })
            if source.kind() == io::ErrorKind::NotFound && state.generation == 0 =>
        {
            return Ok(state)
        }
        Err(error) => return Err(error),
    };
    if route.generation == 0
        || route.generation < state.generation
        || (route.generation == state.generation && route != state)
        || !route
            .checkpoint
            .accepted
            .starts_with(&state.checkpoint.accepted)
    {
        return Err(invalid(
            &path,
            "routing journal conflicts with the checkpoint",
        ));
    }
    Ok(route)
}

fn read_record(path: &Path, expected: &RunBinding) -> Result<Record, CheckpointError> {
    let file = File::open(path).map_err(|source| CheckpointError::Io {
        path: path.into(),
        source,
    })?;
    let record: Record = serde_json::from_reader(io::BufReader::new(file)).map_err(|source| {
        CheckpointError::Json {
            path: path.into(),
            source,
        }
    })?;
    if record.version != FORMAT_VERSION {
        return Err(invalid(
            path,
            format!("unsupported checkpoint version {}", record.version),
        ));
    }
    let actual = &record.checkpoint.binding;
    for (field, expected, actual) in [
        ("run_id", &expected.run_id, &actual.run_id),
        ("candidate_id", &expected.candidate_id, &actual.candidate_id),
        (
            "input_revision",
            &expected.input_revision,
            &actual.input_revision,
        ),
    ] {
        if expected != actual {
            return Err(CheckpointError::BindingMismatch {
                path: path.into(),
                field,
            });
        }
    }
    validate(path, &record.checkpoint)?;
    Ok(record)
}

fn validate(path: &Path, checkpoint: &RunCheckpoint) -> Result<(), CheckpointError> {
    checkpoint
        .validate()
        .map_err(|reason| invalid(path, reason))
}

fn invalid(path: &Path, reason: impl Into<String>) -> CheckpointError {
    CheckpointError::Invalid {
        path: path.into(),
        reason: reason.into(),
    }
}

fn write_record(path: &Path, record: &Record) -> Result<(), CheckpointError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let io_error = |source| CheckpointError::Io {
        path: path.into(),
        source,
    };
    let (temporary, mut file) = loop {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = path
            .file_name()
            .expect("run record filename")
            .to_string_lossy();
        let temporary = parent.join(format!(".{name}-{}-{sequence}.tmp", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(source) => return Err(io_error(source)),
        }
    };
    let result = (|| {
        serde_json::to_writer(&mut file, record).map_err(|source| CheckpointError::Json {
            path: path.into(),
            source,
        })?;
        file.write_all(b"\n").map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        drop(file);
        replace_run_file(&temporary, path).map_err(io_error)?;
        #[cfg(unix)]
        File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(io_error)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
