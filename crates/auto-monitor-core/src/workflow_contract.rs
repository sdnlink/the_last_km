// AM-CONTRACT FLOW-12: 根据工具结果与当前源码候选安排后继。 验收 FLOW2。
// AM-CONTRACT P5: preparation_round_key按输入、冻结版本、仓库、准备阶段生成计数键，不含候选或产物路径；may_attempt保留原重复失败门；finish_verification另记准备计数且累计rounds和预算不清零。验收REC2
// AM-CONTRACT RF-01: 用当前提案和冻结回执解析有引用的旧脚本，保留源码、解释器及变更许可边界。
//! Structured artifacts owned by the deterministic workflow coordinator.
use crate::run_checkpoint::{RunCheckpoint, RunPhase, RunTask};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const SPEC: &str = "/contract/spec";
pub(crate) const TESTS: &str = "/contract/tests";
pub(crate) const GATE: &str = "/contract/verification";
const CHANGE: &str = "/contract/change";
pub(crate) const SPEC_CHECK: &str = "/contract/spec-check";
pub(crate) const PROPOSAL: &str = "/planning/proposal";
pub(crate) const REQUIRED: &str = "/contract/required";
pub(crate) const CHECKS: &str = "/contract/checks";
pub(crate) const WORK_PLAN: &str = "/contract/work-plan";
const MAX_ISSUES: usize = 200;
#[path = "pipeline_policy.rs"]
pub(crate) mod pipeline;
#[path = "execution_configuration.rs"]
pub(crate) mod configuration;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Requirement {
    pub(crate) id: String,
    criterion_id: String,
    requirement: String,
    acceptance: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    depends_on: Vec<String>,
    pub(crate) check_ids: Vec<String>,
    #[serde(default)]
    pub(crate) precheck_ids: Vec<String>,
    #[serde(default)]
    pub(crate) green_checks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) baseline_comparisons: Vec<BaselineComparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) diff_coverage: Option<DiffCoverage>,
    #[serde(default)]
    pub(crate) red_checks: Vec<RedCheck>,
    #[serde(default)]
    pub(crate) acceptance_paths: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct DiffCoverage {
    pub(crate) check_id: String,
    pub(crate) paths: Vec<String>,
    #[serde(default = "default_coverage_threshold")]
    pub(crate) minimum_percent: u8,
}

fn default_coverage_threshold() -> u8 {
    100
}

pub(crate) fn validate_new_coverage_rules(
    state: &RunCheckpoint,
    requirements: &[Requirement],
) -> Result<(), String> {
    let mut below_threshold = requirements
        .iter()
        .filter_map(|row| {
            row.diff_coverage
                .as_ref()
                .filter(|coverage| coverage.minimum_percent < default_coverage_threshold())
                .map(|coverage| (row, coverage))
        })
        .peekable();
    if below_threshold.peek().is_none() {
        return Ok(());
    }
    let previous = match state.receipts.get(SPEC) {
        Some(spec) => serde_json::from_value::<FrozenSpec>(spec.clone())
            .map_err(|error| error.to_string())?
            .requirements,
        None => Vec::new(),
    };
    for (row, coverage) in below_threshold {
        if !previous.iter().any(|old| {
            old.id == row.id
                && old.criterion_id == row.criterion_id
                && old.diff_coverage.as_ref() == Some(coverage)
        }) {
            return Err(format!(
                "{} 新增或调整的增量行覆盖率须为 100%，请修订 diff_coverage.minimum_percent",
                row.id
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BaselineComparison {
    pub(crate) check_id: String,
    pub(crate) rule: ComparisonRule,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ComparisonRule {
    StdoutEqual,
    MetricImprovement {
        direction: MetricDirection,
        /// Minimum signed improvement in the check's units. A negative value allows a regression.
        minimum_delta: i64,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MetricDirection {
    Increase,
    Decrease,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RedCheck {
    pub(crate) check_id: String,
    pub(crate) failure_marker: String,
    #[serde(default = "one_run", skip_serializing_if = "is_one_run")]
    pub(crate) runs: u16,
    #[serde(default = "one_run", skip_serializing_if = "is_one_run")]
    pub(crate) min_failures: u16,
}

fn one_run() -> u16 {
    1
}

fn is_one_run(runs: &u16) -> bool {
    *runs == 1
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AcceptanceTest {
    pub(crate) id: String,
    pub(crate) source: String,
    #[serde(default, skip_serializing_if = "AcceptanceShell::is_posix")]
    pub(crate) shell: AcceptanceShell,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AcceptanceShell {
    #[default]
    Posix,
    #[serde(rename = "powershell")]
    PowerShell,
}

impl AcceptanceShell {
    fn is_posix(&self) -> bool {
        *self == Self::Posix
    }

    pub(crate) fn native() -> Self {
        if cfg!(windows) { Self::PowerShell } else { Self::Posix }
    }
}

pub(crate) fn acceptance_tests(report: &Value) -> Result<Vec<AcceptanceTest>, String> {
    if report["acceptance_tests"].is_null() {
        return Ok(vec![]);
    }
    let rows: Vec<AcceptanceTest> = decode(report, "acceptance_tests")?;
    let mut ids = BTreeSet::new();
    if rows.len() > 30
        || rows.iter().any(|row| {
            !is_numbered(&row.id, "A-") || !ids.insert(&row.id) || !meaningful(&row.source)
        })
    {
        return Err("验收程序最多 30 个，须使用唯一 A- 编号并提供有效的脚本内容".into());
    }
    Ok(rows)
}

pub(crate) fn replanning_tests(
    state: &RunCheckpoint,
    proposal: &Value,
    requirements: &[Requirement],
) -> Result<Vec<AcceptanceTest>, String> {
    let proposed = acceptance_tests(proposal)?;
    let Some(frozen) = state.receipts.get(TESTS) else {
        return Ok(proposed);
    };
    let previous = acceptance_tests(&json!({"acceptance_tests": frozen}))?;
    let references: BTreeSet<_> = requirements.iter()
        .flat_map(|row| row.check_ids.iter().chain(&row.precheck_ids))
        .map(|id| id.strip_suffix(":syntax").unwrap_or(id))
        .collect();
    let inherited = previous.iter().filter(|test| {
        references.contains(test.id.as_str()) && !proposed.iter().any(|item| item.id == test.id)
    });
    let mut restored: Vec<_> = inherited.cloned().collect();
    if restored.is_empty() {
        return Ok(proposed);
    }
    restored.extend(proposed);
    if restored.len() > 30 {
        return Err("包含继承脚本在内，验收程序最多 30 个".into());
    }
    let positions: BTreeMap<_, _> = previous.iter().enumerate()
        .map(|(position, test)| (test.id.as_str(), position)).collect();
    restored.sort_by_key(|test| positions.get(test.id.as_str()).copied().unwrap_or(usize::MAX));
    Ok(restored)
}

#[derive(Deserialize, Serialize)]
struct FrozenSpec {
    version: String,
    input_revision: String,
    requirements: Vec<Requirement>,
    #[serde(default)]
    acceptance_tests: Vec<AcceptanceTest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shared_interfaces: Vec<SharedInterface>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct SharedInterface {
    id: String,
    contract: String,
    requirements: Vec<String>,
}

// AM-CONTRACT DET-INTERFACE: Validate the complete shared-interface list and its references to current T numbers.
pub(crate) fn shared_interfaces(report: &Value, requirements: &[Requirement]) -> Result<Vec<SharedInterface>, String> {
    let interfaces: Vec<SharedInterface> = serde_json::from_value(report["shared_interfaces"].clone())
        .map_err(|_| "shared_interfaces 须为数组，每项填写 id、contract 和 requirements，无共享接口时填 []")?;
    let numbers: BTreeSet<_> = requirements.iter().map(|row| requirement_number(&row.id)).collect();
    let mut ids = BTreeSet::new();
    if interfaces.len() > 200 || interfaces.iter().any(|interface| {
        interface.id.is_empty() || interface.id.len() > 64
            || !interface.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            || !ids.insert(&interface.id) || !meaningful(&interface.contract)
            || interface.requirements.len() < 2
            || interface.requirements.iter().collect::<BTreeSet<_>>().len() != interface.requirements.len()
            || !interface.requirements.iter().all(|id| numbers.contains(id))
    }) {
        return Err("共享接口须使用唯一编号、非空契约和至少两个不同的当前 T 编号".into());
    }
    Ok(interfaces)
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Severity {
    Blocker,
    Major,
    Minor,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Open,
    FixPlanned,
    FixSubmitted,
    // Historical state; may only close with an explicit, verified decision.
    Fixed,
    Disputed,
    Wontfix,
    Resolved,
    Superseded,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Issue {
    id: String,
    ref_requirement: Option<String>,
    severity: Severity,
    evidence: String,
    status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<FindingKind>,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum FindingKind {
    Logic, Test, Spec, Security, Perf, Style, Other,
}

impl Issue {
    fn same_finding(&self, other: &Self) -> bool {
        self.file.is_some() && self.kind.is_some() && self.file == other.file
            && self.kind == other.kind && self.ref_requirement == other.ref_requirement
    }
    fn terminal(&self) -> bool {
        matches!(
            self.status,
            Status::Wontfix | Status::Resolved | Status::Superseded
        )
    }

    fn blocking(&self) -> bool {
        !self.terminal() && self.severity != Severity::Minor
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    ref_requirement: String,
    implementation: String,
    verification: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Response {
    id: String,
    decision: ResponseDecision,
    evidence: String,
    #[serde(default)]
    execution_status: Option<FixExecutionStatus>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum FixExecutionStatus {
    Planned,
    Applied,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueClosure {
    id: String,
    evidence: String,
    candidate_tree: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ResponseDecision {
    Fix,
    Dispute,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ruling {
    id: String,
    decision: RulingDecision,
    reason: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum RulingDecision {
    Fix,
    Wontfix,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ChangeRuling {
    approved: bool,
    reason: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ChangeRequest {
    ref_requirements: BTreeSet<String>,
    change: String,
    reason: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArbitrationCheck {
    pub(crate) issue_id: String,
    pub(crate) check_id: String,
}

#[derive(Default, Deserialize, Serialize)]
struct Ledger {
    issues: BTreeMap<String, Issue>,
    responses: BTreeMap<String, Response>,
    rulings: BTreeMap<String, Ruling>,
    #[serde(default)]
    rounds: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    preparation_rounds: BTreeMap<String, u8>,
    #[serde(default)]
    previous_blockers: Option<usize>,
    #[serde(default)]
    stalled: u8,
    #[serde(default)]
    escalated: BTreeSet<String>,
    #[serde(default)]
    arbitration_return: Option<RunPhase>,
    #[serde(default)]
    gate_failure_signature: Option<String>,
    #[serde(default)]
    repeated_gate_failures: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_check: Option<ArbitrationCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    arbitration_checks: Vec<Value>,
    #[serde(default)]
    rejected_requirements: BTreeSet<String>,
}

fn decode<T: DeserializeOwned>(value: &Value, field: &str) -> Result<T, String> {
    serde_json::from_value(value[field].clone()).map_err(|error| format!("{field} 无效：{error}"))
}

pub(crate) fn is_numbered(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix).is_some_and(|suffix| {
        suffix
            .as_bytes()
            .first()
            .is_some_and(|byte| matches!(byte, b'1'..=b'9'))
            && suffix.bytes().all(|byte| byte.is_ascii_digit())
            && suffix.len() <= 9
    })
}

fn meaningful(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 8000 && !text.contains('\0')
}

pub(crate) fn enabled(state: &RunCheckpoint) -> bool {
    state
        .receipts
        .get(SPEC)
        .is_some_and(|spec| spec["input_revision"] == state.binding.input_revision)
}

pub(crate) fn context_for_approval(state: &RunCheckpoint) -> Value {
    json!({
        "spec":state.receipts.get(SPEC),
        "checks":state.receipts.get(CHECKS),
        "coverage_collectors":state.receipts.get("/contract/coverage-collectors")
    })
}

pub(crate) fn planning_spec(state: &RunCheckpoint) -> Option<&Value> {
    state
        .receipts
        .get(WORK_PLAN)
        .filter(|receipt| receipt["input_revision"] == state.binding.input_revision)
}

// AM-CONTRACT RSF-02: 指出 spec 数组和逐条 acceptance 字符串的类型错误。
pub(crate) fn draft(report: &Value) -> Result<Option<Vec<Requirement>>, String> {
    if report["spec"].is_null() {
        return Ok(None);
    }
    let rows = report["spec"].as_array().ok_or("spec 须为 JSON 数组")?;
    for (index, row) in rows.iter().enumerate() {
        if row.is_object() && !row["acceptance"].is_string() {
            return Err(format!("spec[{index}].acceptance 须为字符串，多条条件写在同一字符串内"));
        }
    }
    let requirements: Vec<Requirement> = decode(report, "spec")?;
    let mut ids = BTreeSet::new();
    if requirements.is_empty() || requirements.len() > 200 {
        return Err("spec 须包含 1–200 条需求".into());
    }
    for row in &requirements {
        if !is_numbered(&row.id, "R")
            || !ids.insert(&row.id)
            || !meaningful(&row.requirement)
            || !meaningful(&row.acceptance)
            || row.criterion_id.is_empty()
            || row.check_ids.len() > 30
            || row.check_ids.iter().collect::<BTreeSet<_>>().len() != row.check_ids.len()
            || row.precheck_ids.len() > 30
            || row.green_checks.len() > 30
            || row
                .green_checks
                .iter()
                .any(|id| !row.check_ids.contains(id))
            || row.baseline_comparisons.len() > 30
            || row
                .baseline_comparisons
                .iter()
                .any(|comparison| !row.green_checks.contains(&comparison.check_id))
            || row
                .baseline_comparisons
                .iter()
                .map(|comparison| &comparison.check_id)
                .collect::<BTreeSet<_>>()
                .len()
                != row.baseline_comparisons.len()
            || row.red_checks.len() > 30
            || row.acceptance_paths.len() > 30
            || row.diff_coverage.as_ref().is_some_and(|coverage| {
                !row.check_ids.contains(&coverage.check_id)
                    || !(1..=100).contains(&coverage.minimum_percent)
                    || coverage.paths.is_empty()
                    || coverage.paths.len() > 30
                    || coverage.paths.iter().any(|path| {
                        path.len() > 2000
                            || path.contains(['\0', '\n', '\r', '\\', ':'])
                            || path
                                .split('/')
                                .any(|part| matches!(part, "" | "." | ".." | ".git"))
                    })
            })
            || row.red_checks.iter().any(|check| {
                !row.check_ids.contains(&check.check_id)
                    || !meaningful(&check.failure_marker)
                    || !(1..=200).contains(&check.runs)
                    || !(1..=check.runs).contains(&check.min_failures)
            })
        {
            return Err(format!(
                "冻结需求 {} 须有唯一 R 编号、验收标准和有效检查编号",
                row.id
            ));
        }
    }
    validate_requirement_dependencies(&requirements)?;
    Ok(Some(requirements))
}

// AM-CONTRACT DEP-01: 从已校验的 Reviewer R 编号派生对应的需求 T 编号；验收 DEP1。
pub(crate) fn requirement_number(id: &str) -> String {
    format!("T-{}", id.trim_start_matches('R'))
}

// AM-CONTRACT DEP-02: 只读校验 Reviewer 需求的依赖图和依赖涉及的验收映射；验收 DEP1。
fn validate_requirement_dependencies(requirements: &[Requirement]) -> Result<(), String> {
    let mut rows = Vec::with_capacity(requirements.len());
    let mut connected = BTreeSet::new();
    for row in requirements {
        let number = requirement_number(&row.id);
        if !row.depends_on.is_empty() {
            if row.depends_on.iter().collect::<BTreeSet<_>>().len() != row.depends_on.len() {
                return Err(format!("需求 {number} 的 depends_on 包含重复编号"));
            }
            connected.insert(number.clone());
            connected.extend(row.depends_on.iter().cloned());
        }
        rows.push(json!({"id": number, "depends_on": row.depends_on}));
    }
    if connected.is_empty() {
        return Ok(());
    }
    crate::planning::order_plan(&rows, &BTreeSet::new())
        .map_err(|error| format!("Reviewer 需求依赖无效：{error}"))?;
    Ok(())
}

// AM-CONTRACT DEP-03: 只读合并已接收与待派合同，检查 Reviewer 要求的业务前置；验收 DEP2。
pub(crate) fn validate_assignment_dependencies(
    state: &RunCheckpoint,
    pending: &[Value],
) -> Result<(), String> {
    let Some(spec) = state.receipts.get(SPEC).filter(|_| enabled(state)) else {
        return Ok(());
    };
    let requirements = draft(&json!({"spec": spec["requirements"]}))?
        .ok_or("缺少已冻结的 Reviewer 需求")?;
    if requirements.iter().all(|row| row.depends_on.is_empty()) {
        return Ok(());
    }
    let requirements: BTreeMap<_, _> = requirements
        .iter()
        .map(|row| (requirement_number(&row.id), row))
        .collect();
    let accepted: Vec<_> = state
        .tasks
        .iter()
        .filter(|task| state.accepted.contains(&task.id))
        .map(|task| json!(task))
        .collect();
    let tasks: BTreeMap<_, _> = accepted
        .iter()
        .chain(pending)
        .filter_map(|task| task["id"].as_str().map(|id| (id, task)))
        .collect();
    let is_business = |task: &Value| {
        task["development_stage"].as_str().is_none_or(|stage| {
            !crate::development_sequence::PREPARATION.contains(&stage)
        })
    };
    let covers = |task: &Value, number: &str, row: &Requirement| {
        task["requirement_number"].as_str().is_none_or(|target| target == number)
            && task_ids(task, "criterion_ids").any(|criterion| criterion == row.criterion_id)
    };
    let mut predecessors: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (&id, task) in &tasks {
        if is_business(task) && task["delivery_scope"] != "requirement" {
            for (number, row) in &requirements {
                if covers(task, number, row) {
                    predecessors.entry(number).or_default().push(id);
                }
            }
        }
    }
    for task in pending.iter().filter(|task| is_business(task)) {
        let id = task["id"].as_str().ok_or("派单缺少编号")?;
        let mut preceding = BTreeSet::from([id]);
        collect_assignment_ancestors(task, &tasks, &mut preceding);
        preceding.remove(id);
        for (number, row) in &requirements {
            if !covers(task, number, row) {
                continue;
            }
            for dependency in &row.depends_on {
                if predecessors
                    .get(dependency)
                    .is_none_or(|ids| !ids.iter().all(|id| preceding.contains(id)))
                {
                    return Err(format!(
                        "派单 {id} 覆盖 {number}，须通过 depends_on 等待前置需求 {dependency} 的业务派单"
                    ));
                }
            }
        }
    }
    Ok(())
}

// AM-CONTRACT DEP-05: 沿已展开派单的前置边收集可达编号，重复边和环只访问一次。
fn collect_assignment_ancestors<'a>(
    task: &'a Value,
    tasks: &BTreeMap<&str, &'a Value>,
    ancestors: &mut BTreeSet<&'a str>,
) {
    for id in task_ids(task, "depends_on") {
        if let Some(parent) = tasks.get(id).filter(|_| ancestors.insert(id)) {
            collect_assignment_ancestors(parent, tasks, ancestors);
        }
    }
}

// AM-CONTRACT DEP-04: 只读迭代已解析派单的字符串编号。
fn task_ids<'a>(task: &'a Value, field: &str) -> impl Iterator<Item = &'a str> {
    task[field].as_array().into_iter().flatten().filter_map(Value::as_str)
}

pub(crate) fn has_baseline_checks(proposal: &Value) -> bool {
    proposal["spec"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|row| {
            row["red_checks"]
                .as_array()
                .is_some_and(|checks| !checks.is_empty())
                || row["green_checks"]
                    .as_array()
                    .is_some_and(|checks| !checks.is_empty())
        })
}

pub(crate) fn freeze(state: &mut RunCheckpoint, proposal: &Value) -> Result<(), String> {
    validate_revalidation_scope(state)?;
    let Some(requirements) = draft(proposal)? else {
        if enabled(state) || state.receipts.contains_key(REQUIRED) {
            return Err("已经冻结的工作流重新规划时仍须提供结构化 spec".into());
        }
        return Ok(());
    };
    let criteria: BTreeSet<_> = state.tasks.iter().flat_map(criteria).collect();
    let specified: BTreeSet<_> = requirements
        .iter()
        .map(|row| row.criterion_id.as_str())
        .collect();
    if criteria != specified {
        return Err("结构化 spec 的 criterion_id 必须覆盖派单验收标准，且只能引用已有标准".into());
    }
    let tests = if planning_spec(state).is_some() {
        acceptance_tests(&json!({"acceptance_tests":state.receipts.get(TESTS)}))?
    } else {
        replanning_tests(state, proposal, &requirements)?
    };
    freeze_requirements(state, requirements, tests)
}

fn validate_revalidation_scope(state: &RunCheckpoint) -> Result<(), String> {
    let Some(pending) = state
        .receipts
        .get("/contract/revalidation")
        .and_then(|row| row["pending"].as_object())
    else {
        return Ok(());
    };
    let remaining: BTreeSet<_> = state
        .tasks
        .iter()
        .filter(|task| !state.accepted.contains(&task.id))
        .flat_map(criteria)
        .collect();
    if pending.values().any(|ids| {
        ids.as_array().is_none_or(|ids| {
            ids.iter()
                .any(|id| id.as_str().is_none_or(|id| !remaining.contains(id)))
        })
    }) {
        return Err("计划不能删除或缩小已失效验收标准的复验派单".into());
    }
    Ok(())
}

pub(crate) fn freeze_requirements(
    state: &mut RunCheckpoint,
    requirements: Vec<Requirement>,
    tests: Vec<AcceptanceTest>,
) -> Result<(), String> {
    let interfaces = state.receipts.get(SPEC).and_then(|spec| spec.get("shared_interfaces"))
        .map(|value| serde_json::from_value(value.clone()).map_err(|error| error.to_string()))
        .transpose()?.unwrap_or_default();
    freeze_requirements_with_interfaces(state, requirements, tests, interfaces)
}

pub(crate) fn freeze_requirements_with_interfaces(
    state: &mut RunCheckpoint,
    requirements: Vec<Requirement>,
    tests: Vec<AcceptanceTest>,
    shared_interfaces: Vec<SharedInterface>,
) -> Result<(), String> {
    let previous = state.receipts.get(SPEC);
    let revised_input =
        previous.is_some_and(|old| old["input_revision"] != state.binding.input_revision);
    let approved_change = enabled(state)
        && state
            .receipts
            .get(CHANGE)
            .is_some_and(|change| change["ruling"]["approved"] == true);
    let mut affected = if approved_change {
        changed_requirements(state, &requirements, &tests)?
    } else {
        revised_requirements(state, &requirements, &tests)?
    };
    let previous_interfaces: Vec<SharedInterface> = previous.and_then(|spec| spec.get("shared_interfaces"))
        .map(|value| serde_json::from_value(value.clone()).map_err(|error| error.to_string()))
        .transpose()?.unwrap_or_default();
    if previous.is_some() && previous_interfaces != shared_interfaces {
        let changed: BTreeSet<_> = previous_interfaces.iter().chain(&shared_interfaces)
            .filter(|interface| previous_interfaces.iter().find(|old| old.id == interface.id)
                != shared_interfaces.iter().find(|new| new.id == interface.id))
            .flat_map(|interface| interface.requirements.iter().map(|id| id.replacen("T-", "R", 1)))
            .collect();
        if let Some(affected) = &mut affected {
            if approved_change && !changed.is_subset(affected) {
                return Err("共享接口更改涉及未获变更批准的需求".into());
            }
            affected.extend(changed);
        } else {
            return Err("已冻结的共享接口须经过需求变更流程后更新".into());
        }
    }
    if enabled(state)
        && !approved_change
        && previous.is_some_and(|spec| {
            spec["requirements"] != json!(requirements)
                || spec
                    .get("acceptance_tests")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                    != json!(tests).as_array().unwrap().clone()
        })
    {
        return Err("冻结需求的修改须经 Referee 批准".into());
    }
    let mut binding = json!([state.binding.input_revision, requirements, tests]);
    if !shared_interfaces.is_empty() {
        binding.as_array_mut().expect("spec binding array").push(json!(shared_interfaces));
    }
    let version = crate::execution_evidence::digest(binding.to_string().as_bytes());
    let spec = FrozenSpec {
        version,
        input_revision: state.binding.input_revision.clone(),
        requirements,
        acceptance_tests: tests,
        shared_interfaces,
    };
    if let Some(affected) = affected {
        migrate_changed_spec(state, &spec, &affected)?;
    }
    let version_key = format!("{SPEC}/{}", spec.version);
    state.receipts.insert(version_key, json!(spec));
    state.receipts.insert(SPEC.into(), json!(spec));
    state
        .receipts
        .insert(TESTS.into(), json!(spec.acceptance_tests));
    if approved_change || revised_input {
        if let Some(change) = state.receipts.remove(CHANGE) {
            state
                .receipts
                .insert(format!("{CHANGE}/{}", spec.version), change);
        }
    }
    Ok(())
}

pub(crate) fn revised_requirements(
    state: &RunCheckpoint,
    requirements: &[Requirement],
    tests: &[AcceptanceTest],
) -> Result<Option<BTreeSet<String>>, String> {
    let Some(previous) = state
        .receipts
        .get(SPEC)
        .filter(|old| old["input_revision"] != state.binding.input_revision)
    else {
        return Ok(None);
    };
    let old: FrozenSpec =
        serde_json::from_value(previous.clone()).map_err(|error| error.to_string())?;
    let mut affected = BTreeSet::new();
    for row in old.requirements.iter().chain(requirements) {
        let before = old.requirements.iter().find(|before| before.id == row.id);
        let after = requirements.iter().find(|after| after.id == row.id);
        if json!(before) != json!(after) {
            affected.insert(row.id.clone());
        }
    }
    let changed_tests: BTreeSet<_> = old
        .acceptance_tests
        .iter()
        .chain(tests)
        .filter(|test| {
            old.acceptance_tests
                .iter()
                .find(|row| row.id == test.id)
                != tests
                    .iter()
                    .find(|row| row.id == test.id)
        })
        .map(|test| test.id.as_str())
        .collect();
    for row in old.requirements.iter().chain(requirements) {
        if row
            .check_ids
            .iter()
            .chain(&row.precheck_ids)
            .any(|id| changed_tests.contains(id.strip_suffix(":syntax").unwrap_or(id)))
        {
            affected.insert(row.id.clone());
        }
    }
    Ok(Some(affected))
}

fn migrate_changed_spec(
    state: &mut RunCheckpoint,
    spec: &FrozenSpec,
    affected: &BTreeSet<String>,
) -> Result<(), String> {
    let previous: FrozenSpec =
        serde_json::from_value(state.receipts[SPEC].clone()).map_err(|error| error.to_string())?;
    let criteria: BTreeSet<String> = previous
        .requirements
        .iter()
        .chain(&spec.requirements)
        .filter(|row| affected.contains(&row.id))
        .map(|row| row.criterion_id.clone())
        .collect();
    let previous_prefix = format!("/contract/issues/{}/", previous.input_revision);
    let current_prefix = format!("/contract/issues/{}/", state.binding.input_revision);
    let keys: Vec<_> = state
        .receipts
        .keys()
        .filter(|key| key.starts_with(&previous_prefix))
        .cloned()
        .collect();
    // Validate the entire migration before changing any receipt.
    let mut migrated = Vec::new();
    for key in keys {
        let original = state.receipts[&key].clone();
        let mut ledger: Ledger =
            serde_json::from_value(original.clone()).map_err(|error| error.to_string())?;
        let changed_ids: BTreeSet<_> = ledger
            .issues
            .iter()
            .filter(|(_, issue)| {
                issue
                    .ref_requirement
                    .as_ref()
                    .is_some_and(|id| affected.contains(id))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &changed_ids {
            ledger.issues.get_mut(id).unwrap().status = Status::Superseded;
        }
        ledger.responses.retain(|id, _| !changed_ids.contains(id));
        ledger.rulings.retain(|id, _| !changed_ids.contains(id));
        let task_id = key.strip_prefix(&previous_prefix).unwrap();
        if previous.input_revision != state.binding.input_revision
            && (!changed_ids.is_empty()
                || state.tasks.iter().any(|task| {
                    task.id == task_id && self::criteria(task).any(|id| criteria.contains(id))
                }))
        {
            ledger.previous_blockers = None;
            ledger.stalled = 0;
            ledger.gate_failure_signature = None;
            ledger.repeated_gate_failures = 0;
        }
        ledger.escalated.clear();
        ledger.pending_check = None;
        ledger.arbitration_checks.clear();
        ledger.arbitration_return = None;
        let target = format!("{current_prefix}{task_id}");
        if target != key && state.receipts.contains_key(&target) {
            return Err("输入版本迁移存在重复问题台账，保留现场等待核对".into());
        }
        migrated.push((key, target, original, json!(ledger)));
    }
    let mut invalidated = BTreeMap::<String, BTreeSet<String>>::new();
    if let Some(nodes) = state
        .receipts
        .get("/contract/revalidation")
        .and_then(|r| r["pending"].as_object())
    {
        for (id, value) in nodes {
            invalidated.insert(
                id.clone(),
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?,
            );
        }
    }
    for task in &state.tasks {
        let affected_criteria: BTreeSet<_> = self::criteria(task)
            .filter(|id| criteria.contains(*id))
            .map(str::to_owned)
            .collect();
        if state.accepted.contains(&task.id) && !affected_criteria.is_empty() {
            invalidated
                .entry(task.id.clone())
                .or_default()
                .extend(affected_criteria);
        }
        if state.accepted.contains(&task.id)
            && task
                .depends_on
                .iter()
                .any(|id| invalidated.contains_key(id))
        {
            invalidated
                .entry(task.id.clone())
                .or_default()
                .extend(self::criteria(task).map(str::to_owned));
        }
    }
    // Accepted history is immutable. The remaining plan must revalidate these
    // criteria rather than silently treating the old acceptance as current.
    let remaining: BTreeSet<_> = state
        .tasks
        .iter()
        .filter(|task| !state.accepted.contains(&task.id))
        .flat_map(self::criteria)
        .map(str::to_owned)
        .collect();
    // In the structured workflow, Reviewer freezes the revised spec before
    // Worker drafts assignments. Coverage validates the replacement plan.
    let awaiting_assignments = state.receipts.contains_key(REQUIRED)
        && matches!(state.phase, RunPhase::Plan | RunPhase::SpecCheck);
    if !awaiting_assignments
        && invalidated
            .values()
            .flatten()
            .any(|id| !remaining.contains(id))
    {
        return Err(
            "变更涉及已验收标准，剩余计划须包含对应的新版本验证；历史接收记录保持不变".into(),
        );
    }
    for (key, target, old, new) in migrated {
        state.receipts.insert(
            format!("/contract/issues-history/{}/{key}", previous.version),
            old,
        );
        state.receipts.insert(target, new);
    }
    state.receipts.remove(GATE);
    state.receipts.remove("/publication/integration");
    state.receipts.insert(
        "/contract/revalidation".into(),
        json!({"spec_version":spec.version,"pending":invalidated,"affected_requirements":affected}),
    );
    Ok(())
}

pub(crate) fn changed_requirements(
    state: &RunCheckpoint,
    requirements: &[Requirement],
    tests: &[AcceptanceTest],
) -> Result<Option<BTreeSet<String>>, String> {
    let Some(change) = state.receipts.get(CHANGE).filter(|change| {
        enabled(state) && change["ruling"]["approved"] == true && change["request"].is_object()
    }) else {
        return Ok(None);
    };
    let request: ChangeRequest = decode(change, "request")?;
    let previous: FrozenSpec =
        serde_json::from_value(state.receipts[SPEC].clone()).map_err(|error| error.to_string())?;
    let allowed_criteria: BTreeSet<_> = previous
        .requirements
        .iter()
        .filter(|row| request.ref_requirements.contains(&row.id))
        .map(|row| &row.criterion_id)
        .collect();
    let before: BTreeMap<_, _> = previous
        .requirements
        .iter()
        .map(|row| (&row.id, row))
        .collect();
    let after: BTreeMap<_, _> = requirements.iter().map(|row| (&row.id, row)).collect();
    let mut affected = request.ref_requirements;
    for (id, row) in &before {
        if !affected.contains(*id) && after.get(id).is_none_or(|new| json!(new) != json!(row)) {
            return Err(format!("需求 {id} 超出已批准的变更范围"));
        }
    }
    for (id, row) in &after {
        if !before.contains_key(id) || affected.contains(*id) {
            if !allowed_criteria.contains(&row.criterion_id) {
                return Err(format!("新增需求 {id} 超出已批准的验收范围"));
            }
            affected.insert((*id).clone());
        }
    }
    let old_tests: BTreeMap<_, _> = previous
        .acceptance_tests
        .iter()
        .map(|test| (test.id.as_str(), test))
        .collect();
    let new_tests: BTreeMap<_, _> = tests
        .iter()
        .map(|test| (test.id.as_str(), test))
        .collect();
    let checks_for = |scope: bool| {
        previous
            .requirements
            .iter()
            .chain(requirements)
            .filter(|row| affected.contains(&row.id) == scope)
            .flat_map(|row| row.check_ids.iter().chain(&row.precheck_ids))
            .map(|id| id.strip_suffix(":syntax").unwrap_or(id).to_owned())
            .collect::<BTreeSet<_>>()
    };
    let editable_checks = checks_for(true);
    let retained_checks = checks_for(false);
    for id in old_tests.keys().chain(new_tests.keys()).copied() {
        if old_tests.get(id) != new_tests.get(id)
            && (!editable_checks.contains(id) || retained_checks.contains(id))
        {
            return Err(format!("验收测试 {id} 超出已批准的变更范围"));
        }
    }
    if json!(before) == json!(after) && old_tests == new_tests {
        return Err("新需求版本须包含已批准的实际变更".into());
    }
    Ok(Some(affected))
}

fn criteria(task: &RunTask) -> impl Iterator<Item = &str> {
    task.contract
        .get("criterion_ids")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

pub(crate) fn requirements_for(
    state: &RunCheckpoint,
    task: &RunTask,
) -> Result<Vec<Requirement>, String> {
    let scope: BTreeSet<_> = criteria(task).collect();
    let number = task.contract.get("requirement_number").and_then(Value::as_str);
    Ok(frozen_requirements(state)?
        .into_iter()
        .filter(|row| scope.contains(row.criterion_id.as_str())
            && number.is_none_or(|number| requirement_number(&row.id) == number))
        .collect())
}

/// Intermediate milestones run their declared checks; final requirement delivery
/// keeps the complete frozen contract. Coverage rules remain bound to source changes.
pub(crate) fn verification_requirements(
    state: &RunCheckpoint,
    task: &RunTask,
) -> Result<Vec<Requirement>, String> {
    let mut requirements = requirements_for(state, task)?;
    if matches!(task.contract.get("delivery_scope").and_then(Value::as_str), Some("module"))
        || crate::development_sequence::preparing(task) {
        let scope: BTreeSet<_> = ["check_ids", "publication_check_ids"].iter()
            .flat_map(|field| task.contract.get(*field).and_then(Value::as_array).into_iter().flatten())
            .filter_map(Value::as_str).collect();
        if !scope.is_empty() {
            for row in &mut requirements {
                row.check_ids.retain(|id| scope.contains(id.as_str()));
                row.precheck_ids.retain(|id| scope.contains(id.as_str()));
                row.green_checks.retain(|id| scope.contains(id.as_str()));
                row.red_checks.retain(|check| scope.contains(check.check_id.as_str()));
                row.baseline_comparisons.retain(|check| scope.contains(check.check_id.as_str()));
                if crate::development_sequence::preparing(task) {
                    row.diff_coverage = None;
                }
            }
        }
    }
    Ok(requirements)
}

/// Recheck a saved candidate once when an older coordinator applied only future
/// business gates to a preparation milestone. Keep the failed observation and budget.
pub(crate) fn recheck_staged_candidate(state: &mut RunCheckpoint) -> Result<bool, String> {
    if state.phase != RunPhase::Execute || !enabled(state) { return Ok(false); }
    let Some(task) = state.next_pending() else { return Ok(false); };
    let preparation = crate::development_sequence::preparing(task);
    if task.contract.get("delivery_scope").and_then(Value::as_str) != Some("module") && !preparation { return Ok(false); }
    let Some(gate) = state.receipts.get(GATE) else { return Ok(false); };
    let repository=task.contract.get("repository").and_then(Value::as_str).unwrap_or("main");
    let checked_candidate=gate["tree"].as_str().map(|tree|if repository=="main" {tree.to_owned()} else {format!("{repository}:{tree}")});
    if gate["passed"] != false || gate["task_id"] != task.id || gate["spec_version"] != *version(state)
        || gate["binding"]["run_id"] != state.binding.run_id
        || gate["binding"]["input_revision"] != state.binding.input_revision
        || gate.get("repository").is_some_and(|value|value!=repository)
        || (gate["binding"]["candidate_id"] != state.binding.candidate_id
            && checked_candidate.as_deref()!=Some(state.binding.candidate_id.as_str())) { return Ok(false); }
    let failed: BTreeSet<_> = gate["checks"].as_array().into_iter().flatten()
        .filter(|row| row["passed"] != true).filter_map(|row|row["check_id"].as_str()).collect();
    let scoped = verification_requirements(state, task)?;
    let active: BTreeSet<_> = scoped.iter().flat_map(|row| row.check_ids.iter().map(String::as_str))
        .chain(scoped.iter().filter_map(|row|row.diff_coverage.as_ref().map(|rule|rule.check_id.as_str()))).collect();
    let frozen = requirements_for(state, task)?;
    let all: BTreeSet<_> = frozen.iter().flat_map(|row| row.check_ids.iter().map(String::as_str)).collect();
    let legacy_scope = preparation && gate.get("cumulative_checks").is_none();
    if failed.is_empty() || failed.iter().any(|id| {
        if legacy_scope && matches!(*id, "git-diff-check" | "change-size") { return false; }
        active.contains(*id) || !all.contains(*id)
    }) { return Ok(false); }
    let obsolete: BTreeSet<_> = failed.iter().map(|id|format!("gate:{id}")).collect();
    let previous = gate.clone();let key=ledger_key(state)?;let mut history=ledger(state)?;
    for issue in history.issues.values_mut().filter(|issue|obsolete.iter().any(|id|issue.id==*id || issue.id.starts_with(&format!("{id}:")))) { issue.status=Status::Superseded; }
    let digest=crate::execution_evidence::digest(previous.to_string().as_bytes());
    state.receipts.insert(format!("/contract/verification-history/{digest}"),previous);
    state.receipts.insert(key,json!(history));state.phase=RunPhase::Verify;
    Ok(true)
}

pub(crate) fn frozen_requirements(state: &RunCheckpoint) -> Result<Vec<Requirement>, String> {
    let spec: FrozenSpec =
        serde_json::from_value(state.receipts[SPEC].clone()).map_err(|e| e.to_string())?;
    Ok(spec.requirements)
}

pub(crate) fn acceptance_paths(state: &RunCheckpoint) -> Vec<String> {
    if !enabled(state) {
        return vec![];
    }
    state.receipts[SPEC]["requirements"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|row| {
            row["acceptance_paths"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
        })
        .map(str::to_owned)
        .collect()
}

fn ledger_key(state: &RunCheckpoint) -> Result<String, String> {
    let task = state.next_pending().ok_or("缺少当前派单")?;
    Ok(format!(
        "/contract/issues/{}/{}",
        state.binding.input_revision, task.id
    ))
}

fn ledger(state: &RunCheckpoint) -> Result<Ledger, String> {
    state
        .receipts
        .get(&ledger_key(state)?)
        .map(|value| serde_json::from_value(value.clone()).map_err(|e| e.to_string()))
        .unwrap_or_else(|| Ok(Ledger::default()))
}

pub(crate) fn version(state: &RunCheckpoint) -> &Value {
    state
        .receipts
        .get(SPEC)
        .map(|spec| &spec["version"])
        .unwrap_or(&Value::Null)
}

pub(crate) fn verify_report(state: &RunCheckpoint, report: &Value) -> Result<(), String> {
    if report["spec_version"] != *version(state) {
        return Err("报告须原样返回冻结的 spec_version".into());
    }
    if state.phase == RunPhase::Review {
        require_verified(state)?;
    }
    let task = state.next_pending().ok_or("缺少当前派单")?;
    let requirements = requirements_for(state, task)?;
    let known: BTreeSet<_> = requirements.iter().map(|row| row.id.as_str()).collect();
    if state.phase == RunPhase::Execute {
        if !matches!(
            report["action"].as_str(),
            Some("submit" | "wait" | "replan" | "request_change")
        ) {
            return Err("执行阶段须返回 submit、wait、replan 或 request_change；修改冻结需求须通过变更请求".into());
        }
        if report["action"] == "replan" && !report["spec"].is_null()
            && report["spec"] != state.receipts[SPEC]["requirements"] {
            return Err("重排只能调整剩余派单，修改冻结需求须通过变更请求".into());
        }
        if report["action"] == "submit" {
            let claims: Vec<Claim> = decode(report, "claims")?;
            let reported: BTreeSet<_> = claims
                .iter()
                .map(|claim| claim.ref_requirement.as_str())
                .collect();
            if known != reported
                || claims.len() != reported.len()
                || claims.iter().any(|claim| {
                    !meaningful(&claim.implementation) || !meaningful(&claim.verification)
                })
            {
                return Err(
                    "Worker 须为派单内每条需求提供唯一 claim，包含实现位置及验证依据".into(),
                );
            }
        }
    }
    if state.phase == RunPhase::Review && report["action"] == "dispatch" {
        return Err("冻结需求只接受结构化 issues 或提交变更请求".into());
    }
    Ok(())
}

pub(crate) fn verified(state: &RunCheckpoint) -> bool {
    state.next_pending().is_some_and(|task| {
        state.receipts.get(GATE).is_some_and(|gate| {
            gate["passed"] == true
                && gate["task_id"] == task.id
                && gate["binding"] == json!(state.binding)
                && gate["spec_version"] == *version(state)
        })
    })
}

/// Enforce the objective gate at shared boundaries, including restored routes.
pub(crate) fn require_verified(state: &RunCheckpoint) -> Result<(), String> {
    if (state.receipts.contains_key(SPEC) || state.receipts.contains_key(REQUIRED))
        && (!enabled(state) || !verified(state))
    {
        return Err("缺少与当前冻结需求、派单和候选绑定的通过检查，不能进入审查或登记验收".into());
    }
    Ok(())
}

fn preparation_round_key(state: &RunCheckpoint) -> Option<String> {
    let task = state.next_pending()?;
    crate::development_sequence::preparing(task).then(|| crate::execution_evidence::digest(json!([
        state.binding.input_revision, version(state), task.contract.get("repository").and_then(Value::as_str).unwrap_or("main"),
        task.contract.get("development_stage")
    ]).to_string().as_bytes()))
}

pub(crate) fn may_attempt(state: &RunCheckpoint, round_limit: u8) -> Result<bool, String> {
    let ledger = ledger(state)?;
    let rounds = preparation_round_key(state).map_or(ledger.rounds, |key| ledger.preparation_rounds.get(&key).copied().unwrap_or(0));
    Ok(rounds < round_limit && ledger.repeated_gate_failures < 3)
}

pub(crate) fn has_blocking_issues(state: &RunCheckpoint) -> Result<bool, String> {
    Ok(ledger(state)?.issues.values().any(Issue::blocking))
}

pub(crate) fn finish_verification(state: &mut RunCheckpoint, result: Value) -> Result<(), String> {
    // Rebuilding a damaged publication receipt on the same audited tree is
    // not a Worker retry. A failed replacement still enters ordinary rework.
    if crate::agent_workflow::delivery::is_objective_refresh(state, &result) {
        state.receipts.insert(GATE.into(), result);
        state.phase = crate::workflow_routes::transition(RunPhase::Verify, "Tool", "pass", RunPhase::Review)?;
        return Ok(());
    }
    let key = ledger_key(state)?;
    let mut ledger = ledger(state)?;
    ledger.rounds += 1;
    if let Some(stage) = preparation_round_key(state) {
        *ledger.preparation_rounds.entry(stage).or_default() += 1;
    }
    let passed = result["passed"] == true;
    let task = state.next_pending().ok_or("缺少当前派单")?;
    let requirements = requirements_for(state, task)?;
    if passed {
        ledger.repeated_gate_failures = 0;
        ledger.gate_failure_signature = None;
        for (id, issue) in &mut ledger.issues {
            if id.starts_with("gate:") && issue.status != Status::Superseded {
                issue.status = Status::Resolved;
            } else if matches!(issue.status, Status::FixPlanned | Status::Fixed) {
                issue.status = Status::FixSubmitted;
            }
        }
    } else {
        let failed: Vec<_> = result["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["passed"] != true)
            .map(|row| {
                json!([
                    row["check_id"],
                    row["exit_code"],
                    row["failure_digest"],
                    row["detail"]
                ])
            })
            .collect();
        let signature = crate::execution_evidence::digest(json!(failed).to_string().as_bytes());
        ledger.repeated_gate_failures =
            if ledger.gate_failure_signature.as_ref() == Some(&signature) {
                ledger.repeated_gate_failures + 1
            } else {
                1
            };
        ledger.gate_failure_signature = Some(signature);
    }
    for row in result["checks"].as_array().into_iter().flatten() {
        let Some(check) = row["check_id"].as_str() else {
            continue;
        };
        let id = format!("gate:{check}");
        if row["passed"] == true {
            if let Some(issue) = ledger.issues.get_mut(&id) {
                issue.status = Status::Resolved;
            }
        } else {
            let requirement = requirements.iter().find(|item| {
                row["ref_requirement"] == item.id
                    || item.check_ids.iter().any(|item_id| item_id == check)
            });
            let evidence = row["stderr"]
                .as_str()
                .or_else(|| row["detail"].as_str())
                .unwrap_or("检查未通过")
                .to_owned();
            let issue = Issue {
                id: id.clone(),
                ref_requirement: requirement.map(|item| item.id.clone()),
                severity: Severity::Blocker,
                evidence,
                status: Status::Open,
                file: None,
                kind: None,
            };
            let key = if ledger.issues.get(&id).is_some_and(Issue::terminal) {
                format!("{id}:{}", ledger.rounds)
            } else {
                id
            };
            ledger
                .issues
                .insert(key.clone(), Issue { id: key, ..issue });
        }
    }
    state.receipts.insert(GATE.into(), result);
    if !passed {
        state.receipts.remove("/worker/input-tree");
    }
    state.receipts.insert(key, json!(ledger));
    let target = if passed {
        RunPhase::Review
    } else {
        RunPhase::Execute
    };
    // Legacy checkpoints already in Review may carry a verification refresh.
    let origin = if state.phase == RunPhase::Integrate {
        RunPhase::Integrate
    } else {
        RunPhase::Verify
    };
    state.phase = crate::workflow_routes::transition(
        origin, "Tool", if passed { "pass" } else { "reject" }, target,
    )?;
    Ok(())
}

pub(crate) fn request_change(state: &mut RunCheckpoint, report: &Value) -> Result<(), String> {
    let from = match state.phase {
        RunPhase::Review => "reviewer",
        RunPhase::Execute | RunPhase::Rebuttal => "worker",
        _ => return Err("当前阶段不能提交需求变更".into()),
    };
    if !enabled(state) {
        return Err("需求冻结后才能提交变更".into());
    }
    let request = &report["change_request"];
    let fields: ChangeRequest = decode(report, "change_request")?;
    let known: BTreeSet<_> = requirements_for(state, state.next_pending().ok_or("缺少当前派单")?)?
        .into_iter()
        .map(|row| row.id)
        .collect();
    if fields.ref_requirements.is_empty()
        || !fields.ref_requirements.is_subset(&known)
        || !meaningful(&fields.change)
        || !meaningful(&fields.reason)
    {
        return Err("变更请求须引用当前派单的需求编号，并说明修改内容和理由".into());
    }
    let existing = state.receipts.get(CHANGE);
    if existing.is_some_and(|row| row["ruling"].is_null() || row["request"] == *request) {
        return Err("已有待裁决或相同的需求变更请求".into());
    }
    let entry = json!({
        "request":request, "from":from, "return_phase":state.phase,
        "spec_version":version(state)
    });
    if let Some(version) = version(state).as_str().map(str::to_owned) {
        if let Some(baseline) = state
            .receipts
            .get(SPEC_CHECK)
            .filter(|row| row["passed"] == true)
            .cloned()
        {
            state
                .receipts
                .insert(format!("{SPEC_CHECK}/{version}"), baseline);
        }
    }
    if let Some(previous) = state.receipts.insert(CHANGE.into(), entry) {
        let digest = crate::execution_evidence::digest(previous.to_string().as_bytes());
        state
            .receipts
            .insert(format!("{CHANGE}/{digest}"), previous);
    }
    state.phase = RunPhase::Arbitrate;
    Ok(())
}

pub(crate) fn review(state: &mut RunCheckpoint, report: &Value) -> Result<(), String> {
    if report["action"] == "accept" {
        require_verified(state)?;
    }
    if report["action"] == "request_change" {
        return request_change(state, report);
    }
    let key = ledger_key(state)?;
    let mut ledger = ledger(state)?;
    let known: BTreeSet<_> = requirements_for(state, state.next_pending().ok_or("缺少当前派单")?)?
        .into_iter()
        .map(|row| row.id)
        .collect();
    let issues: Vec<Issue> = decode(report, "issues")?;
    if issues.len() > MAX_ISSUES {
        return Err("issues 最多 200 项".into());
    }
    let mut submitted = BTreeSet::new();
    let managed = state.receipts.contains_key(crate::agent_workflow::plan_approval::REQUIRED);
    let mut recurrent = BTreeSet::new();
    let mut rejected_requirements = BTreeSet::new();
    for mut issue in issues {
        let related = issue
            .ref_requirement
            .as_ref()
            .is_some_and(|id| known.contains(id));
        if managed {
            if issue.ref_requirement.is_some() && !related {
                return Err("问题引用了当前派单之外的需求编号；范围外建议须将 ref_requirement 设为 null".into());
            }
            if !related {
                issue.ref_requirement = None;
                issue.severity = Severity::Minor;
            }
            if issue.blocking()
                && (issue.kind.is_none() || issue.file.as_deref().is_none_or(|file| !meaningful(file)))
            {
                return Err("阻塞问题须填写可复查的 file 及问题类型 kind".into());
            }
            if let Some(previous) = ledger.issues.values().find(|old| issue.same_finding(old)) {
                if previous.terminal() {
                    return Err(format!("问题 {} 已结案，不得重新提出", previous.id));
                }
                if previous.blocking() && issue.blocking() {
                    recurrent.insert(previous.id.clone());
                }
                // Keep earlier identity even when a provider changes its wording or ID.
                issue.id = previous.id.clone();
            }
        }
        if !is_numbered(&issue.id, "I-")
            || issue.status != Status::Open
            || !meaningful(&issue.evidence)
            || (issue.ref_requirement.is_some() && !related)
            || (!related && issue.severity != Severity::Minor)
            || !submitted.insert(issue.id.clone())
        {
            return Err(format!(
                "问题 {} 的编号、需求引用、严重级别、证据或状态无效",
                issue.id
            ));
        }
        if ledger.issues.get(&issue.id).is_some_and(|old| {
            old.terminal()
                || old.ref_requirement != issue.ref_requirement
                || old.severity != issue.severity
                || (managed && old.file.is_some() && !old.same_finding(&issue))
        }) || ledger.issues.values().any(|old| {
            old.id != issue.id
                && old.ref_requirement == issue.ref_requirement
                && old.evidence.trim() == issue.evidence.trim()
        }) {
            return Err(format!(
                "问题 {} 已结案、重复或改变了原需求和严重级别",
                issue.id
            ));
        }
        ledger.issues.insert(issue.id.clone(), issue);
    }
    let closures: Vec<IssueClosure> = report
        .get("issue_closures")
        .map(|value| {
            serde_json::from_value(value.clone()).map_err(|e| format!("issue_closures 无效：{e}"))
        })
        .transpose()?
        .unwrap_or_default();
    let mut closed = BTreeSet::new();
    for closure in closures {
        let issue = ledger
            .issues
            .get_mut(&closure.id)
            .ok_or("关闭请求引用了未知问题")?;
        if !closed.insert(closure.id.clone())
            || submitted.contains(&closure.id)
            || !matches!(issue.status, Status::FixSubmitted)
            || !meaningful(&closure.evidence)
            || !verified(state)
            || state.receipts[GATE]["tree"] != closure.candidate_tree
        {
            return Err("关闭问题须有已提交修复、当前候选通过检查及明确关闭证据；待修复和未重列问题不能自动关闭".into());
        }
        issue.status = Status::Resolved;
    }
    if ledger.issues.len() > MAX_ISSUES {
        return Err("问题台账最多 200 项".into());
    }
    let blockers = ledger
        .issues
        .values()
        .filter(|issue| issue.blocking() && issue.severity == Severity::Blocker)
        .count();
    ledger.stalled = if blockers > 0
        && ledger
            .previous_blockers
            .is_some_and(|previous| blockers >= previous)
    {
        ledger.stalled + 1
    } else {
        0
    };
    ledger.previous_blockers = Some(blockers);
    let blocking = ledger.issues.values().any(Issue::blocking);
    // Track acceptance identity even if Reviewer changes finding IDs, files or wording.
    if report["action"] == "revise" {
        for issue in ledger.issues.values().filter(|issue| issue.blocking()) {
            if let Some(requirement) = &issue.ref_requirement {
                rejected_requirements.insert(requirement.clone());
                if ledger.rejected_requirements.contains(requirement) {
                    recurrent.insert(issue.id.clone());
                }
            }
        }
        ledger.rejected_requirements = rejected_requirements;
    }
    match report["action"].as_str() {
        Some("accept") if blocking => return Err("仍有未解决的阻塞或重大问题，不能通过审查".into()),
        Some("revise") if !blocking => {
            return Err("只有存在未解决的阻塞或重大问题才能退回，次要问题可随通过结论记录".into());
        }
        Some("revise") if !recurrent.is_empty() => {
            ledger.escalated = recurrent;
            ledger.arbitration_return = Some(RunPhase::Review);
            ledger.arbitration_checks.clear();
            state.phase = RunPhase::Arbitrate;
        }
        Some("revise") => state.phase = RunPhase::Rebuttal,
        _ => {}
    }
    if report["action"] == "accept" {
        let scope: BTreeSet<_> = criteria(state.next_pending().ok_or("缺少当前派单")?)
            .map(str::to_owned)
            .collect();
        if let Some(revalidation) = state.receipts.get_mut("/contract/revalidation") {
            if let Some(pending) = revalidation["pending"].as_object_mut() {
                pending.retain(|_, ids| {
                    !ids.as_array().is_some_and(|ids| {
                        ids.iter()
                            .all(|id| id.as_str().is_some_and(|id| scope.contains(id)))
                    })
                });
            }
        }
    }
    state.receipts.insert(key, json!(ledger));
    Ok(())
}

pub(crate) fn respond(state: &mut RunCheckpoint, report: &Value) -> Result<(), String> {
    let key = ledger_key(state)?;
    let mut ledger = ledger(state)?;
    let responses: Vec<Response> = decode(report, "responses")?;
    let active: BTreeSet<_> = ledger
        .issues
        .values()
        .filter(|issue| !issue.terminal())
        .map(|row| row.id.clone())
        .collect();
    let mut seen = BTreeSet::new();
    let mut disputed = false;
    for response in responses {
        if !active.contains(&response.id)
            || !seen.insert(response.id.clone())
            || !meaningful(&response.evidence)
        {
            return Err("Worker 须为每个未解决问题提供唯一的 fix/dispute 和具体依据".into());
        }
        let issue = ledger.issues.get_mut(&response.id).unwrap();
        if ledger.rulings.contains_key(&response.id)
            && matches!(response.decision, ResponseDecision::Dispute)
        {
            return Err(format!("问题 {} 已裁决，必须按裁决执行", response.id));
        }
        issue.status = match response.decision {
            ResponseDecision::Fix => {
                match response.execution_status {
                    Some(FixExecutionStatus::Applied) => {
                        return Err("只读问题回应不能登记实际修复；请记录 planned 后返回可写实施，再提交候选".into());
                    }
                    _ => Status::FixPlanned,
                }
            }
            ResponseDecision::Dispute => {
                disputed = true;
                Status::Disputed
            }
        };
        ledger.responses.insert(response.id.clone(), response);
    }
    if active != seen {
        return Err("Worker 须逐条回应全部未解决问题".into());
    }
    ledger.escalated = ledger
        .issues
        .values()
        .filter(|issue| {
            issue.status == Status::Disputed
                || (ledger.stalled >= 2
                    && issue.blocking()
                    && issue.severity == Severity::Blocker
                    && !ledger.rulings.contains_key(&issue.id))
        })
        .map(|issue| issue.id.clone())
        .collect();
    if disputed || !ledger.escalated.is_empty() {
        ledger.arbitration_checks.clear();
        ledger.arbitration_return = Some(
            if disputed
                && ledger.issues.values().any(|issue| {
                    matches!(
                        issue.status,
                        Status::Fixed | Status::FixPlanned | Status::FixSubmitted
                    )
                })
            {
                RunPhase::Execute
            } else {
                RunPhase::Review
            },
        );
        state.phase = RunPhase::Arbitrate;
    } else {
        state.phase = RunPhase::Execute;
    }
    state.receipts.remove("/worker/input-tree");
    state.receipts.insert(key, json!(ledger));
    Ok(())
}

pub(crate) fn request_check(state: &mut RunCheckpoint, report: &Value) -> Result<(), String> {
    let key = ledger_key(state)?;
    let mut ledger = ledger(state)?;
    let request: ArbitrationCheck = decode(report, "check_request")?;
    let task = state.next_pending().ok_or("缺少当前派单")?;
    let requirement = ledger
        .issues
        .get(&request.issue_id)
        .and_then(|issue| issue.ref_requirement.as_deref());
    if !verified(state)
        || !ledger.escalated.contains(&request.issue_id)
        || !requirements_for(state, task)?.iter().any(|row| {
            Some(row.id.as_str()) == requirement && row.check_ids.contains(&request.check_id)
        })
        || state.receipts[GATE]["checks"]
            .as_array()
            .is_none_or(|checks| {
                !checks
                    .iter()
                    .any(|check| check["check_id"] == request.check_id && check["passed"] == true)
            })
    {
        return Err("复验只能引用当前争议需求已通过的冻结检查编号".into());
    }
    if ledger.pending_check.is_some()
        || ledger
            .arbitration_checks
            .iter()
            .any(|result| result["check_id"] == request.check_id)
    {
        return Err("同一争议轮的检查已申请或已完成，请使用现有回执裁决".into());
    }
    ledger.pending_check = Some(request);
    state.receipts.insert(key, json!(ledger));
    state.phase = RunPhase::ArbitrationCheck;
    Ok(())
}

pub(crate) fn pending_check(state: &RunCheckpoint) -> Result<ArbitrationCheck, String> {
    ledger(state)?
        .pending_check
        .ok_or_else(|| "缺少已受理的仲裁复验".into())
}

pub(crate) fn finish_arbitration_check(
    state: &mut RunCheckpoint,
    result: Value,
) -> Result<(), String> {
    let key = ledger_key(state)?;
    let mut ledger = ledger(state)?;
    let request = ledger.pending_check.take().ok_or("缺少已受理的仲裁复验")?;
    if result["check_id"] != request.check_id
        || result["issue_id"] != request.issue_id
        || result["tree"] != state.receipts[GATE]["tree"]
        || result["binding"] != json!(state.binding)
        || result["spec_version"] != *version(state)
    {
        return Err("仲裁复验回执与争议、候选或冻结需求不匹配".into());
    }
    ledger.arbitration_checks.push(result);
    state.receipts.insert(key, json!(ledger));
    state.phase = RunPhase::Arbitrate;
    Ok(())
}

pub(crate) fn rule(state: &mut RunCheckpoint, report: &Value) -> Result<(), String> {
    if let Some(change) = state
        .receipts
        .get_mut(CHANGE)
        .filter(|change| change["ruling"].is_null())
    {
        let ruling: ChangeRuling = decode(report, "change_ruling")?;
        if !meaningful(&ruling.reason) {
            return Err("变更裁决须提供理由".into());
        }
        let resume = change
            .get("return_phase")
            .cloned()
            .map(serde_json::from_value::<RunPhase>)
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or(RunPhase::Review);
        change["ruling"] = json!(ruling);
        state.phase = if ruling.approved {
            RunPhase::Plan
        } else {
            resume
        };
        return Ok(());
    }
    let key = ledger_key(state)?;
    let mut ledger = ledger(state)?;
    let rulings: Vec<Ruling> = decode(report, "rulings")?;
    let mut seen = BTreeSet::new();
    let mut fix = false;
    for ruling in rulings {
        if !ledger.escalated.contains(&ruling.id)
            || !seen.insert(ruling.id.clone())
            || !meaningful(&ruling.reason)
        {
            return Err("Referee 只能逐条裁决当前争议或升级的问题，且每条须说明理由".into());
        }
        let issue = ledger
            .issues
            .get_mut(&ruling.id)
            .ok_or("裁决缺少对应问题")?;
        if matches!(ruling.decision, RulingDecision::Wontfix) && issue.id.starts_with("gate:") {
            return Err("实际命令检查失败不能通过裁决豁免".into());
        }
        issue.status = match ruling.decision {
            RulingDecision::Fix => {
                fix = true;
                Status::FixPlanned
            }
            RulingDecision::Wontfix => Status::Wontfix,
        };
        ledger.rulings.insert(ruling.id.clone(), ruling);
    }
    if seen != ledger.escalated || seen.is_empty() {
        return Err("Referee 须裁决全部且仅限当前争议问题".into());
    }
    let failed_check = ledger
        .arbitration_checks
        .iter()
        .any(|result| result["passed"] != true);
    if failed_check {
        if let Some(gate) = state.receipts.get_mut(GATE) {
            gate["passed"] = json!(false);
            gate["arbitration_checks"] = json!(ledger.arbitration_checks);
        }
    }
    state.phase = if failed_check
        || fix
        || ledger.issues.values().any(|issue| {
            matches!(
                issue.status,
                Status::Fixed | Status::FixPlanned | Status::FixSubmitted
            )
        }) {
        RunPhase::Execute
    } else {
        ledger.arbitration_return.unwrap_or(RunPhase::Review)
    };
    ledger.escalated.clear();
    ledger.arbitration_return = None;
    state.receipts.insert(key, json!(ledger));
    Ok(())
}

pub(crate) fn context(state: &RunCheckpoint) -> Result<Value, String> {
    if matches!(
        state.phase,
        RunPhase::Plan | RunPhase::PlanAssignments | RunPhase::Coverage
    ) {
        let planning = planning_spec(state);
        return Ok(
            json!({"frozen_spec":state.receipts.get(SPEC),"change":state.receipts.get(CHANGE),
            "baseline_check":state.receipts.get(SPEC_CHECK).filter(|row|row["input_revision"]==state.binding.input_revision),
            "prior_draft":state.receipts.get(PROPOSAL).map(|proposal| &proposal["spec"]),
            "worker_planning_spec":planning.map(|receipt| &receipt["spec"]),
            "worker_planning_binding":planning.map(|receipt| json!({
                "spec_version":receipt["spec_version"],"requirement_numbers":receipt["requirement_numbers"],
                "documents":receipt["documents"]
            })),
            "revalidation":state.receipts.get("/contract/revalidation"),
            "pipeline":pipeline::context(state)?,"verification_requirements":state.next_pending().map(|task|verification_requirements(state,task)).transpose()?}),
        );
    }
    let ledger = ledger(state)?;
    if state.phase == RunPhase::Arbitrate {
        let scope: BTreeSet<_> = ledger
            .escalated
            .iter()
            .filter_map(|id| ledger.issues.get(id))
            .filter_map(|issue| issue.ref_requirement.as_deref())
            .collect();
        let requirements: Vec<_> =
            requirements_for(state, state.next_pending().ok_or("缺少当前派单")?)?
                .into_iter()
                .filter(|requirement| scope.contains(requirement.id.as_str()))
                .collect();
        let ids: BTreeSet<_> = requirements
            .iter()
            .flat_map(|row| row.check_ids.iter().map(String::as_str))
            .collect();
        let evidence: Vec<_> = state
            .receipts
            .get(GATE)
            .and_then(|gate| gate["checks"].as_array())
            .into_iter()
            .flatten()
            .filter(|check| {
                check["check_id"]
                    .as_str()
                    .is_some_and(|id| ids.contains(id))
                    || check["ref_requirement"]
                        .as_str()
                        .is_some_and(|id| scope.contains(id))
            })
            .collect();
        return Ok(json!({
            "change":state.receipts.get(CHANGE).filter(|change|change["ruling"].is_null()),
            "requirements":requirements,
            "verification":evidence,
            "arbitration_checks":ledger.arbitration_checks,
            "disputes":ledger.escalated.iter().map(|id|json!({"issue":ledger.issues.get(id),"worker_response":ledger.responses.get(id)})).collect::<Vec<_>>()
        }));
    }
    let task = state.next_pending().ok_or("缺少当前派单")?;
    let verification = verification_requirements(state, task)?;
    Ok(json!({
        "requirements":requirements_for(state,task)?,
        "verification_requirements":verification,
        "pipeline":pipeline::execution_context(state,task,&verification),
        "issues":ledger.issues,
        "rulings":ledger.rulings,
        "revalidation":state.receipts.get("/contract/revalidation"),
        "verification":state.receipts.get(GATE).filter(|gate|state.next_pending().is_some_and(|task|
            gate["task_id"]==task.id && gate["spec_version"]==*version(state))),
        "change":state.receipts.get(CHANGE)
    }))
}

#[cfg(test)]
#[path = "workflow_contract_tests.rs"]
mod tests;
