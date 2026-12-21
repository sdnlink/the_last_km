//! Count review rejections in the same durable checkpoint as role routing.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::run_checkpoint::{save_run, RunBinding, RunCheckpoint, RunPhase};
use crate::supervisor::{open_current, RouteError};

const PENDING_ARBITRATION: &str = "/review-guard/pending";
const LIMIT: usize = 11;
const IDENTICAL_LIMIT: usize = 3;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectionStage {
    Plan,
    Coverage,
    DesignDetail,
    Review,
    MergeReview,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Rejection {
    pub stage: RejectionStage,
    pub candidate_id: String,
    pub summary: String,
    pub requests: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct RejectionCount {
    pub total: u64,
    pub since_arbitration: usize,
    pub identical: usize,
    pub arbitrations: u64,
    /// The latest eleven observations in arrival order.
    pub history: Vec<Rejection>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArbitrationReason {
    RejectionLimit,
    IdenticalFeedback,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Arbitration {
    pub binding: RunBinding,
    pub task_id: String,
    pub stage: RejectionStage,
    pub reason: ArbitrationReason,
    pub count: RejectionCount,
}

impl RejectionStage {
    fn count_key(self, task_id: &str) -> String {
        match self {
            Self::Plan | Self::Coverage => "/review-guard/planning".into(),
            Self::DesignDetail => format!("/review-guard/design-detail/{task_id}"),
            Self::Review => format!("/review-guard/review/{task_id}"),
            Self::MergeReview => format!("/review-guard/merge-review/{task_id}"),
        }
    }
}

/// Record one observed rejection. The coordinator serializes this operation
/// with the other routes for the run. Automatic arbitration is independent of
/// the configuration for optional recovery.
pub fn observe_rejection(
    directory: impl AsRef<Path>,
    binding: &RunBinding,
    task_id: &str,
    rejection: Rejection,
) -> Result<Option<Arbitration>, RouteError> {
    let directory = directory.as_ref();
    let mut state = open_current(directory, binding)?;
    let outcome = record_rejection(&mut state, task_id, rejection)?;
    save_run(directory, &state).map_err(RouteError::Checkpoint)?;
    Ok(outcome)
}

/// Read the count for a scope, including after reopening its checkpoint.
pub fn rejection_count(
    state: &RunCheckpoint,
    task_id: &str,
    stage: RejectionStage,
) -> Result<RejectionCount, RouteError> {
    state
        .receipts
        .get(&stage.count_key(task_id))
        .map(|value| serde_json::from_value(value.clone()).map_err(RouteError::PlanningData))
        .transpose()
        .map(Option::unwrap_or_default)
}

/// Recover the same Referee input if routing was interrupted after persisting it.
pub fn pending_arbitration(state: &RunCheckpoint) -> Result<Option<Arbitration>, RouteError> {
    if state.phase != RunPhase::Recover {
        return Ok(None);
    }
    saved_arbitration(state)
}

fn saved_arbitration(state: &RunCheckpoint) -> Result<Option<Arbitration>, RouteError> {
    state
        .receipts
        .get(PENDING_ARBITRATION)
        .map(|value| serde_json::from_value(value.clone()).map_err(RouteError::PlanningData))
        .transpose()
}

pub(crate) fn has_arbitration_record(state: &RunCheckpoint) -> bool {
    state.receipts.contains_key(PENDING_ARBITRATION)
}

pub(crate) fn supersede_arbitration(state: &mut RunCheckpoint) -> Result<(), RouteError> {
    if state.phase == RunPhase::Recover {
        state.receipts.remove(PENDING_ARBITRATION);
        return Ok(());
    }
    finish_arbitration(state)
}

/// S08 commits the recovery decision and new phase together. Close the interval
/// when the next route advances, using that saved phase even after a restart.
pub(crate) fn finish_arbitration(state: &mut RunCheckpoint) -> Result<(), RouteError> {
    if state.phase == RunPhase::Recover {
        return Err(RouteError::ArbitrationInProgress);
    }
    if let Some(arbitration) = saved_arbitration(state)? {
        let mut count = rejection_count(state, &arbitration.task_id, arbitration.stage)?;
        count.since_arbitration = 0;
        count.identical = 0;
        count.arbitrations += 1;
        state.receipts.insert(
            arbitration.stage.count_key(&arbitration.task_id),
            serde_json::to_value(count).map_err(RouteError::PlanningData)?,
        );
        state.receipts.remove(PENDING_ARBITRATION);
    }
    Ok(())
}

pub(crate) fn clear_planning_count(state: &mut RunCheckpoint) {
    state.receipts.remove(&RejectionStage::Plan.count_key(""));
}

pub(crate) fn record_rejection(
    state: &mut RunCheckpoint,
    task_id: &str,
    rejection: Rejection,
) -> Result<Option<Arbitration>, RouteError> {
    finish_arbitration(state)?;
    let stage = rejection.stage;
    let mut count = rejection_count(state, task_id, stage)?;
    count.identical = if count.identical > 0
        && count.history.last().is_some_and(|previous| {
            previous.stage == stage
                && previous.candidate_id == rejection.candidate_id
                && signature(previous) == signature(&rejection)
        }) {
        count.identical + 1
    } else {
        1
    };
    count.total += 1;
    count.since_arbitration += 1;
    if count.history.len() == LIMIT {
        count.history.remove(0);
    }
    count.history.push(rejection);
    let reason = if count.since_arbitration >= LIMIT {
        Some(ArbitrationReason::RejectionLimit)
    } else if count.identical >= IDENTICAL_LIMIT {
        Some(ArbitrationReason::IdenticalFeedback)
    } else {
        None
    };
    state.receipts.insert(
        stage.count_key(task_id),
        serde_json::to_value(&count).map_err(RouteError::PlanningData)?,
    );
    let Some(reason) = reason else {
        return Ok(None);
    };
    let arbitration = Arbitration {
        binding: state.binding.clone(),
        task_id: task_id.into(),
        stage,
        reason,
        count,
    };
    state.receipts.insert(
        PENDING_ARBITRATION.into(),
        serde_json::to_value(&arbitration).map_err(RouteError::PlanningData)?,
    );
    state.phase = RunPhase::Recover;
    Ok(Some(arbitration))
}

fn signature(rejection: &Rejection) -> Vec<&str> {
    let mut requests: Vec<_> = rejection.requests.iter().map(String::as_str).collect();
    requests.sort_unstable();
    requests
}
