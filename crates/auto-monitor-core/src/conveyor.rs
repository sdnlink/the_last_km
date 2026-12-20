// AM-CONTRACT CV-1: 打开只读投影，返回当前阶段和所有可投递对象。
// AM-CONTRACT CV-2: 解析信封，按可信角色追加，再返回新投影。
// AM-CONTRACT CV-3: 校验信封字段、大小、编号和问题结构，不读取业务产物。
// AM-CONTRACT CV-4: 按阶段返回接收角色，内部队列和终态无接收者。
// AM-CONTRACT CV-5: 使用封闭表返回后继阶段或拒绝未定义的动作。
// AM-CONTRACT CV-6: 列出项目及派单可投递阶段，并按图判断前置派单是否完成。
// AM-CONTRACT CV-7: 校验规划声明的 T 队列和依赖图，使用现有排序算法。
// AM-CONTRACT CV-8: 解析已存在的受影响 T 列表，拒绝未知、重复及空列表。
// AM-CONTRACT CV-9: 核对当前投递和上条消息，查表转移并更新等待、轮次及派单列表。
// AM-CONTRACT CV-10: 把可重放的项目与派单状态和路由目的地输出为 JSON。
//! Routing and replay for the S1–S6 message-driven pipeline.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[path = "conveyor_journal.rs"]
mod journal;
#[path = "conveyor_rules.rs"]
mod rules;
#[path = "conveyor_tool.rs"]
mod tool;
#[path = "conveyor_watchdog.rs"]
mod watchdog;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Human,
    Reviewer,
    Worker,
    Tool,
    Referee,
}

#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
enum Stage {
    #[default]
    Intake,
    Requirements,
    RecordRequirements,
    ConfirmRequirements,
    DesignQueue,
    Design,
    DesignReview,
    RecordDesign,
    DesignAccepted,
    DesignConsistency,
    FreezeDesign,
    ConfirmDesign,
    DevelopmentQueue,
    TestDesign,
    RecordTests,
    Coding,
    Checks,
    Tests,
    CodeReview,
    Commit,
    Committed,
    Regression,
    Acceptance,
    ConfirmAcceptance,
    Arbitration,
    HumanQueue,
    Resume,
    Done,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Verdict {
    Submit,
    Pass,
    Reject,
    NeedInfo,
    Escalate,
    Ruled,
    EscalateHuman,
    RuledByHuman,
    Done,
}

#[derive(Clone, Deserialize)]
#[serde(transparent)]
struct Destination(Option<Role>);

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Issue {
    id: String,
    severity: String,
    location: String,
    desc: String,
    suggestion: String,
    status: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    schema_version: Option<u32>,
    msg_id: String,
    task_id: String,
    stage: Stage,
    from: Role,
    to: Destination,
    #[serde(default, alias = "parent_id")]
    reply_to: Option<String>,
    round: u32,
    verdict: Verdict,
    #[serde(default)]
    issues: Vec<Issue>,
    payload: Value,
    #[serde(default)]
    refs: Value,
    ts: String,
    #[serde(default)]
    tokens: Option<u64>,
    #[serde(default)]
    meta: Value,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    id: String,
    title: String,
    description: String,
    acceptance: Vec<String>,
    depends_on: Vec<String>,
    boundaries: Vec<String>,
}

#[derive(Clone, Default, Serialize)]
struct Position {
    stage: Stage,
    reply_to: Option<String>,
    round: u32,
    resume: Option<Stage>,
    ruled_issues: BTreeSet<String>,
    ruled: bool,
    rejections: BTreeMap<Stage, u32>,
    blockers: BTreeMap<Stage, (usize, u32)>,
    total_rejections: u32,
    candidate: Option<String>,
    files_touched: BTreeSet<String>,
}

#[derive(Clone, Serialize)]
struct Task {
    assignment: Assignment,
    position: Position,
}

#[derive(Clone, Default, Serialize)]
pub struct Status {
    project: Position,
    tasks: Vec<Task>,
    g1: bool,
    g2: bool,
    reported_tokens: u64,
    unmetered_role_messages: u64,
    messages: usize,
    project_id: Option<String>,
    schema_version: Option<u32>,
    stage_rounds: Option<u32>,
    task_rounds: Option<u32>,
}

impl Status {
    fn position(&self, id: &str) -> Option<&Position> {
        if id == self.project_id.as_deref().unwrap_or("T-0") {
            Some(&self.project)
        } else {
            self.tasks
                .iter()
                .find(|task| task.assignment.id == id)
                .map(|task| &task.position)
        }
    }

    fn count_rejection(&mut self, report: &Message) {
        if report.schema_version.is_none() || report.verdict != Verdict::Reject {
            return;
        }
        let position = if report.task_id == self.project_id.as_deref().unwrap_or("T-0") {
            &mut self.project
        } else {
            &mut self
                .tasks
                .iter_mut()
                .find(|task| task.assignment.id == report.task_id)
                .expect("已投递派单存在")
                .position
        };
        position.total_rejections = position.total_rejections.saturating_add(1);
        let rounds = position.rejections.entry(report.stage).or_default();
        *rounds = rounds.saturating_add(1);
        let blockers = report.blockers();
        let (previous, streak) = position.blockers.entry(report.stage).or_default();
        *streak = if blockers >= *previous {
            streak.saturating_add(1)
        } else {
            1
        };
        *previous = blockers;
    }
}

impl Message {
    fn blockers(&self) -> usize {
        self.issues
            .iter()
            .filter(|issue| issue.severity == "BLOCKER" && issue.status.as_deref() == Some("OPEN"))
            .count()
    }
}

#[derive(Serialize)]
struct Delivery<'a> {
    task_id: &'a str,
    stage: Stage,
    to: Role,
    reply_to: Option<&'a str>,
}

pub fn status(directory: &Path) -> Result<Value, String> {
    journal::read(directory).map(|state| snapshot(&state))
}

pub fn submit(directory: &Path, actor: Role, raw: &str) -> Result<Value, String> {
    let report = message(raw)?;
    if report.schema_version.is_some()
        && actor == Role::Tool
        && matches!(
            report.stage,
            Stage::Checks | Stage::Tests | Stage::Regression
        )
        && matches!(report.verdict, Verdict::Pass | Verdict::Reject)
    {
        return Err("此阶段的新版检查回执只接受 conveyor tool-check 的实际执行结果".into());
    }
    journal::append(directory, actor, raw, &report).map(|state| snapshot(&state))
}

// AM-CONTRACT STRICT3: 只启动带候选绑定的确定性检查，返回已提交回执的投递投影。
pub fn tool_check(directory: &Path, input: &Value) -> Result<Value, String> {
    tool::execute(directory, input)
}

// AM-CONTRACT STRICT5: 带外运行检查，不改变消息日志或路由结果。
pub fn watchdog_check(directory: &Path, input: &Value) -> Result<Value, String> {
    watchdog::inspect(directory, input)
}

fn message(raw: &str) -> Result<Message, String> {
    if raw.len() > 2 * 1024 * 1024 {
        return Err("消息超过 2 MiB".into());
    }
    let value: Value = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    if value.get("schema_version").is_some() {
        rules::schema(&value)?;
    }
    let mut report: Message = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    if report.schema_version.is_some() {
        report.tokens = match (
            report.meta["tokens_in"].as_u64(),
            report.meta["tokens_out"].as_u64(),
        ) {
            (None, None) => None,
            (input, output) => Some(
                input
                    .unwrap_or_default()
                    .saturating_add(output.unwrap_or_default()),
            ),
        };
    } else {
        // Numbered prototype journals used PASS for these two completed submissions.
        match (report.stage, report.verdict) {
            (Stage::TestDesign, Verdict::Pass) => report.verdict = Verdict::Submit,
            (Stage::Commit, Verdict::Pass) => report.verdict = Verdict::Done,
            _ => {}
        }
    }
    let valid_id = |id: &str| {
        id.strip_prefix("T-")
            .and_then(|digits| digits.parse::<u32>().ok())
            .is_some_and(|number| format!("T-{number}") == id)
    };
    let mut issue_ids = BTreeSet::new();
    if report.msg_id.trim().is_empty()
        || report.msg_id.len() > 128
        || (report.schema_version.is_none() && !valid_id(&report.task_id))
        || report.round == 0
        || report.ts.parse::<jiff::Timestamp>().is_err()
        || report.refs.as_array().is_some_and(|refs| {
            refs.iter()
                .any(|reference| reference.as_str().is_none_or(|text| text.trim().is_empty()))
        })
        || report.issues.iter().any(|issue| {
            !issue_ids.insert(&issue.id)
                || [
                    &issue.id,
                    &issue.severity,
                    &issue.location,
                    &issue.desc,
                    &issue.suggestion,
                ]
                .into_iter()
                .any(|text| text.trim().is_empty())
        })
    {
        return Err("消息编号、任务编号、轮次、时间、引用或问题字段无效".into());
    }
    Ok(report)
}

fn recipient(stage: Stage) -> Option<Role> {
    rules::owner(stage)
}

fn ready(state: &Status) -> Vec<Delivery<'_>> {
    use Stage::*;
    let mut deliveries = Vec::new();
    if let Some(to) = recipient(state.project.stage) {
        deliveries.push(Delivery {
            task_id: state.project_id.as_deref().unwrap_or("T-0"),
            stage: state.project.stage,
            to,
            reply_to: state.project.reply_to.as_deref(),
        });
    }
    for task in &state.tasks {
        let stage = task.position.stage;
        let Some(to) = recipient(stage) else { continue };
        let design = state.project.stage == DesignQueue;
        let detached = matches!(stage, Arbitration | HumanQueue);
        if detached
            || (matches!(state.project.stage, DesignQueue | DevelopmentQueue)
                && task.assignment.depends_on.iter().all(|id| {
                    state.tasks.iter().any(|dependency| {
                        dependency.assignment.id == *id
                            && (dependency.position.stage == Committed
                                || design && dependency.position.stage == DesignAccepted)
                    })
                }))
        {
            deliveries.push(Delivery {
                task_id: &task.assignment.id,
                stage,
                to,
                reply_to: task.position.reply_to.as_deref(),
            });
        }
    }
    deliveries
}

fn plan(payload: &Value) -> Result<Vec<Assignment>, String> {
    let rows = payload["tasks"]
        .as_array()
        .ok_or("payload.tasks 须为派单数组")?;
    if rows.is_empty() || rows.len() > 200 {
        return Err("派单数量须为 1–200".into());
    }
    crate::planning::order_plan(rows, &BTreeSet::new())
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|row| {
            let task: Assignment =
                serde_json::from_value(row).map_err(|error| error.to_string())?;
            let number = task
                .id
                .strip_prefix("T-")
                .and_then(|digits| digits.parse::<u32>().ok());
            if number.is_none_or(|number| number == 0 || format!("T-{number}") != task.id)
                || task.title.trim().is_empty()
                || task.description.trim().is_empty()
                || task.acceptance.is_empty()
                || task.boundaries.is_empty()
                || task
                    .acceptance
                    .iter()
                    .chain(&task.boundaries)
                    .any(|value| value.trim().is_empty())
            {
                return Err(format!(
                    "派单 {} 缺少合法编号、描述、验收标准或边界",
                    task.id
                ));
            }
            Ok(task)
        })
        .collect()
}

fn affected(state: &Status, payload: &Value) -> Result<BTreeSet<String>, String> {
    let rows = payload["affected_tasks"]
        .as_array()
        .ok_or("payload.affected_tasks 须为派单编号数组")?;
    let mut ids = BTreeSet::new();
    for entry in rows {
        let id = entry.as_str().ok_or("affected_tasks 须包含派单编号")?;
        if !state.tasks.iter().any(|task| task.assignment.id == id) || !ids.insert(id.to_owned()) {
            return Err(format!("受影响派单不存在或重复：{id}"));
        }
    }
    if ids.is_empty() {
        return Err("至少指定一条受影响派单".into());
    }
    Ok(ids)
}

fn apply(state: &mut Status, report: &Message, actor: Role) -> Result<(), String> {
    use Stage::*;
    if state.messages == 0
        && report.stage == Intake
        && report.schema_version.is_some()
        && report.task_id.starts_with("REQ-")
    {
        state.project_id = Some(report.task_id.clone());
    }
    if state.messages > 0 && state.schema_version != report.schema_version {
        return Err("当前运行不能混用不同消息版本".into());
    }
    let current = ready(state)
        .into_iter()
        .find(|target| target.task_id == report.task_id)
        .ok_or("任务当前不可投递，请检查前置依赖和项目阶段")?;
    if report.from != actor
        || (actor != current.to
            && !(actor == Role::Tool && report.verdict == Verdict::EscalateHuman))
        || current.stage != report.stage
        || current.reply_to != report.reply_to.as_deref()
    {
        return Err("角色、阶段或 reply_to 与当前投递不符".into());
    }
    let position = if report.task_id == state.project_id.as_deref().unwrap_or("T-0") {
        &mut state.project
    } else {
        &mut state
            .tasks
            .iter_mut()
            .find(|task| task.assignment.id == report.task_id)
            .expect("ready 指向已登记任务")
            .position
    };
    let mut next =
        rules::route(report.stage, actor, report.verdict).ok_or("当前阶段不接受该 verdict")?;
    if matches!(report.verdict, Verdict::Reject | Verdict::NeedInfo) && report.issues.is_empty() {
        return Err("REJECT 和 NEED_INFO 须提供具体问题".into());
    }
    if next == Resume {
        let origin = position.resume.ok_or("缺少原恢复阶段")?;
        next = match report.payload.get("resume_stage") {
            None => origin,
            Some(value) => {
                let target: Stage =
                    serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
                if target != origin
                    && (recipient(target).is_none()
                        || recipient(origin)
                            .and_then(|owner| rules::route(origin, owner, Verdict::Reject))
                            != Some(target))
                {
                    return Err("裁决只能恢复原阶段或该阶段允许的返工路径".into());
                }
                target
            }
        };
        position.resume = None;
        position.ruled = true;
        position.rejections.clear();
        position.blockers.clear();
        position
            .ruled_issues
            .extend(report.issues.iter().map(|issue| issue.id.clone()));
    } else if matches!(next, Arbitration | HumanQueue) && position.resume.is_none() {
        position.resume = Some(report.stage);
    }
    if (report.schema_version.is_none()
        || report
            .issues
            .iter()
            .any(|issue| issue.status.as_deref() == Some("OPEN")))
        && actor == Role::Reviewer
        && report.verdict == Verdict::Reject
        && report
            .issues
            .iter()
            .any(|issue| position.ruled_issues.contains(&issue.id))
    {
        return Err("报告重新拒绝了已裁决的问题编号".into());
    }
    next = match next {
        ConfirmRequirements if !state.g1 => DesignQueue,
        ConfirmDesign if !state.g2 => DevelopmentQueue,
        next => next,
    };
    if report.to.0 != recipient(next) {
        return Err(format!(
            "to 与路由不符，应为 {}",
            serde_json::json!(recipient(next))
        ));
    }
    position.stage = next;
    position.reply_to = Some(report.msg_id.clone());
    if report.verdict == Verdict::Pass {
        position.blockers.remove(&report.stage);
    }
    if report.schema_version.is_some() && report.verdict == Verdict::Submit {
        match report.stage {
            Design => {
                position.files_touched = report.payload["files_touched"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
            }
            Coding => position.candidate = report.payload["candidate"].as_str().map(str::to_owned),
            _ => {}
        }
    }
    position.round = if matches!(report.verdict, Verdict::Ruled | Verdict::RuledByHuman) {
        0
    } else {
        report.round
    };

    match (report.stage, report.verdict) {
        (Intake, Verdict::Submit) => {
            let gate = |name| match report.payload.get(name) {
                Some(value) => value.as_bool().ok_or("可选闸门须为布尔值"),
                None => Ok(false),
            };
            state.g1 = gate("g1")?;
            state.g2 = gate("g2")?;
            state.schema_version = report.schema_version;
            state.stage_rounds = report.payload["stage_rounds"]
                .as_u64()
                .map(|value| value as u32);
            state.task_rounds = report.payload["task_rounds"]
                .as_u64()
                .map(|value| value as u32);
        }
        (Requirements, Verdict::Pass) => {
            let tasks = plan(&report.payload)?;
            let mut changed = if report.payload.get("affected_tasks").is_some() {
                affected(state, &report.payload)?
            } else {
                BTreeSet::new()
            };
            let mut previous = std::mem::take(&mut state.tasks);
            for assignment in &tasks {
                if assignment.depends_on.iter().any(|id| changed.contains(id))
                    || !previous.iter().any(|task| task.assignment == *assignment)
                {
                    changed.insert(assignment.id.clone());
                }
            }
            state.tasks = tasks
                .into_iter()
                .map(|assignment| {
                    let existing = previous.iter().position(|task| {
                        task.assignment == assignment
                            && !changed.contains(&assignment.id)
                            && task.position.stage == Committed
                    });
                    existing.map_or_else(
                        || Task {
                            assignment,
                            position: Position {
                                stage: Design,
                                reply_to: Some(report.msg_id.clone()),
                                ..Position::default()
                            },
                        },
                        |index| previous.remove(index),
                    )
                })
                .collect();
        }
        (DesignConsistency | ConfirmDesign | Regression, Verdict::Reject) => {
            let ids = affected(state, &report.payload)?;
            for task in &mut state.tasks {
                if ids.contains(&task.assignment.id) {
                    task.position.stage = if report.stage == Regression {
                        Coding
                    } else {
                        Design
                    };
                    task.position.reply_to = Some(report.msg_id.clone());
                }
            }
        }
        _ => {}
    }
    if state.project.stage == DevelopmentQueue {
        for task in &mut state.tasks {
            if task.position.stage == DesignAccepted {
                task.position.stage = TestDesign;
                task.position.reply_to = Some(report.msg_id.clone());
            }
        }
    }
    let boundary = match state.project.stage {
        DesignQueue
            if state
                .tasks
                .iter()
                .all(|task| matches!(task.position.stage, DesignAccepted | Committed)) =>
        {
            Some(DesignConsistency)
        }
        DevelopmentQueue
            if state
                .tasks
                .iter()
                .all(|task| task.position.stage == Committed) =>
        {
            Some(Regression)
        }
        _ => None,
    };
    if let Some(stage) = boundary {
        state.project.stage = stage;
        state.project.reply_to = Some(report.msg_id.clone());
    }
    state.reported_tokens = state
        .reported_tokens
        .saturating_add(report.tokens.unwrap_or_default());
    state.unmetered_role_messages += u64::from(
        report.tokens.is_none() && matches!(actor, Role::Worker | Role::Reviewer | Role::Referee),
    );
    state.messages += 1;
    Ok(())
}

fn snapshot(state: &Status) -> Value {
    serde_json::json!({"version":1,"state":state,"ready":ready(state)})
}
