// AM-CONTRACT FLOW-08: 在规划保存前以当前阶段和真实报告核对后继。 验收 FLOW2。
// AM-CONTRACT FLOW-09: 在报告确认和保存之前核对接收角色和后继。 验收 FLOW2。
// AM-CONTRACT H4: 输入Review阶段检查点；先校验检查、开发批准、问题及绑定提交，读取当前Reviewer报告并准备合法交接；成功后登记当前派单一次并返回Coverage或原Execute/Done；错误不保存接收；由route_report原子保存；验收HANDOFF1,HANDOFF2
// AM-CONTRACT ROUTE2: 规划仅预校验执行配置；独立coverage接收完整校验后同次保存，失败不批准配置。验收FIX2
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::control::{read_control, ControlAction, CONTROL_FILE};
use crate::planning::{
    order_plan, remember_draft, restore_draft, validate_plan_with_repository_test_ownership,
    PlanContext, PlanError, PlanIssue,
};
use crate::protocol::{
    parse_report, ExpectedBindings, ProtocolError, ProtocolReport, ProtocolStage,
};
use crate::recovery::{route_recovery, FailedStage, RecoveryRoute};
use crate::review_guard::{self, Arbitration, Rejection, RejectionStage};
use crate::run_checkpoint::{
    create_run, open_run, save_run, CheckpointError, RunBinding, RunCheckpoint, RunPhase, RunTask,
    CHECKPOINT_FILE,
};
use crate::storage::StorageError;

// Slash-prefixed keys live outside the assignment ID namespace.
const PROPOSAL: &str = "/planning/proposal";
const FEEDBACK: &str = "/planning/feedback";
const INPUT: &str = "/planning/input";
const REPLAN_DIRECTORY: &str = "replan";
// S08 commits this receipt with the next phase.
const REFEREE_DECISION: &str = "/recovery/referee";
const PAUSED_REVIEW: &str = "/control/paused-review";

/// Role of the channel that delivered the report, supplied by the caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReportRole {
    Worker,
    Reviewer,
}

#[derive(Debug, PartialEq)]
pub enum ReportRoute {
    Review(ProtocolReport),
    Transition {
        phase: RunPhase,
        report: ProtocolReport,
    },
}

/// Input for the Worker already assigned to this run and task.
#[derive(Debug, PartialEq)]
pub struct WorkerRevision {
    pub binding: RunBinding,
    pub task_id: String,
    pub requests: Vec<String>,
    pub previous_submission: Value,
}

#[derive(Debug)]
pub enum RouteError {
    Checkpoint(CheckpointError),
    Protocol(ProtocolError),
    UnexpectedPhase { role: ReportRole, phase: RunPhase },
    NoPendingTask,
    NoBoundSubmission,
    Control { path: PathBuf, source: io::Error },
    Plan(PlanError),
    Draft(StorageError),
    NoCoverageProposal,
    ArbitrationInProgress,
    Superseded,
    PlanningData(serde_json::Error),
}

impl fmt::Display for RouteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Checkpoint(error) => error.fmt(formatter),
            Self::Protocol(error) => error.fmt(formatter),
            Self::UnexpectedPhase { role, phase } => {
                write!(formatter, "cannot route {role:?} report in {phase:?}")
            }
            Self::NoPendingTask => formatter.write_str("no pending task for the report"),
            Self::NoBoundSubmission => formatter.write_str("no bound Worker submission to review"),
            Self::Control { path, source } => {
                write!(formatter, "control request {}: {source}", path.display())
            }
            Self::Plan(error) => error.fmt(formatter),
            Self::Draft(error) => error.fmt(formatter),
            Self::NoCoverageProposal => formatter.write_str("no bound proposal to review"),
            Self::ArbitrationInProgress => {
                formatter.write_str("run is awaiting a Referee decision")
            }
            Self::Superseded => {
                formatter.write_str("run binding has been superseded by newer input")
            }
            Self::PlanningData(error) => error.fmt(formatter),
        }
    }
}

impl Error for RouteError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Checkpoint(error) => Some(error),
            Self::Protocol(error) => Some(error),
            Self::Control { source, .. } => Some(source),
            Self::Plan(error) => Some(error),
            Self::Draft(error) => Some(error),
            Self::PlanningData(error) => Some(error),
            _ => None,
        }
    }
}

/// Catalog staged for validation of the planning report.
pub struct CoverageCriteria<'a> {
    pub modules: &'a BTreeMap<&'a str, &'a [&'a str]>,
    pub requirement_criteria: &'a [&'a str],
}

/// Select the report channel from the invocation, independently of its JSON.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanningRole<'a> {
    Planner,
    /// The exact proposal sent to this coverage invocation.
    CoverageReviewer {
        proposal: &'a Value,
    },
}

#[derive(Debug, PartialEq)]
pub enum CoverageRoute {
    Review(ProtocolReport),
    ContinueReview,
    Replan { requests: Vec<String> },
    Execute { first: RunTask },
    Wait(ProtocolReport),
    Recover(Arbitration),
}

/// Resume a coverage invocation from its durable proposal or a planning
/// invocation from its last coverage feedback and revised input.
pub fn planning_context(state: &RunCheckpoint) -> PlanningContext<'_> {
    PlanningContext {
        proposal: state.receipts.get(PROPOSAL),
        feedback: state.receipts.get(FEEDBACK),
        input: state.receipts.get(INPUT),
        recovery_requests: (state.phase == RunPhase::Plan
            && review_guard::has_arbitration_record(state))
        .then(|| state.receipts.get(REFEREE_DECISION))
        .flatten()
        .filter(|decision| decision["action"] == "replan")
        .and_then(|decision| decision["requests"].as_array().map(Vec::as_slice)),
    }
}

pub struct PlanningContext<'a> {
    pub proposal: Option<&'a Value>,
    pub feedback: Option<&'a Value>,
    pub input: Option<&'a Value>,
    /// The original Referee requests, also available when the planner is
    /// invoked after reopening a run.
    pub recovery_requests: Option<&'a [Value]>,
}

/// Role calls made by the planning coordinator. The caller supplies the
/// independent coverage and arbitration roles and the assigned Worker.
pub trait CoverageRoles {
    fn plan(&mut self, context: PlanningContext<'_>) -> Result<String, RouteError>;
    fn review_coverage(&mut self, proposal: &Value) -> Result<String, RouteError>;
    fn arbitrate(&mut self, input: &Arbitration) -> Result<String, RouteError>;
    fn execute(&mut self, binding: &RunBinding, task: &RunTask) -> Result<(), RouteError>;
}

pub type CoverageReferee<'a> = dyn FnMut(&RunCheckpoint) -> Result<String, RouteError> + 'a;

/// Advance one planning, coverage, or recovery turn from a saved checkpoint.
/// Pass no optional Referee to disable ordinary coverage recovery. A saved
/// arbitration always invokes the independent Referee.
pub fn advance_coverage(
    directory: impl AsRef<Path>,
    binding: &RunBinding,
    criteria: &CoverageCriteria<'_>,
    roles: &mut impl CoverageRoles,
    optional_referee: Option<&mut CoverageReferee<'_>>,
) -> Result<RunPhase, RouteError> {
    let directory = directory.as_ref();
    let state = open_current(directory, binding)?;
    let (role, report) = match state.phase {
        RunPhase::Plan => (PlanningRole::Planner, roles.plan(planning_context(&state))?),
        RunPhase::Coverage => {
            let proposal = state
                .receipts
                .get(PROPOSAL)
                .ok_or(RouteError::NoCoverageProposal)?;
            (
                PlanningRole::CoverageReviewer { proposal },
                roles.review_coverage(proposal)?,
            )
        }
        RunPhase::Recover => {
            match review_guard::pending_arbitration(&state)? {
                Some(input) if input.stage == RejectionStage::Coverage => {
                    let report = roles.arbitrate(&input)?;
                    route_coverage_recovery(directory, binding, &report)?;
                }
                None => {
                    if let Some(referee) = optional_referee {
                        let report = referee(&state)?;
                        route_recovery(directory, binding, FailedStage::Coverage, &report)?;
                    }
                }
                Some(_) => return Ok(state.phase),
            }
            return Ok(open_current(directory, binding)?.phase);
        }
        _ => return Ok(state.phase),
    };
    if let CoverageRoute::Execute { first } =
        route_coverage(directory, binding, role, &report, criteria)?
    {
        roles.execute(binding, &first)?;
    }
    Ok(open_current(directory, binding)?.phase)
}

/// Receive a planner proposal or the independent coverage decision. The caller
/// serializes this route with input updates and invokes only the returned role.
pub fn route_coverage(
    directory: impl AsRef<Path>,
    binding: &RunBinding,
    role: PlanningRole<'_>,
    raw_report: &str,
    criteria: &CoverageCriteria<'_>,
) -> Result<CoverageRoute, RouteError> {
    let directory = directory.as_ref();
    let mut state = open_current(directory, binding)?;
    let stage = match (role, state.phase) {
        (PlanningRole::Planner, RunPhase::Plan) => ProtocolStage::Plan,
        (PlanningRole::Planner, RunPhase::PlanAssignments) => ProtocolStage::PlanAssignments,
        (PlanningRole::CoverageReviewer { proposal }, RunPhase::Coverage) => {
            if state.receipts.get(PROPOSAL) != Some(proposal) {
                return Err(RouteError::NoCoverageProposal);
            }
            ProtocolStage::Coverage
        }
        _ => {
            return Err(RouteError::UnexpectedPhase {
                role: ReportRole::Reviewer,
                phase: state.phase,
            })
        }
    };
    let report = parse_planning(raw_report, stage, binding)?;
    let origin = state.phase;
    let sender = if origin == RunPhase::PlanAssignments { "Worker" } else { "Reviewer" };
    let action = report.value()["action"].as_str().expect("validated action").to_owned();
    let outcome = match (stage, report.value()["action"].as_str()) {
        (ProtocolStage::Plan | ProtocolStage::PlanAssignments, Some("dispatch")) => {
            let proposal = prepare_proposal(directory, &state, report, criteria)?;
            if origin == RunPhase::PlanAssignments {
                crate::workflow_contract::validate_assignment_dependencies(
                    &state,
                    proposal.value()["plan"].as_array().expect("expanded plan"),
                )
                .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
            }
            let mut configured = state.clone();
            let commands = crate::workflow_contract::configuration::commands(&configured, proposal.value())
                .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
            configured.receipts.insert(crate::workflow_contract::CHECKS.into(), serde_json::json!(commands));
            crate::agent_workflow::plan_approval::validate_proposed_checks(&configured, &proposal.value()["plan"],
            )
                .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
            if crate::agent_workflow::phase_progress::awaiting_revised_plan(&state) {
                let pending: Vec<_> = state.tasks.iter()
                    .filter(|task| !state.accepted.contains(&task.id))
                    .collect();
                if proposal.value()["plan"] == serde_json::json!(pending) {
                    return Err(RouteError::Protocol(ProtocolError::InvalidFormat(
                        "裁判要求重排，但派单仍与上一轮相同。请按裁判要求改变实施步骤、验证方式或依赖，再提交计划".into()
                    )));
                }
            }
            review_guard::finish_arbitration(&mut state)?;
            if origin == RunPhase::PlanAssignments {
                crate::agent_workflow::design_review::prepare(&mut state, proposal.value())
                    .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
            }
            state
                .receipts
                .insert(PROPOSAL.into(), proposal.value().clone());
            state.phase = if state.phase != RunPhase::PlanAssignments
                && crate::workflow_contract::planning_spec(&state).is_none()
                && crate::workflow_contract::has_baseline_checks(proposal.value())
            {
                RunPhase::SpecCheck
            } else {
                RunPhase::Coverage
            };
            CoverageRoute::Review(proposal)
        }
        (ProtocolStage::Plan | ProtocolStage::PlanAssignments, Some("wait")) => {
            state.receipts.insert(
                "/recovery/wait-source".into(),
                serde_json::json!({"phase":"plan","report":report.value()}),
            );
            state.phase = RunPhase::Waiting;
            CoverageRoute::Wait(report)
        }
        (ProtocolStage::Coverage, Some(action)) => {
            if crate::agent_workflow::design_review::record(&mut state, report.value())
                .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?
            {
                crate::workflow_routes::transition(origin, sender, action, state.phase)
                    .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
                save_run(directory, &state).map_err(RouteError::Checkpoint)?;
                return Ok(CoverageRoute::ContinueReview);
            }
            let proposal = state
                .receipts
                .remove(PROPOSAL)
                .ok_or(RouteError::NoCoverageProposal)?;
            let proposal = parse_planning(&proposal.to_string(), ProtocolStage::Plan, binding)?;
            if proposal.value()["action"] != "dispatch" {
                return Err(RouteError::NoCoverageProposal);
            }
            if action == "revise" {
                crate::agent_workflow::worker_design::reopen(&mut state, report.value());
                let requests: Vec<String> =
                    serde_json::from_value(report.value()["requests"].clone())
                        .map_err(RouteError::PlanningData)?;
                let rejection = Rejection {
                    stage: RejectionStage::Coverage,
                    candidate_id: binding.candidate_id.clone(),
                    summary: report.value()["summary"]
                        .as_str()
                        .expect("validated summary")
                        .into(),
                    requests: requests.clone(),
                };
                state.receipts.insert(FEEDBACK.into(), report.into_value());
                let task_id = state
                    .next_pending()
                    .map(|task| task.id.clone())
                    .unwrap_or_default();
                match review_guard::record_rejection(&mut state, &task_id, rejection)? {
                    Some(arbitration) => CoverageRoute::Recover(arbitration),
                    None => {
                        state.phase = if crate::workflow_contract::planning_spec(&state).is_some() {
                            RunPhase::PlanAssignments
                        } else {
                            RunPhase::Plan
                        };
                        CoverageRoute::Replan { requests }
                    }
                }
            } else {
                let tasks: Vec<RunTask> = serde_json::from_value(proposal.value()["plan"].clone())
                    .map_err(RouteError::PlanningData)?;
                state.tasks.retain(|task| state.accepted.contains(&task.id));
                state.tasks.extend(tasks);
                crate::agent_workflow::plan_approval::validate_order(&state)
                    .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
                crate::workflow_contract::freeze(&mut state, proposal.value())
                    .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
                crate::workflow_contract::validate_assignment_dependencies(
                    &state,
                    proposal.value()["plan"].as_array().expect("stored plan"),
                )
                .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
                let configuration = if report.value()["execution_configuration"].is_null() {
                    proposal.value()
                } else { report.value() };
                crate::workflow_contract::configuration::approve(&mut state, configuration)
                    .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
                crate::agent_workflow::plan_approval::validate_proposed_checks(&state, &serde_json::json!(state.tasks))
                    .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
                if let Some(gate) = state
                    .receipts
                    .get_mut(crate::agent_workflow::PUBLICATION_CHECK_GATE)
                {
                    gate["repairing"] = Value::Bool(false);
                }
                if !crate::agent_workflow::worker_design::required(&state) {
                    state.receipts.remove(crate::workflow_contract::WORK_PLAN);
                }
                crate::agent_workflow::phase_progress::accept_replan(&mut state);
                crate::agent_workflow::managed_limits::accept_replan(&mut state);
                state.phase = RunPhase::Execute;
                state.receipts.remove(FEEDBACK);
                review_guard::clear_planning_count(&mut state);
                if state.receipts.contains_key(crate::development_sequence::REQUIRED) {
                    crate::agent_workflow::plan_freeze::prepare(&mut state, proposal.value(), report.value())
                        .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
                }
                CoverageRoute::Execute {
                    first: state
                        .next_pending()
                        .ok_or(RouteError::NoPendingTask)?
                        .clone(),
                }
            }
        }
        _ => unreachable!("validated planning action"),
    };
    crate::workflow_routes::transition(origin, sender, &action, state.phase)
        .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    save_run(directory, &state).map_err(RouteError::Checkpoint)?;
    Ok(outcome)
}

/// Resume the normal planning loop using the decision of the Referee channel.
/// The pending coverage scope determines which S08 recovery actions are legal.
pub fn route_coverage_recovery(
    directory: impl AsRef<Path>,
    binding: &RunBinding,
    raw_report: &str,
) -> Result<RecoveryRoute, RouteError> {
    let directory = directory.as_ref();
    let state = open_current(directory, binding)?;
    let pending = review_guard::pending_arbitration(&state)?
        .filter(|pending| pending.stage == RejectionStage::Coverage)
        .ok_or_else(|| {
            RouteError::Protocol(ProtocolError::InvalidFormat(
                "no pending coverage arbitration".into(),
            ))
        })?;
    let decision = parse_report(
        raw_report,
        ProtocolStage::Recover,
        ExpectedBindings {
            task_id: &pending.task_id,
            candidate_id: &pending.binding.candidate_id,
            input_revision: &pending.binding.input_revision,
        },
    )
    .map_err(RouteError::Protocol)?;
    if decision.value()["action"] == "replan"
        && !json_strings(&decision.value()["requests"]).any(|request| !request.trim().is_empty())
    {
        return Err(RouteError::Protocol(ProtocolError::InvalidFormat(
            "coverage arbitration requires concrete replan requests".into(),
        )));
    }
    route_recovery(directory, binding, FailedStage::Coverage, raw_report)
}

fn parse_planning(
    raw: &str,
    stage: ProtocolStage,
    binding: &RunBinding,
) -> Result<ProtocolReport, RouteError> {
    parse_report(
        raw,
        stage,
        ExpectedBindings {
            task_id: "",
            candidate_id: "",
            input_revision: &binding.input_revision,
        },
    )
    .map_err(RouteError::Protocol)
}

fn prepare_proposal(
    directory: &Path,
    state: &RunCheckpoint,
    report: ProtocolReport,
    criteria: &CoverageCriteria<'_>,
) -> Result<ProtocolReport, RouteError> {
    let mut value = report.into_value();
    let mut proposed = value["plan"]
        .as_array_mut()
        .expect("parsed plan")
        .split_off(0);
    let mut retired = BTreeSet::new();
    let pending: BTreeMap<_, _> = state
        .tasks
        .iter()
        .filter(|task| !state.accepted.contains(&task.id))
        .map(|task| (task.id.as_str(), task))
        .collect();
    for (index, id) in json_strings(&value["retired_task_ids"]).enumerate() {
        if !retired.insert(id)
            || !pending.contains_key(id)
            || proposed.iter().any(|task| task["id"] == id)
        {
            return Err(RouteError::Plan(
                PlanIssue {
                    path: format!("retired_task_ids[{index}]"),
                    task_id: Some(id.into()),
                    message: "expected a unique pending ID absent from the proposal".into(),
                }
                .into(),
            ));
        }
    }
    if let Some(draft) =
        restore_draft(directory, &state.binding.input_revision).map_err(RouteError::Draft)?
    {
        draft.expand_references(&mut proposed);
    }
    for task in &mut proposed {
        if task.as_object().is_some_and(|object| object.len() == 1) {
            if let Some(known) = task["id"].as_str().and_then(|id| pending.get(id)) {
                *task = serde_json::to_value(known).map_err(RouteError::PlanningData)?;
            }
        }
    }
    let proposed_ids: BTreeSet<_> = proposed
        .iter()
        .filter_map(|task| task["id"].as_str())
        .collect();
    let retained = state
        .tasks
        .iter()
        .filter(|task| {
            pending.contains_key(task.id.as_str())
                && !retired.contains(task.id.as_str())
                && !proposed_ids.contains(task.id.as_str())
        })
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(RouteError::PlanningData)?;
    let accepted: BTreeMap<_, Vec<_>> = state
        .tasks
        .iter()
        .filter(|task| state.accepted.contains(&task.id))
        .map(|task| (task.id.as_str(), task_strings(task, "criterion_ids")))
        .collect();
    let owners: BTreeMap<_, Vec<_>> = state
        .tasks
        .iter()
        .filter(|task| !retired.contains(task.id.as_str()))
        .map(|task| (task.id.as_str(), task_strings(task, "test_files")))
        .collect();
    proposed.extend(retained);
    let ordered = order_plan(&proposed, &accepted.keys().copied().collect());
    value["plan"] = Value::Array(ordered.as_ref().cloned().unwrap_or(proposed));
    if state.phase == RunPhase::PlanAssignments {
        crate::agent_workflow::worker_design::assemble(state, &mut value)
            .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    }
    let report = parse_planning(&value.to_string(), ProtocolStage::Plan, &state.binding)?;
    remember_draft(directory, &report).map_err(RouteError::Draft)?;
    ordered.map_err(RouteError::Plan)?;
    validate_plan_with_repository_test_ownership(
        &report,
        &PlanContext {
            accepted: &accepted
                .iter()
                .map(|(&id, criteria)| (id, criteria.as_slice()))
                .collect(),
            modules: criteria.modules,
            requirement_criteria: criteria.requirement_criteria,
            expected_first: None,
        },
        &owners
            .iter()
            .map(|(&id, paths)| (id, paths.as_slice()))
            .collect(),
        &state
            .tasks
            .iter()
            .map(|task| {
                (
                    task.id.as_str(),
                    task.contract
                        .get("repository")
                        .and_then(Value::as_str)
                        .unwrap_or("main"),
                )
            })
            .collect(),
    )
    .map_err(RouteError::Plan)?;
    Ok(report)
}

fn task_strings<'a>(task: &'a RunTask, field: &str) -> Vec<&'a str> {
    task.contract
        .get(field)
        .into_iter()
        .flat_map(json_strings)
        .collect()
}

fn json_strings(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

#[derive(Debug, PartialEq)]
pub enum PublicationGate {
    Current,
    Replan {
        directory: PathBuf,
        binding: RunBinding,
    },
}

/// Check the latest persisted input immediately before publication, under the
/// same serialization as input updates. On rebind, resume from the returned
/// directory. A successor checkpoint preserves the exact binding of the old journal.
pub fn publication_gate(
    directory: impl AsRef<Path>,
    approved: &RunBinding,
    latest_revision: &str,
    latest_input: &Value,
) -> Result<PublicationGate, RouteError> {
    let directory = directory.as_ref();
    if latest_revision == approved.input_revision {
        open_current(directory, approved)?;
        return Ok(PublicationGate::Current);
    }
    let mut state = open_run(directory, approved).map_err(RouteError::Checkpoint)?;
    let mut next = directory.join(REPLAN_DIRECTORY);
    let binding = RunBinding {
        run_id: approved.run_id.clone(),
        candidate_id: String::new(),
        input_revision: latest_revision.into(),
    };
    let mut has_successor = successor_exists(directory)?;
    while has_successor {
        state = open_replan_successor(&next, &approved.run_id)?;
        has_successor = successor_exists(&next)?;
        if state.binding.input_revision == latest_revision {
            if has_successor || planning_context(&state).input != Some(latest_input) {
                return Err(RouteError::Superseded);
            }
            return Ok(PublicationGate::Replan {
                directory: next,
                binding,
            });
        }
        next = next.join(REPLAN_DIRECTORY);
    }
    fs::create_dir_all(&next).map_err(|source| checkpoint_io(&next, source))?;
    review_guard::supersede_arbitration(&mut state)?;
    state.binding = binding.clone();
    state.phase = RunPhase::Plan;
    state.receipts.remove(PROPOSAL);
    state.receipts.remove(FEEDBACK);
    state.receipts.insert(INPUT.into(), latest_input.clone());
    create_run(&next, &state).map_err(RouteError::Checkpoint)?;
    Ok(PublicationGate::Replan {
        directory: next,
        binding,
    })
}

fn open_replan_successor(directory: &Path, run_id: &str) -> Result<RunCheckpoint, RouteError> {
    // Discover the saved revision, then validate the checkpoint and journal
    // against that revision and the identity expected for this successor.
    #[derive(serde::Deserialize)]
    struct Record {
        checkpoint: RunCheckpoint,
    }
    let path = directory.join(CHECKPOINT_FILE);
    let file = fs::File::open(&path).map_err(|source| checkpoint_io(&path, source))?;
    let record: Record = serde_json::from_reader(io::BufReader::new(file))
        .map_err(|source| RouteError::Checkpoint(CheckpointError::Json { path, source }))?;
    let binding = RunBinding {
        run_id: run_id.into(),
        candidate_id: String::new(),
        input_revision: record.checkpoint.binding.input_revision,
    };
    open_run(directory, &binding).map_err(RouteError::Checkpoint)
}

pub(crate) fn open_current(
    directory: &Path,
    binding: &RunBinding,
) -> Result<RunCheckpoint, RouteError> {
    let state = open_run(directory, binding).map_err(RouteError::Checkpoint)?;
    if successor_exists(directory)? {
        return Err(RouteError::Superseded);
    }
    Ok(state)
}

fn successor_exists(directory: &Path) -> Result<bool, RouteError> {
    let path = directory.join(REPLAN_DIRECTORY).join(CHECKPOINT_FILE);
    path.try_exists()
        .map_err(|source| checkpoint_io(&path, source))
}

fn checkpoint_io(path: &Path, source: io::Error) -> RouteError {
    RouteError::Checkpoint(CheckpointError::Io {
        path: path.into(),
        source,
    })
}

/// Route one report at a time. The caller supplies the role from its invocation
/// channel and serializes routing for the run, as required by the checkpoint store.
/// A Worker submission is committed before the Reviewer input is returned.
pub fn route_report(
    directory: impl AsRef<Path>,
    binding: &RunBinding,
    role: ReportRole,
    raw_report: &str,
) -> Result<ReportRoute, RouteError> {
    route(directory.as_ref(), binding, role, raw_report, false).map(|(report, _)| report)
}

#[derive(Debug, PartialEq)]
pub enum RoleAdvance {
    Idle(RunPhase),
    Paused,
    StopRequested,
    Reviewed(ReportRoute),
}

/// Advance a saved Worker-to-Reviewer boundary using the assigned Reviewer.
/// Like report routing, the caller serializes advances for a run.
pub fn advance_role(
    directory: impl AsRef<Path>,
    binding: &RunBinding,
    reviewer: impl FnOnce(&RunBinding, &str, &str) -> Result<String, RouteError>,
) -> Result<RoleAdvance, RouteError> {
    let directory = directory.as_ref();
    let mut state = open_current(directory, binding)?;
    let paused = state.phase == RunPhase::Paused && state.receipts.contains_key(PAUSED_REVIEW);
    if state.phase != RunPhase::Review && !paused {
        return Ok(RoleAdvance::Idle(state.phase));
    }

    let task_id = state
        .next_pending()
        .ok_or(RouteError::NoPendingTask)?
        .id
        .clone();
    let receipt = bound_submission(&state, &task_id)?;
    if paused && state.receipts[PAUSED_REVIEW] != task_id {
        return Err(RouteError::NoBoundSubmission);
    }
    let path = directory.join(CONTROL_FILE);
    match read_control(&path).map_err(|source| RouteError::Control { path, source })? {
        Some(ControlAction::Pause) => {
            if !paused {
                state.phase = RunPhase::Paused;
                state
                    .receipts
                    .insert(PAUSED_REVIEW.into(), Value::String(task_id));
                save_run(directory, &state).map_err(RouteError::Checkpoint)?;
            }
            return Ok(RoleAdvance::Paused);
        }
        Some(ControlAction::Stop) => return Ok(RoleAdvance::StopRequested),
        Some(ControlAction::Continue) | None => {}
    }

    // Older checkpoints have the parsed receipt only.
    crate::workflow_contract::require_verified(&state)
        .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    let raw = match state.receipts.get(&raw_submission_key(&task_id)) {
        Some(Value::String(raw)) => raw.clone(),
        Some(_) => return Err(RouteError::NoBoundSubmission),
        None => receipt.to_string(),
    };
    let parsed = parse_report(
        &raw,
        ProtocolStage::Execute,
        ExpectedBindings {
            task_id: &task_id,
            candidate_id: &binding.candidate_id,
            input_revision: &binding.input_revision,
        },
    )
    .map_err(RouteError::Protocol)?;
    if parsed.value() != receipt {
        return Err(RouteError::NoBoundSubmission);
    }
    if paused {
        state.phase = RunPhase::Review;
        state.receipts.remove(PAUSED_REVIEW);
        save_run(directory, &state).map_err(RouteError::Checkpoint)?;
    }

    let decision = reviewer(binding, &task_id, &raw)?;
    route_report(directory, binding, ReportRole::Reviewer, &decision).map(RoleAdvance::Reviewed)
}

fn raw_submission_key(task_id: &str) -> String {
    format!("/submission/raw/{task_id}")
}

fn bound_submission<'a>(state: &'a RunCheckpoint, task_id: &str) -> Result<&'a Value, RouteError> {
    state
        .receipts
        .get(task_id)
        .filter(|receipt| {
            receipt["action"] == "submit"
                && receipt["task_id"] == task_id
                && receipt["candidate_id"] == state.binding.candidate_id
                && receipt["input_revision"] == state.binding.input_revision
        })
        .ok_or(RouteError::NoBoundSubmission)
}

pub(crate) fn accept_current_assignment(state: &mut RunCheckpoint) -> Result<RunPhase, RouteError> {
    if state.phase != RunPhase::Review {
        return Err(RouteError::UnexpectedPhase { role: ReportRole::Reviewer, phase: state.phase });
    }
    crate::workflow_contract::require_verified(state)
        .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    crate::development_sequence::require_acceptance(state)
        .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    if crate::workflow_contract::enabled(state)
        && crate::workflow_contract::has_blocking_issues(state)
            .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?
    {
        return Err(RouteError::Protocol(ProtocolError::InvalidFormat(
            "仍有未解决的阻塞问题，不能登记验收".into(),
        )));
    }
    let task_id = state.next_pending().ok_or(RouteError::NoPendingTask)?.id.clone();
    bound_submission(state, &task_id)?;
    let review = state.receipts.get(&format!("/review/{task_id}")).cloned().unwrap_or(Value::Null);
    let continuation = crate::workflow_contract::pipeline::continuation(state, &review)
        .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    state.accepted.push(task_id);
    Ok(if let Some(phase) = continuation {
        phase
    } else if state.tasks.iter().any(|task| !state.accepted.contains(&task.id)) {
        RunPhase::Execute
    } else {
        RunPhase::Done
    },
    )
}

/// Apply a bound Reviewer revision and return the input for the original
/// Worker. The caller uses its existing Worker assignment to deliver it.
pub fn route_revision(
    directory: impl AsRef<Path>,
    binding: &RunBinding,
    raw_report: &str,
) -> Result<WorkerRevision, RouteError> {
    let (_, revision) = route(
        directory.as_ref(),
        binding,
        ReportRole::Reviewer,
        raw_report,
        true,
    )?;
    Ok(revision.expect("revision action was required"))
}

fn route(
    directory: &Path,
    binding: &RunBinding,
    role: ReportRole,
    raw_report: &str,
    revision_only: bool,
) -> Result<(ReportRoute, Option<WorkerRevision>), RouteError> {
    let mut state = open_current(directory, binding)?;
    let origin = state.phase;
    let stage = match (role, state.phase) {
        (ReportRole::Worker, RunPhase::Execute) => ProtocolStage::Execute,
        (ReportRole::Reviewer, RunPhase::Review) => ProtocolStage::Review,
        (role, phase) => return Err(RouteError::UnexpectedPhase { role, phase }),
    };
    let task_id = state
        .next_pending()
        .ok_or(RouteError::NoPendingTask)?
        .id
        .clone();
    let report = parse_report(
        raw_report,
        stage,
        ExpectedBindings {
            task_id: &task_id,
            candidate_id: &binding.candidate_id,
            input_revision: &binding.input_revision,
        },
    )
    .map_err(RouteError::Protocol)?;

    let action = report.value()["action"].as_str().expect("validated action");
    let structured = crate::workflow_contract::enabled(&state);
    if role == ReportRole::Reviewer {
        crate::workflow_contract::require_verified(&state)
            .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    }
    if structured {
        crate::workflow_contract::verify_report(&state, report.value())
            .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    } else if action == "request_change" {
        return Err(RouteError::Protocol(ProtocolError::InvalidAction));
    }
    if revision_only && action != "revise" {
        return Err(RouteError::Protocol(ProtocolError::InvalidAction));
    }

    let previous_submission = if role == ReportRole::Reviewer {
        Some(bound_submission(&state, &task_id)?)
    } else {
        None
    };
    let revision = revision_only.then(|| WorkerRevision {
        binding: binding.clone(),
        task_id: task_id.clone(),
        requests: serde_json::from_value(report.value()["requests"].clone())
            .expect("validated requests"),
        previous_submission: previous_submission
            .expect("bound Reviewer submission")
            .clone(),
    });
    if role == ReportRole::Reviewer {
        state
            .receipts
            .insert(format!("/review/{task_id}"), report.value().clone());
        if structured && action == "accept" {
            crate::workflow_contract::review(&mut state, report.value())
                .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
        }
    }
    if matches!(action, "dispatch" | "replan") {
        state
            .receipts
            .insert("/execution/replan".into(), report.value().clone());
    }
    if role == ReportRole::Worker && action == "replan" {
        state.receipts.insert(crate::recovery::WORKER_REPLAN.into(), report.value().clone());
    }
    if action == "wait" {
        state.receipts.insert("/recovery/wait-source".into(),serde_json::json!({"phase":if role==ReportRole::Worker {"execute"} else {"review"},"report":report.value()}));
    }
    state.phase = match action {
        "submit" => {
            if let Some(gate) = state
                .receipts
                .get_mut(crate::agent_workflow::PUBLICATION_CHECK_GATE)
            {
                if gate["task_id"] == task_id && gate["binding"] == serde_json::json!(binding) {
                    gate["repairing"] = Value::Bool(false);
                }
            }
            state.receipts.insert(
                raw_submission_key(&task_id),
                Value::String(raw_report.into()),
            );
            state.receipts.insert(task_id, report.value().clone());
            if structured {
                RunPhase::Verify
            } else {
                RunPhase::Review
            }
        }
        "accept" => accept_current_assignment(&mut state)?,
        "request_change" if structured => {
            crate::workflow_contract::request_change(&mut state, report.value())
                .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
            state.phase
        }
        "revise" if structured => {
            crate::workflow_contract::review(&mut state, report.value())
                .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
            state.phase
        }
        "revise" => RunPhase::Execute,
        "dispatch" => RunPhase::Plan,
        "replan" => RunPhase::Recover,
        "wait" => RunPhase::Waiting,
        _ => unreachable!("validated stage action"),
    };
    let sender = match role {
        ReportRole::Worker => "Worker",
        ReportRole::Reviewer => "Reviewer",
    };
    crate::workflow_routes::transition(origin, sender, action, state.phase)
        .map_err(|error| RouteError::Protocol(ProtocolError::InvalidFormat(error)))?;
    save_run(directory, &state).map_err(RouteError::Checkpoint)?;

    let report = if state.phase == RunPhase::Review {
        ReportRoute::Review(report)
    } else {
        ReportRoute::Transition {
            phase: state.phase,
            report,
        }
    };
    Ok((report, revision))
}
