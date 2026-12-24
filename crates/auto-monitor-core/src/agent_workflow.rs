// AM-CONTRACT FLOW-11: 在执行并消化 Tool 或角色结果时核对版本、事实和允许后继。 验收 FLOW2。
// AM-CONTRACT NATIVE1: 同绑定的一次恢复仅在提案发生变化时允许重做基线；归档每次失败；角色接入方式持久化，默认兼容旧配置。 验收：FIX3、UI2
// AM-CONTRACT H11: 输入原运行目录、控制及回调；已完成freeze_draft校验的同输入同冻结版本Plan报告沿updated的PlanAssignments续接，不重复初始红灯；首次或新版本保留SpecCheck；不改验收断言、候选、已接收记录和累计预算；验收FROZEN1
// AM-CONTRACT H7: 输入运行目录、控制信号与输出回调；Review接收在发布前只读校验交接，原发布成功后沿route_report同事务登记接收及下一阶段；错误保留候选、历史和预算；不绕过开发或验证门禁；验收HANDOFF1,HANDOFF2,HANDOFF4
// AM-CONTRACT F21: 输入原任务运行目录、控制通道及输出回调；返回WorkflowOutcome或错误；本轮改动只同步控制器登记的各仓workspace roots，并沿原执行/恢复门禁复核全仓准备；保留原预算、角色调用和发布事务，不推断成功；验收：FIX4
// AM-CONTRACT T8A: run的Review接收先核对协议及问题关闭，再保存开发阶段批准；失败保留原候选和历史，不提前产生阶段批准。验收T8-1
//! Native role execution and deterministic routing of candidate and review artifacts.
use crate::{
    execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts, OutputStream},
    run_checkpoint::{
        create_run, open_run, save_run, RunBinding, RunBudget, RunCheckpoint, RunPhase,
    },
    storage::save_json,
    supervisor::{
        planning_context, route_coverage, route_report, CoverageCriteria, PlanningRole, ReportRole,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU8, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const REPEATED_RECOVERY: &str =
    "同一候选与证据已尝试相同恢复路径。请提出不同的具体重规划要求，或说明可核对的等待条件";
pub(crate) const PUBLICATION_CHECK_GATE: &str = "/publication/check-gate";
const PLAN_DESIGN_MAX_BYTES: usize = 32 * 1024;

fn validate_plan_design(report: &Value) -> Result<(), String> {
    let design = report["design"].as_str().filter(|design| !design.trim().is_empty())
        .ok_or("新功能或重构的拆解须填写 design，说明模块、接口、数据流和兼容性")?;
    if design.len() > PLAN_DESIGN_MAX_BYTES {
        return Err(format!("design 为 {} 个 UTF-8 字节，超过 {PLAN_DESIGN_MAX_BYTES} 字节。请精简总体说明，并在对应逐条详设和派单中保留验证细节", design.len()));
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleConfig {
    #[serde(default)]
    pub program: PathBuf,
    #[serde(default = "codex")]
    pub provider: String,
    #[serde(default = "paseo_backend")]
    pub backend: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub reasoning_effort: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub connection_mode: String,
    /// Explicit adapter arguments. {context} and {report} are absolute JSON paths.
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<crate::mcp::Role>,
}
fn codex() -> String {
    "codex".into()
}
fn paseo_backend() -> String {
    "claude".into()
}
fn calls() -> u64 {
    1000
}
fn runtime() -> u64 {
    36000
}
fn idle_timeout() -> u64 {
    900
}
fn retry_delay() -> u64 {
    5
}
fn network_retry() -> u64 {
    120
}
fn output_limit() -> usize {
    8 * 1024 * 1024
}
fn timeout() -> u64 {
    1800
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentTask {
    pub requirement: String,
    #[serde(default = "code_task")]
    pub task_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_brief: Option<design::Brief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub development_kind: Option<DevelopmentKind>,
    pub cwd: PathBuf,
    #[serde(default)]
    pub repositories: BTreeMap<String, PathBuf>,
    pub worker: RoleConfig,
    pub reviewer: RoleConfig,
    #[serde(default)]
    pub referee: Option<RoleConfig>,
    #[serde(default = "calls")]
    pub max_agent_calls: u64,
    #[serde(default = "runtime")]
    pub max_runtime_seconds: u64,
    #[serde(default)]
    pub max_tokens: u64,
    #[serde(default)]
    pub max_cost_usd: f64,
    #[serde(default = "timeout")]
    pub turn_timeout_seconds: u64,
    #[serde(default = "idle_timeout")]
    pub idle_timeout_seconds: u64,
    #[serde(default = "retry_delay")]
    pub retry_delay_seconds: u64,
    #[serde(default = "network_retry")]
    pub network_retry_seconds: u64,
    #[serde(default = "output_limit")]
    pub max_output_bytes: usize,
    #[serde(default)]
    pub auto_merge: bool,
    #[serde(default)]
    pub managed_plan: bool,
    #[serde(default)]
    pub manual_module_acceptance: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<PathBuf>,
    #[serde(default = "storage_mb")]
    pub max_storage_mb: u64,
    #[serde(default)]
    pub memory_mb: u64,
    #[serde(default)]
    pub file_size_mb: u64,
    #[serde(default)]
    pub max_history_mb: u64,
    #[serde(default)]
    pub max_agent_state_mb: u64,
    #[serde(default)]
    pub max_shared_cache_mb: u64,
    #[serde(default)]
    pub checks: BTreeMap<String, String>,
    #[serde(default)]
    pub coverage_collectors: BTreeMap<String, crate::coverage_collection::Collector>,
    #[serde(default)]
    pub acceptance_plan: Option<crate::project_checks::Selection>,
    #[serde(default)]
    pub modules: Vec<Value>,
    #[serde(default)]
    pub requirements: Vec<RequirementDefinition>,
    #[serde(default)]
    pub execution_inputs: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub protected_paths: Vec<String>,
    #[serde(default)]
    pub build_environment: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevelopmentKind {
    Feature,
    Bugfix,
    Refactor,
}

impl DevelopmentKind {
    fn round_limit(self) -> u8 {
        match self {
            Self::Feature => 5,
            Self::Bugfix => 4,
            Self::Refactor => 6,
        }
    }
}
fn storage_mb() -> u64 {
    20480
}
fn code_task() -> String {
    "code".into()
}

impl AgentTask {
    /// Resolve only local configuration; never contact MCP or start a model.
    pub(crate) fn validate_service_limits(&self, data: &Path) -> Result<(), String> {
        if self.memory_mb == 0 && self.file_size_mb == 0 {
            return Ok(());
        }
        for (name, role) in [
            ("Worker", Some(&self.worker)),
            ("Reviewer", Some(&self.reviewer)),
            ("Referee", self.referee.as_ref()),
        ] {
            let Some(role) = role.filter(|role| role.provider == "mcp") else {
                continue;
            };
            let binding = role.mcp.as_ref().ok_or("MCP 角色尚未选择服务和模型工具")?;
            let server = crate::mcp::load(data, &binding.server)?;
            if server.transport == "http" {
                return Err(format!("{name} 使用 HTTP MCP 服务 {}，不能继承本机进程内存或单文件硬上限；请将进程上限设为 0，或改用 stdio 服务", binding.server));
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        if !["code", "documentation", "service", "deployment", "design", "other",
        ]
            .contains(&self.task_type.as_str())
        {
            return Err("未知任务类型".into());
        }
        if self.development_kind.is_some() && self.task_type != "code" {
            return Err("新功能、Bug 修复或重构仅适用于代码交付".into());
        }
        design::validate_task(self)?;
        if self.requirement.trim().is_empty() || self.requirement.len() > 128 * 1024 {
            return Err("需求不能为空且不能超过 128 KiB".into());
        }
        if !self.cwd.is_absolute() || !self.cwd.is_dir() {
            return Err("请选择已有项目目录的绝对路径，普通目录和 Git 仓库均可".into());
        }
        repositories::validate(self)?;
        acceptance::validate(self)?;
        if self.coverage_collectors.len() > 30 {
            return Err("覆盖率采集配置最多 30 项".into());
        }
        for (id, collector) in &self.coverage_collectors {
            if !self.checks.contains_key(id) {
                return Err(format!("覆盖率采集引用未登记检查：{id}"));
            }
            collector.freeze()?;
        }
        self.validate_execution_policy()?;
        if self.max_agent_calls == 0 || self.max_runtime_seconds == 0 {
            return Err("AI 调用和累计时间上限须大于零".into());
        }
        if self.max_tokens > 1_000_000_000_000
            || !self.max_cost_usd.is_finite()
            || !(0.0..=1_000_000_000.0).contains(&self.max_cost_usd)
        {
            return Err("Token 上限须为 0–1000000000000 的整数，费用上限须为 0–1000000000 美元；0 表示不限制".into());
        }
        if self.attachments.len() > 20
            || self
                .attachments
                .iter()
                .any(|path| !path.is_absolute() || !path.is_file() || path.is_symlink())
        {
            return Err("附件须为最多 20 个现有普通文件".into());
        }
        self.validate_resource_limits()?;
        if self.max_storage_mb == 0 || self.max_storage_mb > 20480 {
            return Err("项目存储上限须为 1–20480 MB".into());
        }
        for path in self
            .execution_inputs
            .values()
            .flatten()
            .chain(self.protected_paths.iter())
        {
            if path.is_empty()
                || path.contains('\0')
                || Path::new(path).is_absolute()
                || Path::new(path)
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
            {
                return Err("检查输入与保护范围须使用项目内的相对路径".into());
            }
        }
        if self.build_environment.iter().any(|(key, value)| {
            ![
                "PATH",
                "RUSTUP_TOOLCHAIN",
                "CARGO_HOME",
                "RUSTUP_HOME",
                "RUSTFLAGS",
                "CARGO_BUILD_TARGET",
                "CC",
                "CXX",
                "CFLAGS",
                "LDFLAGS",
            ]
            .contains(&key.as_str())
                || value.contains('\0')
        }) {
            return Err("构建环境包含未支持的变量或无效值".into());
        }
        for role in [&self.worker, &self.reviewer]
            .into_iter()
            .chain(self.referee.iter())
        {
            if role.provider != "mcp"
                && (!role.program.is_absolute()
                    || !crate::providers::role_program(&role.provider, &role.program)?.is_file())
            {
                return Err("角色执行器须为现有可执行文件的绝对路径".into());
            }
            if ![
                "codex",
                "claude",
                "grok",
                "gemini",
                "cursor",
                "antigravity",
                "copilot",
                "kimi",
                "hermes",
                "codebuddy",
                "glm",
                "deepseek",
                "paseo",
                "adapter",
                "mcp",
            ]
            .contains(&role.provider.as_str())
            {
                return Err("未知原生角色执行器".into());
            }
            if !["", "low", "medium", "high", "xhigh", "max"]
                .contains(&role.reasoning_effort.as_str())
            {
                return Err("推理强度无效".into());
            }
            if !["", "settings", "cli"].contains(&role.connection_mode.as_str())
                || (role.connection_mode == "cli" && ["glm", "deepseek", "mcp", "adapter"].contains(&role.provider.as_str())) {
                return Err("角色接入方式无效；此执行器不支持独立 CLI 登录".into());
            }
            if role.provider != "adapter" && !role.args.is_empty() {
                return Err("原生角色不接受覆盖只读权限的附加参数".into());
            }
            if role.provider == "mcp" {
                role.mcp
                    .as_ref()
                    .ok_or("MCP 角色尚未选择服务和模型工具")?
                    .validate()?;
            } else if role.mcp.is_some() {
                return Err("仅 MCP 执行器可保存 MCP 角色配置".into());
            }
            if role.provider == "adapter"
                && (!role.args.iter().any(|v| v.contains("{context}"))
                    || !role.args.iter().any(|v| v.contains("{report}")))
            {
                return Err("adapter 必须接收 {context} 与 {report} 文件路径".into());
            }
            if role.provider == "paseo"
                && (role.backend.is_empty()
                    || role.backend.len() > 200
                    || role.backend.chars().any(|character| {
                        !character.is_ascii_alphanumeric() && !"_./-".contains(character)
                    }))
            {
                return Err("Paseo 后端须为有效的 provider ID".into());
            }
        }
        for role in [&self.reviewer].into_iter().chain(self.referee.iter()) {
            if ["copilot", "kimi", "hermes"].contains(&role.provider.as_str()) {
                return Err("该执行器仅支持 Worker；审查和裁判须使用支持只读模式的执行器".into());
            }
            if role.provider == "paseo" && role.backend.split('/').next() != Some("claude") {
                return Err("Paseo 的只读审查仅支持 Claude plan 后端".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct WorkflowState {
    pub config: AgentTask,
    #[serde(default)]
    referee_inherits_reviewer: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    project_policies: BTreeMap<String, project_pipeline::Policy>,
    #[serde(default)]
    pub input_review_ledger: Option<PathBuf>,
    #[serde(default)]
    pub directory_project: Option<directory_project::DirectoryProject>,
    /// An outer evolution verifier holds merging without weakening publication checks.
    #[serde(default)]
    pub(crate) deferred_merge: bool,
    pub binding: RunBinding,
    pub workspace: PathBuf,
    pub checkpoint_directory: PathBuf,
    pub source_branch: String,
    pub task_branch: String,
    #[serde(default = "repositories::main_repository")]
    pub active_repository: String,
    #[serde(default)]
    pub repository_workspaces: BTreeMap<String, repositories::RepositoryWorkspace>,
    pub creation_fingerprint: String,
    pub calls: u64,
    pub elapsed_seconds: f64,
    pub created_at: u64,
    pub updated_at: u64,
    pub last_error: String,
    pub pending: Option<Value>,
    #[serde(default)]
    pub pending_phase: Option<RunPhase>,
    pub failed_stage: Option<RunPhase>,
    pub deliveries: Vec<Value>,
    #[serde(default)]
    pub requirement_queue: Vec<Value>,
    #[serde(default)]
    pub last_input_id: u64,
    #[serde(default)]
    pub report_repairs: u8,
    #[serde(default)]
    pub invalid_report: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalid_report_phase: Option<RunPhase>,
    #[serde(default)]
    pub active_since: Option<u64>,
    #[serde(default)]
    pub execution_receipts: Vec<crate::execution_evidence::Receipt>,
    #[serde(default)]
    pub sessions: BTreeMap<String, String>,
    #[serde(default)]
    pub paseo_programs: BTreeMap<String, PathBuf>,
    #[serde(default)]
    pub usage_reports: Vec<Value>,
    #[serde(default)]
    pub provider_usage: crate::provider_usage::UsageMeter,
    #[serde(default)]
    pub merge_verification: Option<Value>,
    #[serde(default)]
    pub integration_parent: Option<String>,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn control_signal(directory: &Path, control: &AtomicU8) -> u8 {
    if let (Some(data), Some(id)) = (
        directory.parent().and_then(Path::parent),
        directory.file_name(),
    ) {
        let path = data
            .join("native-control")
            .join(format!("{}.json", id.to_string_lossy()));
        match crate::control::read_control(path) {
            Ok(Some(crate::control::ControlAction::Pause)) => control.store(1, Ordering::Release),
            Ok(Some(crate::control::ControlAction::Stop)) | Err(_) => {
                control.store(2, Ordering::Release)
            }
            _ => {}
        }
    }
    control.load(Ordering::Acquire)
}
fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}
pub(crate) fn git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    Ok(git_output(cwd, args)?.trim().into())
}
pub(crate) fn source_checkout_blocker(root: &Path, branch: &str,
) -> Result<Option<&'static str>, String> {
    if git(root, &["rev-parse", "--abbrev-ref", "HEAD"])? != branch {
        return Ok(Some("原工作区分支已变化，保留提交等待合并"));
    }
    if !git(root, &["--no-optional-locks", "status", "--porcelain"])?.is_empty() {
        return Ok(Some("原工作区有未提交修改，保留提交等待合并"));
    }
    Ok(None)
}
fn git_output(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = crate::execution::background_command("git");
    crate::execution::restore_desktop_environment(&mut command);
    let output = command
        .arg("-C")
        .arg(crate::paths::external_path(cwd))
        .args(
            args.iter()
                .map(|value| crate::paths::external_argument(value)),
        )
        .output()
        .map_err(err)?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
pub fn read(directory: &Path) -> Result<WorkflowState, String> {
    let mut state: WorkflowState =
        serde_json::from_slice(&fs::read(directory.join("workflow.json")).map_err(err)?)
            .map_err(err)?;
    repositories::resolve_missing_source_branches(directory, &mut state)?;
    state.input_review_ledger = Some(directory.join("input-review-ledger.json"));
    account_usage(directory, &mut state, false)?;
    Ok(state)
}
fn account_usage(
    directory: &Path,
    state: &mut WorkflowState,
    include_active: bool,
) -> Result<(), String> {
    let completed = state
        .calls
        .saturating_sub(u64::from(!include_active && state.active_since.is_some()));
    let reports = state.provider_usage.reconcile(directory, completed)?;
    for report in reports {
        if !state.usage_reports.iter().any(|old| {
            old["call"] == report["call"]
                && old["usage"] == report["usage"]
                && old["cost_usd"] == report["cost_usd"]
        }) {
            state.usage_reports.push(report);
        }
    }
    Ok(())
}
impl WorkflowState {
    pub(crate) fn budget_block_reason(&self) -> Option<String> {
        let extra = match input_review::ledger(self.input_review_ledger.as_deref()) {
            Ok(value) => value,
            Err(error) => return Some(format!("无法读取需求分析用量：{error}")),
        };
        if self.calls.saturating_add(extra.calls) >= self.config.max_agent_calls
            || self.elapsed_seconds + extra.seconds >= self.config.max_runtime_seconds as f64
        {
            return Some("累计调用或运行时间已到上限，请追加预算后继续".into());
        }
        let mut meter = self.provider_usage.clone();
        input_review::merge_usage(&mut meter, &extra.usage);
        let missing = extra.calls.saturating_sub(extra.usage.accounted_calls);
        meter.unknown_token_turns += missing;
        meter.unknown_cost_turns += missing;
        meter.block_reason(self.config.max_tokens, self.config.max_cost_usd)
    }
    pub(crate) fn used_budget(&self) -> Value {
        let extra = input_review::ledger(self.input_review_ledger.as_deref()).unwrap_or_default();
        json!({"calls":self.calls.saturating_add(extra.calls),"seconds":self.elapsed_seconds+extra.seconds,"tokens":self.provider_usage.tokens.saturating_add(extra.usage.tokens),"cost_usd":self.provider_usage.cost_usd+extra.usage.cost_usd,"unknown_token_turns":self.provider_usage.unknown_token_turns+extra.usage.unknown_token_turns,"unknown_cost_turns":self.provider_usage.unknown_cost_turns+extra.usage.unknown_cost_turns})
    }
}
impl AgentTask {
    pub(crate) fn validate_resource_limits(&self) -> Result<(), String> {
        if [
            self.memory_mb,
            self.file_size_mb,
            self.max_history_mb,
            self.max_agent_state_mb,
            self.max_shared_cache_mb,
        ]
        .iter()
        .any(|v| *v > 1_048_576)
        {
            return Err("进程与共享存储上限须为 0–1048576 MB，0 表示不限制".into());
        }
        self.process_limits()
            .validate()
            .map_err(|e| e.to_string())?;
        if (self.memory_mb > 0 || self.file_size_mb > 0)
            && [&self.worker, &self.reviewer]
                .into_iter()
                .chain(self.referee.iter())
                .any(|r| r.provider == "paseo")
        {
            return Err("Paseo 的角色运行在独立 daemon 中，不能继承 CLI 的进程限制；请关闭进程上限或改用直接执行器".into());
        }
        Ok(())
    }
    pub(crate) fn process_limits(&self) -> crate::process_resources::ProcessLimits {
        crate::process_resources::ProcessLimits {
            memory_bytes: self.memory_mb * 1024 * 1024,
            file_bytes: self.file_size_mb * 1024 * 1024,
        }
    }
    pub(crate) fn authorized_budget(&self) -> Value {
        json!({"calls":self.max_agent_calls,"seconds":self.max_runtime_seconds,"tokens":self.max_tokens,"cost_usd":self.max_cost_usd,"memory_mb":self.memory_mb,"file_size_mb":self.file_size_mb,"max_history_mb":self.max_history_mb,"max_agent_state_mb":self.max_agent_state_mb,"max_shared_cache_mb":self.max_shared_cache_mb})
    }
}
pub fn progress(directory: &Path) -> Result<Value, String> {
    let state = read(directory)?;
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    let inspection = fs::read(
        directory
            .join("turns")
            .join(format!("{:06}", state.calls))
            .join("paseo-inspect.json"),
    )
    .ok()
    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let paseo_sessions: Vec<_> = state
        .paseo_programs
        .keys()
        .filter_map(|key| {
            let id = state.sessions.get(key)?;
            let observation = inspection.as_ref().filter(|value| value["agent_id"] == *id)
                .map(|value| json!({"agent_id":id,"observed_at":value["observed_at"],"state":{"status":value["state"]["status"]}}));
            Some(json!({"session_key":key,"agent_id":id,"observation":observation}))
        })
        .collect();
    let mut recovery_wait = crate::native_wait::status(directory)?;
    if recovery_wait
        .get("binding")
        .is_some_and(|binding| *binding != json!(state.binding))
    {
        recovery_wait = Value::Null;
    }
    let execution_blocker = checkpoint
        .receipts
        .get("/recovery/wait-source")
        .filter(|source| {
            recovery_wait["role_wait"] == true
                && recovery_wait["expected_calls"].as_u64() == Some(state.calls)
                && recovery_wait["binding"] == json!(state.binding)
                && source["report"]["input_revision"] == state.binding.input_revision
        })
        .map(|source| {
            let report = &source["report"];
            json!({
                "phase": source["phase"],
                "task_id": report["task_id"],
                "reason": report["blockers"].get(0)
                    .and_then(Value::as_str).map(|text| text.chars().take(400).collect::<String>()),
                "wait_condition": recovery_wait["condition"],
            })
        });
    let design_requirement = match checkpoint.phase {
        RunPhase::PlanAssignments => worker_design::next(&checkpoint).map(|(number, _)| number),
        RunPhase::Coverage => worker_design::pending(&checkpoint)
            .and_then(|detail| detail["number"].as_str())
            .or_else(|| design_review::current(&checkpoint).and_then(design_review::next).map(|(number, _)| number))
            .map(str::to_owned),
        _ => None,
    };
    let approval = plan_approval::status(&state, &checkpoint, false);
    let intervention = workflow_intervention(&state, &checkpoint, &approval, &recovery_wait);
    let mut result = json!({"input_reviews":input_review::status(directory)?,"input_review_usage":input_review::ledger(state.input_review_ledger.as_deref())?,"total_usage":state.used_budget(),"task_type":state.config.task_type,"directory_project":state.directory_project.as_ref().map(|p|&p.path),"repository":state.active_repository,"repositories":state.repository_workspaces,"calls":state.calls,"elapsed_seconds":state.elapsed_seconds,"error":state.last_error,"deliveries":state.deliveries,"acceptance":acceptance::status(&state,&checkpoint),"updated_at":state.updated_at,"phase":checkpoint.phase,"assignment":checkpoint.next_pending(),"accepted":checkpoint.accepted,"active_since":state.active_since,"usage_reports":state.usage_reports,"provider_usage":state.provider_usage,"max_tokens":state.config.max_tokens,"max_cost_usd":state.config.max_cost_usd,"max_storage_mb":state.config.max_storage_mb,"memory_mb":state.config.memory_mb,"file_size_mb":state.config.file_size_mb,"max_history_mb":state.config.max_history_mb,"max_agent_state_mb":state.config.max_agent_state_mb,"max_shared_cache_mb":state.config.max_shared_cache_mb,"resource_usage":crate::native_quota::saved(directory),"requirement_queue":state.requirement_queue,"pending_inputs":pending_inputs(directory)?,"paseo_sessions":paseo_sessions,"max_agent_calls":state.config.max_agent_calls,"max_runtime_seconds":state.config.max_runtime_seconds,"execution_policy":state.config.execution_policy(),"recovery_wait":recovery_wait,"recovery_followup":crate::native_followup::status(directory),"execution_blocker":execution_blocker,"intervention":intervention,"project_pipeline":state.project_policies,"recovery_replan_revision":report_correction::replan_revision(&state,&checkpoint),"plan_approval":approval});
    result["design_requirement"] = json!(design_requirement);
    Ok(result)
}

fn workflow_intervention(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    approval: &Value,
    wait: &Value,
) -> Option<Value> {
    if state.active_since.is_some() {
        return None;
    }
    let current_wait = matches!(wait["status"].as_str(), Some("waiting" | "starting"))
        && wait["expected_calls"].as_u64() == Some(state.calls)
        && (wait["resume_phase"] == json!(checkpoint.phase)
            || (checkpoint.phase == RunPhase::Waiting && wait["role_wait"] == true));
    if checkpoint.phase == RunPhase::Done && !current_wait {
        return None;
    }
    let (kind, responsible, next_action) = match approval["status"].as_str() {
        Some("plan_pending") => ("plan_confirmation", "user", "approve_plan"),
        Some("module_pending") => ("module_signoff", "user", "approve_module"),
        Some("escalated") => ("manual_recovery", "user", "review_failure"),
        _ if managed_limits::reason(checkpoint).is_some() => ("manual_recovery", "user", "review_failure"),
        _ if current_wait && wait["probe"]["kind"] == "budget_available" => {
            ("budget", "user", "adjust_budget")
        }
        _ if current_wait
            && wait["attempts"]
                .as_u64()
                .is_some_and(|count| count >= u64::from(crate::native_wait::MAX_RESUMES))
            && !matches!(
                wait["probe"]["kind"].as_str(),
                Some("session_cleanup" | "storage_available" | "shared_storage_available")
            ) =>
        {
            ("manual_recovery", "user", "review_failure")
        }
        _ if current_wait => ("external_wait", "environment", "check_wait_condition"),
        _ if checkpoint.phase == RunPhase::Recover => ("arbitration", "Referee", "review_recovery"),
        _ if !state.last_error.is_empty() => ("execution_failure", "operator", "review_failure"),
        _ => return None,
    };
    let reason = if current_wait {
        wait["condition"].as_str().unwrap_or(&state.last_error)} else {
        approval["reason"].as_str().unwrap_or(&state.last_error)
    };
    Some(json!({
        "kind":kind,"responsible":responsible,"next_action":next_action,"reason":reason,
        "phase":checkpoint.phase,"task_id":checkpoint.next_pending().map(|task| &task.id),
        "call":state.calls,"binding":state.binding
    }))
}
pub fn inherit_legacy(directory: &Path, legacy: Value) -> Result<(), String> {
    let mut state = read(directory)?;
    if state.calls != 0 || state.elapsed_seconds != 0.0 {
        return Err("只能在首次执行前继承旧任务预算".into());
    }
    state.calls = legacy["state"]["usage"]["agent_calls"]
        .as_u64()
        .unwrap_or(0);
    state.elapsed_seconds = legacy["state"]["usage"]["elapsed_s"]
        .as_f64()
        .unwrap_or(0.0);
    if !state.elapsed_seconds.is_finite() || state.elapsed_seconds < 0.0 {
        return Err("旧任务累计时间无效".into());
    }
    state.provider_usage = crate::provider_usage::UsageMeter::from_legacy(
        &legacy["state"]["usage"]["provider_reported"],
        state.calls,
    )?;
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    checkpoint.budget.used = serde_json::from_value(state.used_budget()).map_err(err)?;
    checkpoint.receipts.insert(
        "/legacy/accepted".into(),
        legacy["state"]["function_tasks"]["accepted"].clone(),
    );
    checkpoint
        .receipts
        .insert("/legacy/snapshot".into(), json!({"origin":legacy["origin"],"original_status":legacy["original_status"],"files":legacy["files"]}));
    let data_directory = directory
        .parent()
        .and_then(Path::parent)
        .ok_or("运行目录无效")?;
    checkpoint.receipts.insert(
        "/legacy/evidence".into(),
        crate::legacy_import::continuation_receipts(
            &legacy,
            data_directory,
            &state.config.repositories,
            &state.config.cwd,
        ),
    );
    if let Some(continuation) = legacy.get("continuation") {
        let mut relocated = BTreeMap::new();
        if let Some(originals) = continuation["current_attachments"].as_array() {
            for (original, local) in originals.iter().zip(&state.config.attachments) {
                relocated.insert(
                    original.as_str().ok_or("旧任务附件路径无效")?.to_owned(),
                    json!(local),
                );
            }
        }
        state.requirement_queue =
            serde_json::from_value(continuation["queue"].clone()).map_err(err)?;
        for (row_index, row) in state.requirement_queue.iter_mut().enumerate() {
            for (index, file) in row["attachments"]
                .as_array_mut()
                .ok_or("旧队列附件格式无效")?
                .iter_mut()
                .enumerate()
            {
                let path = PathBuf::from(file.as_str().ok_or("旧队列附件路径无效")?);
                let target = directory.join("inputs").join(format!(
                    "legacy-queued-{row_index}-{index}-{}",
                    path.file_name()
                        .ok_or("旧队列附件文件名无效")?
                        .to_string_lossy()
                ));
                fs::copy(&path, &target).map_err(err)?;
                relocated
                    .entry(path.to_string_lossy().into_owned())
                    .or_insert_with(|| json!(target));
                *file = json!(target);
            }
        }
        let mut history = continuation.clone();
        history["current_attachments"] = json!(state.config.attachments);
        history["queue"] = json!(state.requirement_queue);
        if let Some(records) = history["attachments"].as_object_mut() {
            for record in records.values_mut() {
                for file in record["files"].as_array_mut().ok_or("旧任务附件映射无效")? {
                    *file = relocated
                        .get(file.as_str().ok_or("旧任务附件映射路径无效")?)
                        .cloned()
                        .ok_or("旧任务附件尚未迁入任务目录")?;
                }
            }
        }
        checkpoint
            .receipts
            .insert("/legacy/requirements".into(), history);
    }
    state.checkpoint_directory = directory.join("legacy-continuation");
    persist_successor(directory, &mut state, &checkpoint)
}
fn persist(directory: &Path, state: &mut WorkflowState) -> Result<(), String> {
    state.updated_at = now();
    save_json(&directory.join("workflow.json"), state).map_err(err)
}
// AM-CONTRACT AUTO-02: 新代码任务按结构化需求和独立派单审核初始化。
// AM-CONTRACT PE-06: 按当前策略核对任务已登记的命令和采集器，并以原配置绑定初始化。
pub fn initialize(directory: &Path, id: &str, mut config: AgentTask) -> Result<(), String> {
    config.auto_merge = true;
    design::configure(&mut config);
    let project_policies = project_pipeline::configure(&mut config, None)?;
    let referee_inherits_reviewer = config.task_type == "code" && config.referee.is_none();
    if referee_inherits_reviewer {
        config.referee = Some(config.reviewer.clone());
    }
    config.validate()?;
    config.validate_service_limits(
        directory
            .parent()
            .and_then(Path::parent)
            .ok_or("任务数据目录无效")?,
    )?;
    let scanned = if let Some(selection) = &config.acceptance_plan {
        let (found, selected) = crate::project_checks::select(
            &crate::project_checks::ScanRequest {
                cwd: config.cwd.clone(),
                task_type: config.task_type.clone(),
                python: selection.python.clone(),
            },
            selection,
        )?;
        if selected.iter().any(|check| {
            !config
                .checks
                .values()
                .any(|command| command == &check.command)
        }) {
            return Err("所选检查与验收命令不一致，请重新选择或清除扫描选择后编辑命令".into());
        }
        Some((found, selected))
    } else {
        None
    };
    let creation = if project_policies.is_empty() {
        serde_json::to_vec(&config)
    } else {
        serde_json::to_vec(&(&config, &project_policies))
    };
    let fingerprint = crate::execution_evidence::digest(&creation.map_err(err)?);
    if directory.exists() {
        if let Ok(saved) = read(directory) {
            if saved.creation_fingerprint == fingerprint && !directory.join("turns").exists() {
                return Ok(());
            }
        }
        return Err("任务运行目录已存在".into());
    }
    let directory_project = if !config.cwd.join(".git").exists() {
        Some(directory_project::prepare(directory, &mut config)?)
    } else {
        None
    };
    let source_branch = git(&config.cwd, &["symbolic-ref", "--short", "HEAD"])?;
    if git(&config.cwd, &["rev-parse", "--verify", "HEAD"]).is_err() {
        let files = fs::read_dir(&config.cwd)
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        if !git(&config.cwd, &["for-each-ref", "--format=%(refname)"])?.is_empty()
            || !git(&config.cwd, &["ls-files", "--stage"])?.is_empty()
            || files.iter().any(|entry| entry.file_name() != ".git")
        {
            return Err(
                "当前分支尚无首次 Git 提交；请先提交项目基线再创建任务，已有文件和暂存区保持不变"
                    .into(),
            );
        }
        let tree = git(&config.cwd, &["mktree"])?;
        let commit = git(
            &config.cwd,
            &[
                "-c",
                "user.name=Auto Monitor",
                "-c",
                "user.email=auto-monitor@localhost",
                "-c",
                "commit.gpgSign=false",
                "commit-tree",
                &tree,
                "-m",
                "初始化空项目以创建原生任务",
            ],
        )?;
        git(
            &config.cwd,
            &[
                "update-ref",
                &format!("refs/heads/{source_branch}"),
                &commit,
                &"0".repeat(commit.len()),
            ],
        )?;
    }
    fs::create_dir_all(directory).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    let workspace = directory.join("checkout");
    let identity = crate::execution_evidence::digest(directory.to_string_lossy().as_bytes());
    let task_branch = format!("auto-monitor/{}-{id}", &identity[..16]);
    let mut setup = repositories::SetupGuard::default();
    git(
        &config.cwd,
        &[
            "worktree",
            "add",
            "-b",
            &task_branch,
            workspace.to_str().ok_or("工作区路径无效")?,
        ],
    )?;
    setup.remember(repositories::RepositoryWorkspace {
        source_root: config.cwd.clone(),
        source_branch: source_branch.clone(),
        task_branch: task_branch.clone(),
        workspace: workspace.clone(),
    })?;
    if let Some((found, selected)) = &scanned {
        if let Err(error) = crate::project_checks::validate_workspace(found, selected, &workspace) {
            drop(setup);
            let _ = fs::remove_dir(directory);
            return Err(error);
        }
    }
    if let Some(selection) = &config.acceptance_plan {
        let result = crate::project_checks::preflight(
            &crate::project_checks::ScanRequest {
                cwd: config.cwd.clone(),
                task_type: config.task_type.clone(),
                python: selection.python.clone(),
            },
            selection,
        )
        .unwrap_or_else(|error| json!({"ready":false,"executed":false,"errors":[error]}));
        save_json(&directory.join("acceptance-preflight.json"), &json!({"selection":selection,"observed_at":now(),"result":result,"acceptance":false,"note":"控制台创建时的运行前提快照；Worker 按当前工作副本准备环境并实际验证，不根据此快照判定验收"})).map_err(err)?;
    }
    let binding = RunBinding {
        run_id: id.into(),
        candidate_id: git(&workspace, &["rev-parse", "HEAD"])?,
        input_revision: format!("{}-{id}", now()),
    };
    let checkpoint = RunCheckpoint {
        binding: binding.clone(),
        phase: RunPhase::Plan,
        tasks: vec![],
        accepted: vec![],
        budget: RunBudget {
            authorized: serde_json::from_value(config.authorized_budget()).map_err(err)?,
            used: Default::default(),
        },
        receipts: if config.task_type != "code" && !config.managed_plan {
            BTreeMap::new()
        } else {
            BTreeMap::from([(crate::workflow_contract::REQUIRED.into(), json!(true))])
        },
    };
    let mut checkpoint = checkpoint;
    if config.task_type == "code" {
        checkpoint.receipts.insert(crate::development_sequence::REQUIRED.into(), json!(true));
        checkpoint.receipts.insert(worker_design::REQUIRED.into(), json!(1));
        checkpoint.receipts.insert(crate::development_sequence::ROOT.into(), json!(workspace));
    }
    if config.managed_plan {
        checkpoint.receipts.insert(plan_approval::REQUIRED.into(), json!(true));
    }
    if config.task_type == "design" {
        checkpoint.receipts.insert(design::REQUIRED.into(), json!(true));
        checkpoint.receipts.insert(design::MILESTONE_REVIEW.into(), json!(true));
    }
    create_run(directory, &checkpoint).map_err(err)?;
    let mut config = config;
    let inputs = directory.join("inputs");
    fs::create_dir_all(&inputs).map_err(err)?;
    let mut attached = Vec::new();
    for (index, path) in config.attachments.iter().enumerate() {
        let destination = inputs.join(format!(
            "{index}-{}",
            path.file_name().ok_or("附件文件名无效")?.to_string_lossy()
        ));
        fs::copy(path, &destination).map_err(err)?;
        attached.push(destination);
    }
    config.attachments = attached;
    let mut state = WorkflowState {
        config,
        referee_inherits_reviewer,
        project_policies,
        input_review_ledger: Some(directory.join("input-review-ledger.json")),
        directory_project,
        deferred_merge: false,
        binding,
        workspace,
        checkpoint_directory: directory.into(),
        source_branch,
        task_branch,
        active_repository: "main".into(),
        repository_workspaces: BTreeMap::new(),
        creation_fingerprint: fingerprint,
        calls: 0,
        elapsed_seconds: 0.,
        created_at: now(),
        updated_at: now(),
        last_error: String::new(),
        pending: None,
        pending_phase: None,
        failed_stage: None,
        deliveries: vec![],
        requirement_queue: vec![],
        last_input_id: 0,
        report_repairs: 0,
        invalid_report: None,
        invalid_report_phase: None,
        active_since: None,
        execution_receipts: vec![],
        sessions: BTreeMap::new(),
        paseo_programs: BTreeMap::new(),
        usage_reports: vec![],
        provider_usage: Default::default(),
        merge_verification: None,
        integration_parent: None,
    };
    repositories::initialize(directory, &mut state, &mut setup)?;
    persist(directory, &mut state)?;
    setup.complete();
    Ok(())
}

#[path = "agent_design.rs"]
pub(crate) mod design;
#[path = "agent_design_review.rs"]
pub(crate) mod design_review;
#[path = "agent_worker_design.rs"]
pub(crate) mod worker_design;
#[path = "directory_project.rs"]
pub(crate) mod directory_project;
#[path = "agent_execution_policy.rs"]
mod execution_policy;
#[path = "agent_history.rs"]
pub(crate) mod history;
#[path = "input_review.rs"]
pub(crate) mod input_review;
#[path = "monitor_diagnosis.rs"]
pub(crate) mod monitor_diagnosis;
#[path = "agent_managed_limits.rs"]
pub(crate) mod managed_limits;
#[path = "agent_phase_progress.rs"]
pub(crate) mod phase_progress;
#[path = "agent_plan_approval.rs"]
pub(crate) mod plan_approval;
#[path = "agent_plan_freeze.rs"]
pub(crate) mod plan_freeze;
#[path = "project_pipeline.rs"]
pub(crate) mod project_pipeline;
#[path = "agent_turn.rs"]
mod turn;
use turn::invoke;

pub enum WorkflowOutcome {
    Complete,
    Paused,
    Stopped,
    Waiting(String),
}

/// Continue one durable workflow without repeating captured role output.
// AM-CONTRACT AUTO-03: 自动接续已审核代码流程，保留验证门及累计实施额度。
// AM-CONTRACT CSR-03: 本地执行器初始化失败保留原阶段与累计预算。
pub fn run(
    directory: &Path,
    control: &AtomicU8,
    mut emit: impl FnMut(&str, &[u8]),
) -> Result<WorkflowOutcome, String> {
    recover_input_update(directory)?;
    report_correction::recover(directory)?;
    delivery::recover_merge(directory)?;
    delivery::recover_conflict(directory)?;
    delivery::recover_source_publication(directory)?;
    crate::native_wait::started(directory)?;
    let mut state = read(directory)?;
    state.config.auto_merge = true;
    if let Err(reason) = project_pipeline::verify_current(&state) {
        state.last_error = reason.clone();
        persist(directory, &mut state)?;
        return crate::native_wait::defer(
            directory,
            &state,
            crate::native_wait::WaitProbe::ProjectPolicyReady,
            reason,
        );
    }
    if let Some(started) = state.active_since.take() {
        state.elapsed_seconds += now().saturating_sub(started) as f64;
        let call = directory.join("turns").join(format!("{:06}", state.calls));
        if let Ok(bytes) = fs::read(call.join("execution.json")) {
            let execution: Value = serde_json::from_slice(&bytes).map_err(err)?;
            if execution["exit_code"] == 0 && execution["interruption"].is_null() {
                if let Ok(bytes) = fs::read(call.join("report.json")) {
                    state.pending = Some(serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                        Value::String(String::from_utf8_lossy(&bytes).into_owned())
                    }));
                    state.pending_phase = Some(
                        open_run(&state.checkpoint_directory, &state.binding)
                            .map_err(err)?
                            .phase,
                    );
                }
            }
        }
        account_usage(directory, &mut state, true)?;
    }
    // Keep the budget receipt consistent when recovery consumes saved output without a new call.
    let mut recovered_checkpoint =
        open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    recovered_checkpoint.budget.used = serde_json::from_value(state.used_budget()).map_err(err)?;
    recovered_checkpoint.budget.authorized =
        serde_json::from_value(state.config.authorized_budget()).map_err(err)?;
    plan_approval::consume_resume_request(&mut recovered_checkpoint);
    save_run(&state.checkpoint_directory, &recovered_checkpoint).map_err(err)?;
    persist(directory, &mut state)?;
    loop {
        if let Err(error) = turn::quiesce_paseo_sessions(directory, &mut state, control) {
            state.last_error = format!("Paseo 遗留会话清理失败，等待会话服务恢复：{error}");
            persist(directory, &mut state)?;
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::SessionCleanup,
                state.last_error.clone(),
            );
        }
        match control_signal(directory, control) {
            2 => {
                let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
                crate::workflow_routes::transition(checkpoint.phase, "Human", "stop", RunPhase::Stopped)?;
                return Ok(WorkflowOutcome::Stopped);
            }
            1 => {
                let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
                crate::workflow_routes::transition(checkpoint.phase, "Human", "pause", RunPhase::Paused)?;
                return Ok(WorkflowOutcome::Paused);
            }
            _ => {}
        }
        inputs::apply(directory, &mut state)?;
        let journal = state.checkpoint_directory.clone();
        let mut checkpoint = open_run(&journal, &state.binding).map_err(err)?;
        repositories::prepare(directory, &mut state, &checkpoint)?;
        if state.config.task_type == "code" {
            plan_freeze::record_input(&state, &mut checkpoint);
            checkpoint.receipts.insert(crate::development_sequence::REQUIRED.into(), json!(true));
            checkpoint.receipts.insert(crate::development_sequence::ROOT.into(), json!(state.workspace));
            checkpoint.receipts.insert(crate::development_sequence::ROOTS.into(), json!(state.repository_workspaces.iter().map(|(name, repo)| (name.clone(), repo.workspace.clone())).collect::<BTreeMap<_,_>>()));
            save_run(&journal, &checkpoint).map_err(err)?;
        }
        if (state.config.task_type == "code" && checkpoint.phase == RunPhase::PlanAssignments)
            || checkpoint.phase == RunPhase::Execute
        {
            let (stage, result) = if checkpoint.phase == RunPhase::PlanAssignments {
                ("Reviewer 需求落盘", plan_freeze::persist_requirements(directory, &mut checkpoint))
            } else {
                ("详设冻结", plan_freeze::persist(directory, &state, &mut checkpoint))
            };
            match result {
                Ok(true) => save_run(&journal, &checkpoint).map_err(err)?,
                Ok(false) => {}
                Err(error) => {
                    state.last_error = format!("{stage}未完成：{error}");
                    persist(directory, &mut state)?;
                    return Err(state.last_error);
                }
            }
        }
        if checkpoint.phase == RunPhase::Execute
            && state.pending.is_none()
            && !checkpoint.receipts.contains_key("/worker/input-tree")
        {
            let tree = candidate_tree(&state.workspace, &directory.join("input-index"))?;
            let candidate_id = repositories::candidate_id(&state, &tree);
            if state.binding.candidate_id != candidate_id {
                state.binding.candidate_id = candidate_id;
                state.checkpoint_directory = directory.join("candidates").join(format!(
                    "{}-{}-{tree}",
                    state.calls, state.active_repository
                ));
                checkpoint.binding = state.binding.clone();
                checkpoint
                    .receipts
                    .insert("/worker/input-tree".into(), json!(tree));
                persist_successor(directory, &mut state, &checkpoint)?;
                continue;
            }
            checkpoint.receipts.insert("/worker/input-tree".into(), json!(tree));
            save_run(&journal, &checkpoint).map_err(err)?;
        }
        // Routing is committed before the outer journal. On restart consume an
        // already-routed report instead of invoking its role or publishing twice.
        if state.pending.as_ref().is_some_and(|report| {
            state.pending_phase.is_some_and(|phase| phase != checkpoint.phase
                || phase == RunPhase::Coverage && design_review::already_routed(&checkpoint, report)
                || phase == RunPhase::PlanAssignments && worker_design::already_routed(&checkpoint, report))
        })
        {
            if checkpoint.phase == RunPhase::Waiting {
                if let Some(condition) = state
                    .pending
                    .as_ref()
                    .and_then(|r| r["wait_condition"].as_str())
                {
                    state.last_error = condition.to_owned();
                }
            }
            state.pending = None;
            state.pending_phase = None;
            if matches!(checkpoint.phase, RunPhase::Coverage | RunPhase::PlanAssignments) {
                state.report_repairs = 0;
                state.invalid_report = None;
                state.invalid_report_phase = None;
                state.last_error.clear();
            }
            if checkpoint.phase == RunPhase::Execute {
                if delivery::check_gate(&state, &checkpoint)
                    .is_some_and(|gate| gate["repairing"] == true)
                {
                    // The publication gate was committed before the workflow
                    // acknowledged the review. Keep the candidate's binding.
                    state.report_repairs = 0;
                    state.invalid_report = None;
                    state.invalid_report_phase = None;
                } else {
                    checkpoint.receipts.remove("/worker/input-tree");
                save_run(&journal, &checkpoint).map_err(err)?;
                }
            }
            persist(directory, &mut state)?;
            continue;
        }
        // Older checkpoints can retain a report already rejected after all
        // format repairs. Resume the original role instead of replaying that
        // same report forever. Valid captured reports still route without a call.
        if state.report_repairs >= 2 && state.last_error.starts_with("report-format:") {
            if let Some(report) = state.pending.as_ref() {
                if let Err(error) =
                    turn::validated_report(checkpoint.phase, &state, &checkpoint, report)
                {
                    state.last_error = error;
                    let phase = state.pending_phase.unwrap_or(checkpoint.phase);
                    let report = state.pending.take().unwrap();
                    report_correction::capture_invalid(&mut state, phase, report);
                    persist(directory, &mut state)?;
                    emit(
                        "stdout",
                        "已保留无效报告，将由原角色修正格式后继续。\n".as_bytes(),
                    );
                }
            }
        }
        if checkpoint.phase == RunPhase::Done {
            if let Err(reason) = repositories::verify_final_evidence(&state) {
                state.last_error = reason.clone();
                persist(directory, &mut state)?;
                return crate::native_wait::defer(
                    directory, &state, crate::native_wait::WaitProbe::FinalEvidenceReady, reason,
                );
            }
            if !state.last_error.is_empty() {
                state.last_error.clear();
                persist(directory, &mut state)?;
            }
            directory_project::publish(directory, &mut state)?;
            repositories::complete(directory, &state, &checkpoint)?;
            if inputs::apply(directory, &mut state)? && state.binding != checkpoint.binding {
                continue;
            }
            if state.requirement_queue.is_empty() {
                if let Err(error) = cleanup_completed(directory) {
                    emit(
                        "stderr",
                        format!("交付已完成，工作副本清理保留现场：{error}\n").as_bytes(),
                    );
                }
                return Ok(WorkflowOutcome::Complete);
            }
            let next = state.requirement_queue.remove(0);
            let text = next["text"].as_str().ok_or("后续需求缺少文本")?;
            if let Some(paths) = next["attachments"].as_array() {
                for path in paths {
                    state
                        .config
                        .attachments
                        .push(PathBuf::from(path.as_str().ok_or("后续附件路径无效")?));
                }
            }
            if !state.workspace.exists() {
                git(
                    state.source_root(),
                    &[
                        "worktree",
                        "add",
                        state.workspace.to_str().ok_or("工作副本路径无效")?,
                        &state.task_branch,
                    ],
                )?;
            }
            state
                .config
                .requirement
                .push_str(&format!("\n\n[后续需求 {}]\n{text}", now()));
            update_input(directory, &mut state, &mut checkpoint)?;
            continue;
        }
        if let Some(reason) = managed_limits::reason(&checkpoint) {
            return Ok(WorkflowOutcome::Waiting(reason.into()));
        }
        if checkpoint.phase == RunPhase::Waiting {
            return crate::native_wait::defer_role(directory, &state, &checkpoint);
        }
        if checkpoint.phase == RunPhase::Recover {
            if crate::recovery::worker_replan_pending(&checkpoint) {
                state.failed_stage = Some(RunPhase::Execute);
            }
            if state.config.referee.is_none() && state.pending.is_none() {
                state.last_error = "当前恢复需要 Referee 裁决；请配置 Referee 或由人工处理，已有候选和报告已保留".into();
                persist(directory, &mut state)?;
                return crate::native_wait::defer(directory, &state,
                    crate::native_wait::WaitProbe::ConfigurationChanged, state.last_error.clone());
            }
        }
        let evidence_gate = delivery::check_gate(&state, &checkpoint);
        let evidence_tree = evidence_gate
            .filter(|gate| checkpoint.phase == RunPhase::Execute && gate["repairing"] == true)
            .and_then(|gate| gate["current_tree"].as_str())
            .map(str::to_owned);
        let collecting_evidence = evidence_tree.is_some();
        let recovering_evidence = checkpoint.phase == RunPhase::Recover
            && evidence_gate.is_some_and(|gate| {
                gate["repairing"] == true || gate["attempts"].as_u64().unwrap_or(0) > 1
            });
        if recovering_evidence && state.config.referee.is_none() {
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::ConfigurationChanged,
                "交付证据仍不满足发布条件。请配置 Referee 或在原任务补充取证和复验要求".into(),
            );
        }
        if plan_approval::freeze_automatic_plan(&state, &mut checkpoint) {
            save_run(&journal, &checkpoint).map_err(err)?;
        }
        if plan_approval::pending(&state, &checkpoint) {
            let reason = "开发方案已准备好，请在需求页确认当前版本后继续";
            state.last_error = reason.into();
            persist(directory, &mut state)?;
            return Ok(WorkflowOutcome::Waiting(reason.into()));
        }
        if state.config.managed_plan && checkpoint.phase == RunPhase::Execute
            && checkpoint.next_pending().is_none()
        {
            let reason = "当前模块的前置验收尚未满足，请核对方案中的依赖和复验顺序";
            state.last_error = reason.into();
            persist(directory, &mut state)?;
            return Ok(WorkflowOutcome::Waiting(reason.into()));
        }
        if state.pending.is_none() && !collecting_evidence && state.report_repairs == 0 {
            if let Some(reason) = managed_limits::attempt_limit(&checkpoint) {
                if state.config.task_type == "code" && checkpoint.phase == RunPhase::Execute
                    && state.config.referee.is_some()
                    && managed_limits::request_limit_ruling(&mut checkpoint)
                {
                    crate::workflow_routes::transition(RunPhase::Execute, "Watcher", "attempts_exhausted", RunPhase::Recover)?;
                    checkpoint.phase = RunPhase::Recover;
                    state.failed_stage = Some(RunPhase::Execute);
                    state.last_error = reason.into();
                    save_run(&journal, &checkpoint).map_err(err)?;
                    persist(directory, &mut state)?;
                    continue;
                }
                state.last_error = reason.into();
                managed_limits::escalate(&mut checkpoint, reason);
                save_run(&journal, &checkpoint).map_err(err)?;
                persist(directory, &mut state)?;
                return Ok(WorkflowOutcome::Waiting(reason.into()));
            }
        }
        if checkpoint.phase == RunPhase::Review {
            crate::workflow_contract::require_verified(&checkpoint)?;
        }
        if crate::workflow_contract::enabled(&checkpoint) {
            if state.pending.is_none() && crate::workflow_contract::recheck_staged_candidate(&mut checkpoint)? {
                save_run(&journal, &checkpoint).map_err(err)?;
                emit("stdout", "已保留旧阶段检查失败记录，按当前里程碑范围复验保存的候选。\n".as_bytes());
            }
            if checkpoint.phase == RunPhase::Execute
                && !state.config.managed_plan
                && state.pending.is_none()
                && !(state.config.task_type == "code" && managed_limits::final_attempt_available(&checkpoint))
                && !crate::workflow_contract::may_attempt(
                    &checkpoint,
                    state
                        .config
                        .development_kind
                        .map_or(5, DevelopmentKind::round_limit),
                )?
            {
                state.last_error =
                    "当前派单达到验证轮数上限或连续三次出现相同错误，需要人工处理".into();
                if state.config.task_type == "code" && state.config.referee.is_some()
                    && managed_limits::request_limit_ruling(&mut checkpoint)
                {
                    crate::workflow_routes::transition(RunPhase::Execute, "Watcher", "attempts_exhausted", RunPhase::Recover)?;
                    checkpoint.phase = RunPhase::Recover;
                    state.failed_stage = Some(RunPhase::Verify);
                    save_run(&journal, &checkpoint).map_err(err)?;
                    persist(directory, &mut state)?;
                    continue;
                }
                persist(directory, &mut state)?;
                return crate::native_wait::defer(
                    directory,
                    &state,
                    crate::native_wait::WaitProbe::ConfigurationChanged,
                    state.last_error.clone(),
                );
            }
            if checkpoint.phase == RunPhase::Arbitrate && state.config.referee.is_none() {
                state.last_error = "当前争议需要配置 Referee 后继续裁决".into();
                persist(directory, &mut state)?;
                return crate::native_wait::defer(
                    directory,
                    &state,
                    crate::native_wait::WaitProbe::ConfigurationChanged,
                    state.last_error.clone(),
                );
            }
        }
        if directory_bytes(directory)? > state.config.max_storage_mb * 1024 * 1024 {
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::StorageAvailable,
                "项目执行数据超过配置的 MB 上限；请先清理临时产物，证据仍保留".into(),
            );
        }
        if state.pending.is_none() {
            let (reason, _) = crate::native_quota::gate(directory, &state)
                .unwrap_or_else(|error| (Some(format!("共享存储统计失败：{error}")), Value::Null));
            if let Some(reason) = reason {
                return crate::native_wait::defer(
                    directory,
                    &state,
                    crate::native_wait::WaitProbe::SharedStorageAvailable,
                    reason,
                );
            }
        }
        // Automatic design acceptance resumes through its controller gate;
        // its publication summary is not a captured Reviewer protocol report.
        let staged_review = if checkpoint.phase == RunPhase::Review
            && design::automatic_check(&checkpoint)?.is_none()
        {
            let integrated = delivery::Integration::current(&checkpoint, &state)?
                .filter(|staged| {
                    staged
                        .result
                        .as_ref()
                        .is_some_and(|result| result["passed"] == true)
                })
                .map(|staged| staged.review);
            integrated.or_else(|| delivery::refreshed_review(&checkpoint))
        } else {
            None
        };
        if state.pending.is_none() && state.invalid_report.is_none() && staged_review.is_none() {
            if let Some(check) = design::automatic_check(&checkpoint)? {
                crate::supervisor::publication_gate(&journal, &state.binding, &state.binding.input_revision, &Value::Null,
                )
                    .map_err(turn::routing_error)?;
                let mut accepted = checkpoint.clone();
                accepted.phase = crate::supervisor::accept_current_assignment(&mut accepted)
                    .map_err(turn::routing_error)?;
                let report = json!({
                    "task_id":check["task_id"], "summary":"界面设计客观检查通过",
                    "evidence":check["checks"].as_array().into_iter().flatten()
                        .flat_map(|row| row["artifact_paths"].as_array().into_iter().flatten())
                        .collect::<Vec<_>>()
                });
                if !publish(directory, &mut state, &report, Some(check))?.require_published()? {
                    continue;
                }
                accepted.receipts.remove("/worker/input-tree");
                save_run(&journal, &accepted).map_err(err)?;
                emit("stdout", format!("派单 {} 的界面设计客观检查已通过并保存。\n", check["task_id"]).as_bytes(),
                );
                continue;
            }
        }
        if let Some(reason) = state.budget_block_reason().filter(|_| {
            state.pending.is_none()
                && staged_review.is_none()
                && !matches!(
                    checkpoint.phase,
                    RunPhase::SpecCheck
                        | RunPhase::Verify
                        | RunPhase::ArbitrationCheck
                        | RunPhase::Integrate
                )
        }) {
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::BudgetAvailable,
                reason,
            );
        }
        if matches!(
            checkpoint.phase,
            RunPhase::SpecCheck
                | RunPhase::Verify
                | RunPhase::ArbitrationCheck
                | RunPhase::Integrate
        ) && state.elapsed_seconds >= state.config.max_runtime_seconds as f64
        {
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::BudgetAvailable,
                "累计运行时间预算已耗尽，已保存待检查工件".into(),
            );
        }
        if state.pending.is_none() && staged_review.is_none() {
            let before = checkpoint.receipts.get(phase_progress::RECEIPT).cloned();
            match phase_progress::observe(&mut checkpoint, state.config.referee.is_some())? {
                phase_progress::Decision::Continue => {
                    if checkpoint.receipts.get(phase_progress::RECEIPT) != before.as_ref() {
                        save_run(&journal, &checkpoint).map_err(err)?;
                    }
                }
                phase_progress::Decision::Arbitrate(reason) => {
                    state.last_error = reason;
                    state.failed_stage = Some(checkpoint.phase);
                    state.invalid_report = None;
                    state.invalid_report_phase = None;
                    state.report_repairs = 0;
                    persist(directory, &mut state)?;
                    checkpoint.phase = RunPhase::Recover;
                    save_run(&journal, &checkpoint).map_err(err)?;
                    continue;
                }
                phase_progress::Decision::Block(reason) => {
                    save_run(&journal, &checkpoint).map_err(err)?;
                    state.last_error = reason.clone();
                    persist(directory, &mut state)?;
                    return crate::native_wait::defer(
                        directory, &state, crate::native_wait::WaitProbe::ConfigurationChanged, reason,
                    );
                }
            }
        }
        if checkpoint.phase == RunPhase::SpecCheck {
            if let Some(proposal) = checkpoint.receipts.get(crate::workflow_contract::PROPOSAL) {
                let requirements = crate::workflow_contract::draft(proposal)?.unwrap_or_default();
                let tests = crate::workflow_contract::replanning_tests(&checkpoint, proposal, &requirements)?;
                if let Err(reason) = verification::validate_test_shells(&tests) {
                    report_correction::capture_invalid(&mut state, RunPhase::Plan, proposal.clone());
                    state.last_error = format!("report-format: {reason}");
                    state.report_repairs = 1;
                    checkpoint.phase = RunPhase::Plan;
                    persist(directory, &mut state)?;
                    save_run(&journal, &checkpoint).map_err(err)?;
                    continue;
                }
            }
            let mut attempts = checkpoint
                .receipts
                .get(crate::workflow_contract::SPEC_CHECK)
                .filter(|receipt| receipt["input_revision"] == state.binding.input_revision)
                .and_then(|receipt| receipt["attempts"].as_u64())
                .unwrap_or(0);
            let recovery = checkpoint.receipts.get(report_correction::SPEC_REPLAN)
                .filter(|receipt| receipt["binding"] == json!(state.binding));
            if let (Some(recovery), Some(proposal)) = (recovery, checkpoint.receipts.get(crate::workflow_contract::PROPOSAL)) {
                let fingerprint = report_correction::spec_fingerprint(proposal);
                if recovery["original_proposal_digest"] != fingerprint
                    && checkpoint.receipts.get(crate::workflow_contract::SPEC_CHECK)
                        .is_none_or(|previous| previous["recovery_revision"] != recovery["revision"]) {
                    attempts = 0;
                }
            }
            if attempts >= 3 {
                return crate::native_wait::defer(
                    directory,
                    &state,
                    crate::native_wait::WaitProbe::ConfigurationChanged,
                    "需求基线检查在两次重写后仍未通过，需要人工检查验收测试".into(),
                );
            }
            let started = Instant::now();
            let result = verification::spec_check(directory, &state, &checkpoint, control);
            state.elapsed_seconds += started.elapsed().as_secs_f64();
            persist(directory, &mut state)?;
            match result {
                Ok(Some(mut result)) => {
                    let passed = result["passed"] == true;
                    result["attempts"] = json!(if passed { 0 } else { attempts + 1 });
                    result["input_revision"] = json!(state.binding.input_revision);
                    if let Some(recovery) = recovery {
                        result["recovery_revision"] = recovery["revision"].clone();
                    }
                    if let Some(previous) = checkpoint.receipts.get(crate::workflow_contract::SPEC_CHECK) {
                        let digest = crate::execution_evidence::digest(previous.to_string().as_bytes());
                        checkpoint.receipts.insert(format!("/contract/spec-check-history/{digest}"), previous.clone());
                    }
                    checkpoint
                        .receipts
                        .insert(crate::workflow_contract::SPEC_CHECK.into(), result);
                    let target = if passed {
                        if checkpoint
                            .receipts
                            .contains_key(crate::workflow_contract::REQUIRED)
                        {
                            let report = checkpoint
                                .receipts
                                .get(crate::workflow_contract::PROPOSAL)
                                .ok_or("缺少待冻结的需求")?
                                .clone();
                            verification::freeze_draft(&state, &mut checkpoint, &report)?;
                            RunPhase::PlanAssignments
                        } else {
                            RunPhase::Coverage
                        }
                    } else if attempts + 1 >= 3 {
                        RunPhase::SpecCheck
                    } else {
                        RunPhase::Plan
                    };
                    checkpoint.phase = crate::workflow_routes::transition(
                        RunPhase::SpecCheck, "Tool", if passed { "pass" } else { "reject" }, target,
                    )?;
                    // Retain the failed proposal as input for the next draft.
                    save_run(&journal, &checkpoint).map_err(err)?;
                    emit(
                        "stdout",
                        match (passed, state.config.development_kind) {
                            (true, Some(DevelopmentKind::Refactor)) => {
                                "重构基线检查通过，已记录改动前的行为和指标。\n"
                            }
                            (true, _) => "需求基线检查通过，验收断言按预期失败。\n",
                            (false, Some(DevelopmentKind::Refactor)) => {
                                "重构基线检查未通过，退回重写。\n"
                            }
                            (false, _) => "需求基线未出现预期失败，退回重写。\n",
                        }
                        .as_bytes(),
                    );
                }
                Ok(None) => {}
                Err(error) => {
                    return crate::native_wait::defer(
                        directory,
                        &state,
                        crate::native_wait::WaitProbe::ConfigurationChanged,
                        error,
                    )
                }
            }
            continue;
        }
        if checkpoint.phase == RunPhase::Integrate {
            let mut staged = delivery::Integration::current(&checkpoint, &state)?
                .ok_or("合入阶段缺少与当前候选绑定的验收记录")?;
            let started = Instant::now();
            let result =
                verification::integration_check(directory, &state, &checkpoint, &staged, control);
            state.elapsed_seconds += started.elapsed().as_secs_f64();
            persist(directory, &mut state)?;
            match result {
                Ok(Some(result)) if result["passed"] == true => {
                    staged.result = Some(result);
                    checkpoint
                        .receipts
                        .insert(delivery::INTEGRATION.into(), json!(staged));
                    checkpoint.phase = crate::workflow_routes::transition(
                        RunPhase::Integrate, "Tool", "pass", RunPhase::Review,
                    )?;
                    save_run(&journal, &checkpoint).map_err(err)?;
                    emit(
                        "stdout",
                        "合入候选全量回归通过，继续发布已审核的提交。\n".as_bytes(),
                    );
                }
                Ok(Some(result)) => {
                    let checks = failed_check_ids(&result);
                    checkpoint.receipts.remove(delivery::INTEGRATION);
                    crate::workflow_contract::finish_verification(&mut checkpoint, result)?;
                    state.merge_verification = None;
                    state.last_error = "合入候选回归失败，已保留候选和原始回执并退回 Worker".into();
                    route_failed_readonly_check(&mut state, &mut checkpoint, RunPhase::Integrate, &checks,
                    );
                    persist(directory, &mut state)?;
                    save_run(&journal, &checkpoint).map_err(err)?;
                    emit("stdout", format!("{}。\n", state.last_error).as_bytes());
                }
                Ok(None) => {}
                Err(error) => {
                    return crate::native_wait::defer(
                        directory,
                        &state,
                        crate::native_wait::WaitProbe::ConfigurationChanged,
                        error,
                    );
                }
            }
            continue;
        }
        if checkpoint.phase == RunPhase::ArbitrationCheck {
            let started = Instant::now();
            let result = verification::arbitration_check(directory, &state, &checkpoint, control);
            state.elapsed_seconds += started.elapsed().as_secs_f64();
            persist(directory, &mut state)?;
            match result {
                Ok(Some(result)) => {
                    crate::workflow_contract::finish_arbitration_check(&mut checkpoint, result)?;
                    crate::workflow_routes::transition(
                        RunPhase::ArbitrationCheck, "Tool", "complete", checkpoint.phase,
                    )?;
                    save_run(&journal, &checkpoint).map_err(err)?;
                    emit(
                        "stdout",
                        "争议检查复验完成，已把原始证据交给 Referee。\n".as_bytes(),
                    );
                }
                Ok(None) => {}
                Err(error) => {
                    return crate::native_wait::defer(
                        directory,
                        &state,
                        crate::native_wait::WaitProbe::ConfigurationChanged,
                        error,
                    );
                }
            }
            continue;
        }
        if checkpoint.phase == RunPhase::Verify {
            let started = Instant::now();
            let result = verification::run(directory, &mut state, &mut checkpoint, control);
            state.elapsed_seconds += started.elapsed().as_secs_f64();
            persist(directory, &mut state)?;
            match result {
                Ok(Some(result)) => {
                    let passed = result["passed"] == true;
                    let checks = failed_check_ids(&result);
                    verification::record_publication_evidence(
                        &mut state,
                        &mut checkpoint,
                        &result,
                    )?;
                    persist(directory, &mut state)?;
                    crate::workflow_contract::finish_verification(&mut checkpoint, result)?;
                    if passed {
                        state.last_error.clear();
                    } else {
                        checkpoint.receipts.remove(delivery::OBJECTIVE_REFRESH);
                        state.last_error = "候选未通过客观检查".into();
                        route_failed_readonly_check(&mut state, &mut checkpoint, RunPhase::Verify, &checks,
                        );
                    }
                    save_run(&journal, &checkpoint).map_err(err)?;
                    persist(directory, &mut state)?;
                    emit(
                        "stdout",
                        if passed && design::automatic_check(&checkpoint)?.is_some() {
                            "客观检查通过，准备保存界面设计检查结论。\n".to_owned()
                        } else if passed {
                            "客观检查通过，候选交给 Reviewer。\n".to_owned()
                        } else if state.config.managed_plan && readonly_assignment(&checkpoint) {
                            format!("{}。\n", state.last_error)
                        } else {
                            "客观检查未通过，候选退回 Worker。\n".to_owned()
                        }.as_bytes(),
                    );
                }
                Ok(None) => {}
                Err(error) => {
                    return crate::native_wait::defer(
                        directory,
                        &state,
                        crate::native_wait::WaitProbe::ConfigurationChanged,
                        error,
                    )
                }
            }
            continue;
        }
        if state.config.task_type == "code" && state.merge_verification.is_none() {
            if matches!(checkpoint.phase, RunPhase::Execute | RunPhase::Review) {
                verification::candidate_gates::restore_baseline(directory, &state, &mut checkpoint)?;
            }
            let gate = if checkpoint.phase == RunPhase::Execute {
                crate::development_sequence::prepare(&state.workspace, &mut checkpoint)
            } else if checkpoint.phase == RunPhase::Review {
                crate::development_sequence::submission(&state.workspace, &checkpoint, &[]).map(|_|())
            } else { Ok(()) };
            if let Err(error) = gate {
                checkpoint.receipts.insert("/development/blocked".into(),json!({"binding":state.binding,"reason":error}));
                state.last_error = error.clone();
                save_run(&journal, &checkpoint).map_err(err)?;
                persist(directory, &mut state)?;
                return Ok(WorkflowOutcome::Waiting(error));
            }
            save_run(&journal, &checkpoint).map_err(err)?;
        }
        let report = if let Some(pending) = state.pending.clone().or(staged_review) {
            pending
        } else {
            if let Err(error) = state.config.validate_service_limits(
                directory
                    .parent()
                    .and_then(Path::parent)
                    .ok_or("任务数据目录无效")?,
            ) {
                state.last_error = error.clone();
                persist(directory, &mut state)?;
                return crate::native_wait::defer(
                    directory,
                    &state,
                    crate::native_wait::WaitProbe::ConfigurationChanged,
                    error,
                );
            }
            if checkpoint.phase == RunPhase::Execute
                && !checkpoint.receipts.contains_key("/worker/input-tree")
            {
                let tree = candidate_tree(&state.workspace, &directory.join("input-index"))?;
                checkpoint
                    .receipts
                    .insert("/worker/input-tree".into(), json!(tree));
                save_run(&journal, &checkpoint).map_err(err)?;
            }
            {
                let _reservation = input_review::budget_lock(directory)?;
                if let Some(reason) = state.budget_block_reason() {
                    return crate::native_wait::defer(
                        directory,
                        &state,
                        crate::native_wait::WaitProbe::BudgetAvailable,
                        reason,
                    );
                }
                state.calls += 1;
                state.active_since = Some(now());
                if checkpoint.phase == RunPhase::Execute
                    && managed_limits::enabled(&checkpoint)
                    && !collecting_evidence
                    && state.report_repairs == 0
                {
                    managed_limits::record_attempt(&mut checkpoint);
                    save_run(&journal, &checkpoint).map_err(err)?;
                }
                persist(directory, &mut state)?;
            }
            let started = Instant::now();
            let response = invoke(directory, &mut state, &checkpoint, control, &mut emit);
            state.elapsed_seconds += started.elapsed().as_secs_f64();
            state.active_since = None;
            account_usage(directory, &mut state, true)?;
            checkpoint.budget.used = serde_json::from_value(state.used_budget()).map_err(err)?;
            save_run(&journal, &checkpoint).map_err(err)?;
            match response {
                Ok(report) => {
                    state.pending = Some(report.clone());
                    state.pending_phase = Some(checkpoint.phase);
                    persist(directory, &mut state)?;
                    report
                }
                Err(error) => {
                    state.last_error = error.clone();
                    persist(directory, &mut state)?;
                    if let Err(cleanup) =
                        turn::quiesce_paseo_sessions(directory, &mut state, control)
                    {
                        state.last_error = format!("{error}；Paseo 会话清理失败：{cleanup}");
                        persist(directory, &mut state)?;
                        return crate::native_wait::defer(
                            directory,
                            &state,
                            crate::native_wait::WaitProbe::SessionCleanup,
                            state.last_error.clone(),
                        );
                    }
                    if control.load(Ordering::Acquire) == 2 {
                        return Ok(WorkflowOutcome::Stopped);
                    }
                    if control.load(Ordering::Acquire) == 1 {
                        return Ok(WorkflowOutcome::Paused);
                    }
                    let execution = fs::read(
                        directory
                            .join("turns")
                            .join(format!("{:06}", state.calls))
                            .join("execution.json"),
                    )
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
                    if let Some(detail) = execution.as_ref().and_then(|value| match value["configuration_error"].as_str() {
                        Some("codex_readonly_startup") => Some("Codex 本地状态目录只读，初始化失败。"),
                        Some("codex_state_directory") => Some("Codex 本地状态目录配置无效。"),
                        Some("provider_quota") => Some("模型服务额度不足。请等待服务额度恢复或更新已授权的模型配置，再沿当前阶段继续。"),
                        _ => None,
                    }) {
                        state.last_error = format!("{detail}{error}。修复执行器配置后可沿当前阶段继续。");
                        persist(directory, &mut state)?;
                        return crate::native_wait::defer(
                            directory,
                            &state,
                            crate::native_wait::WaitProbe::ConfigurationChanged,
                            state.last_error.clone(),
                        );
                    }
                    if execution
                        .as_ref()
                        .is_some_and(|value| value["transport_retryable"] == true)
                    {
                        return crate::native_wait::defer(
                            directory,
                            &state,
                            crate::native_wait::WaitProbe::TransportRetry {
                                seconds: state.config.retry_delay_seconds,
                            },
                            error,
                        );
                    }
                    if execution
                        .as_ref()
                        .is_some_and(|value| value["resource_limit"] == "file_size")
                    {
                        return crate::native_wait::defer(
                            directory,
                            &state,
                            crate::native_wait::WaitProbe::ConfigurationChanged,
                            error,
                        );
                    }
                    if crate::native_quota::enabled(&state) {
                        let (reason, _) = crate::native_quota::gate(directory, &state)
                            .unwrap_or_else(|e| {
                                (Some(format!("共享存储统计失败：{e}")), Value::Null)
                            });
                        if let Some(reason) = reason {
                            return crate::native_wait::defer(
                                directory,
                                &state,
                                crate::native_wait::WaitProbe::SharedStorageAvailable,
                                reason,
                            );
                        }
                    }
                    if state.config.referee.is_some()
                        && !matches!(
                            checkpoint.phase,
                            RunPhase::Recover | RunPhase::Rebuttal | RunPhase::Arbitrate
                        )
                    {
                        state.failed_stage = Some(checkpoint.phase);
                        checkpoint.phase = RunPhase::Recover;
                        save_run(&journal, &checkpoint).map_err(err)?;
                        persist(directory, &mut state)?;
                        continue;
                    }
                    let probe = if checkpoint.phase == RunPhase::Recover {
                        crate::native_wait::WaitProbe::RetryAfter { seconds: 15 }
                    } else {
                        crate::native_wait::WaitProbe::ConfigurationChanged
                    };
                    return crate::native_wait::defer(directory, &state, probe, error);
                }
            }
        };
        if let Err(error) = turn::quiesce_paseo_sessions(directory, &mut state, control) {
            state.last_error = format!("角色报告已保存，Paseo 会话清理后继续接收：{error}");
            persist(directory, &mut state)?;
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::SessionCleanup,
                state.last_error.clone(),
            );
        }
        if control_signal(directory, control) == 2 {
            return Ok(WorkflowOutcome::Stopped);
        }
        if control_signal(directory, control) == 1 {
            return Ok(WorkflowOutcome::Paused);
        }
        let mut publication_deferred = false;
        let mut awaiting_signoff = false;
        let mut source_blocked = None;
        let mut frozen_evidence_blocked = None;
        let mut signoff_snapshot_error = None;
        let report_phase = state.pending_phase.unwrap_or(checkpoint.phase);
        let routing = (|| -> Result<(), String> {
            let mut report =
                turn::validated_report(checkpoint.phase, &state, &checkpoint, &report)?;
            if checkpoint.phase == RunPhase::Execute {
                let changes=crate::execution_evidence::resolve_artifact_paths(&mut report,&state.workspace,
                    &directory.join("turns").join(format!("{:06}",state.calls)))
                    .map_err(|e|format!("report-format: {e}"))?;
                if !changes.is_empty() {
                    checkpoint.receipts.insert(format!("/evidence/path-resolution/{}",state.calls),json!({"binding":state.binding,"call":state.calls,"changes":changes}));
                    save_run(&journal,&checkpoint).map_err(err)?;
                }
            }

            if report["action"] == "escalate" {
                let requests = report["requests"].as_array().unwrap().iter()
                    .filter_map(Value::as_str).collect::<Vec<_>>().join("；");
                let reason = format!("待人工处理：{requests}");
                let waiting = crate::workflow_routes::transition(
                    checkpoint.phase, "Referee", "escalate", RunPhase::Waiting,
                )?;
                managed_limits::escalate(&mut checkpoint, &reason);
                checkpoint.receipts.insert("/recovery/human-source".into(),
                    json!({"binding":state.binding,"phase":checkpoint.phase,"report":report}));
                checkpoint.phase = waiting;
                save_run(&journal, &checkpoint).map_err(err)?;
                state.pending = None;
                state.pending_phase = None;
                state.last_error = reason;
                persist(directory, &mut state)?;
                publication_deferred = true;
                return Ok(());
            }
            if report["action"] == "request_change"
                && matches!(checkpoint.phase, RunPhase::Execute | RunPhase::Rebuttal)
            {
                if checkpoint.phase == RunPhase::Execute {
                    let tree =
                        candidate_tree(&state.workspace, &directory.join("change-request-index"))?;
                    if checkpoint
                        .receipts
                        .get("/worker/input-tree")
                        .and_then(Value::as_str)
                        != Some(&tree)
                    {
                        return Err(
                            "Worker 提交变更请求前已经修改候选；请核对保留的工作副本再恢复".into(),
                        );
                    }
                }
                let mut updated = checkpoint.clone();
                crate::workflow_contract::request_change(&mut updated, &report)
                    .map_err(|error| format!("report-format: {error}"))?;
                crate::workflow_routes::transition(
                    checkpoint.phase, "Worker", "request_change", updated.phase,
                )?;
                updated.receipts.remove("/worker/input-tree");
                save_run(&journal, &updated).map_err(err)?;
                return Ok(());
            }
            if checkpoint.phase == RunPhase::PlanAssignments && report["action"] == "submit_detail" {
                let mut updated = checkpoint.clone();
                worker_design::store(&mut updated, &report)
                    .map_err(|error| format!("report-format: {error}"))?;
                let target = if worker_design::required(&checkpoint) {
                    RunPhase::Coverage
                } else {
                    checkpoint.phase
                };
                updated.phase = crate::workflow_routes::transition(checkpoint.phase, "Worker", "submit_detail", target)?;
                save_run(&journal, &updated).map_err(err)?;
                return Ok(());
            }
            if checkpoint.phase == RunPhase::Coverage && worker_design::pending(&checkpoint).is_some() {
                let mut updated = checkpoint.clone();
                let (number, accepted) = worker_design::review(&mut updated, &report)
                    .map_err(|error| format!("report-format: {error}"))?;
                let target = if accepted {
                    phase_progress::accept_detail(&mut updated);
                    RunPhase::PlanAssignments
                } else {
                    updated.receipts.insert("/planning/feedback".into(), report.clone());
                    let rejection = crate::review_guard::Rejection {
                        stage: crate::review_guard::RejectionStage::DesignDetail,
                        candidate_id: state.binding.candidate_id.clone(),
                        summary: report["summary"].as_str().unwrap_or_default().into(),
                        requests: serde_json::from_value(report["requests"].clone()).map_err(err)?,
                    };
                    if crate::review_guard::record_rejection(&mut updated, &number, rejection)
                        .map_err(turn::routing_error)?.is_some()
                    {
                        RunPhase::Recover
                    } else {
                        RunPhase::PlanAssignments
                    }
                };
                updated.phase = crate::workflow_routes::transition(checkpoint.phase, "Reviewer", report["action"].as_str().unwrap_or_default(), target)?;
                save_run(&journal, &updated).map_err(err)?;
                return Ok(());
            }
            if checkpoint.phase == RunPhase::PlanAssignments && report["action"] == "dispatch" {
                worker_design::require_complete(&checkpoint)
                    .map_err(|error| format!("report-format: {error}"))?;
                let frozen = crate::workflow_contract::planning_spec(&checkpoint)
                    .ok_or("缺少 Worker 拆解所需的冻结版本")?;
                if !report["spec"].is_null() && report["spec"] != frozen["spec"] {
                    return Err("report-format: Worker 拆解不得修改冻结需求".into());
                }
                if state.config.development_kind == Some(DevelopmentKind::Bugfix)
                    && ["location", "cause", "test_gap", "repair"]
                        .iter()
                        .any(|field| {
                            report["diagnosis"][field]
                                .as_str()
                                .is_none_or(|text| text.trim().is_empty() || text.len() > 8000)
                        })
                {
                    return Err("report-format: Bug 修复拆解须填写 diagnosis.location、cause、test_gap 和 repair".into());
                }
                if state.config.task_type == "code" && state.config.development_kind != Some(DevelopmentKind::Bugfix) {
                    validate_plan_design(&report).map_err(|error| format!("report-format: {error}"))?;
                }
                report["spec"] = frozen["spec"].clone();
            }
            let raw = report.to_string();
            if report["action"] == "wait" {
                if let Some(probe) =
                    crate::native_wait::WaitProbe::from_report(&report["wait_probe"])?
                {
                    probe
                        .validate_context(&state)
                        .map_err(|e| format!("report-format: {e}"))?;
                }
            }
            match checkpoint.phase {
                RunPhase::Plan | RunPhase::PlanAssignments | RunPhase::Coverage => {
                    verification::validate_draft(&state, &checkpoint, &report)
                        .map_err(|error| format!("report-format: {error}"))?;
                    if checkpoint.phase == RunPhase::Plan
                        && report["action"] == "dispatch"
                        && checkpoint
                            .receipts
                            .contains_key(crate::workflow_contract::REQUIRED)
                    {
                        if report["plan"]
                            .as_array()
                            .is_some_and(|plan| !plan.is_empty())
                        {
                            return Err("report-format: Reviewer 需求阶段须提交 spec，派单由 Worker 在冻结后拆解".into());
                        }
                        let mut updated = checkpoint.clone();
                        verification::freeze_draft(&state, &mut updated, &report)
                            .map_err(|error| format!("report-format: {error}"))?;
                        if crate::workflow_contract::enabled(&checkpoint)
                            && crate::workflow_contract::version(&updated) == crate::workflow_contract::version(&checkpoint)
                        {
                            save_run(&journal, &updated).map_err(err)?;
                            return Ok(());
                        }
                        if state.config.task_type == "design" {
                            checkpoint.receipts.insert(design::PROJECT_REVIEW.into(), json!({
                                "summary":report["summary"],"requests":report["requests"]
                            }),
                            );
                        }
                        checkpoint
                            .receipts
                            .insert(crate::workflow_contract::PROPOSAL.into(), report.clone());
                        checkpoint.phase = RunPhase::SpecCheck;
                        save_run(&journal, &checkpoint).map_err(err)?;
                        return Ok(());
                    }
                    repositories::validate_plan(&state, &report)
                        .map_err(|error| format!("report-format: {error}"))?;
                    if state.config.task_type == "code" {
                        let proposal = if checkpoint.phase == RunPhase::Coverage && report["action"] == "accept" {
                            checkpoint.receipts.get(crate::workflow_contract::PROPOSAL).unwrap_or(&report)
                        } else { &report };
                        if let Some(plan) = proposal["plan"].as_array().filter(|plan|!plan.is_empty()) {
                            crate::development_sequence::validate_plan(&checkpoint, plan)
                                .map_err(|error|format!("report-format: {error}"))?;
                        }
                    }
                    acceptance::validate_plan(&state, &checkpoint, &report)
                        .map_err(|error| format!("report-format: {error}"))?;
                    let catalog = acceptance::catalog(&state.config);
                    let owned = acceptance::module_criteria(&catalog);
                    let slices: BTreeMap<_, Vec<_>> = owned
                        .iter()
                        .map(|(id, criteria)| {
                            (id.as_str(), criteria.iter().map(String::as_str).collect())
                        })
                        .collect();
                    let modules = slices
                        .iter()
                        .map(|(id, criteria)| (*id, criteria.as_slice()))
                        .collect();
                    let requirements = acceptance::requirement_criteria(&catalog);
                    let requirement_refs: Vec<_> =
                        requirements.iter().map(String::as_str).collect();
                    let criteria = CoverageCriteria {
                        modules: &modules,
                        requirement_criteria: &requirement_refs,
                    };
                    let role =
                        if matches!(checkpoint.phase, RunPhase::Plan | RunPhase::PlanAssignments) {
                            PlanningRole::Planner
                        } else {
                            PlanningRole::CoverageReviewer {
                                proposal: checkpoint
                                    .receipts
                                    .get("/planning/proposal")
                                    .ok_or("缺少原规划报告")?,
                            }
                        };
                    if checkpoint.phase == RunPhase::Coverage && report["action"] == "accept" {
                        let mut updated = checkpoint.clone();
                        verification::freeze_collectors(&state, &mut updated)?;
                        if !updated
                            .receipts
                            .contains_key(crate::workflow_contract::CHECKS)
                            && updated
                                .receipts
                                .get(crate::workflow_contract::PROPOSAL)
                                .is_some_and(|proposal| proposal["spec"].is_array())
                        {
                            updated.receipts.insert(
                                crate::workflow_contract::CHECKS.into(),
                                json!(state.config.checks),
                            );
                        }
                        save_run(&journal, &updated).map_err(err)?;
                    }
                    route_coverage(&journal, &state.binding, role, &raw, &criteria)
                        .map_err(turn::routing_error)?;
                }
                RunPhase::Execute | RunPhase::Review => {
                    if checkpoint.phase == RunPhase::Execute && report["action"] == "submit" {
                        let tree =
                            candidate_tree(&state.workspace, &directory.join("capture-index"))?;
                        if evidence_tree
                            .as_ref()
                            .is_some_and(|expected| expected != &tree)
                        {
                            return Err("补证期间候选源码发生变化，请核对工作副本后重新规划".into());
                        }
                        let task = checkpoint.next_pending().ok_or("缺少派单")?;
                        let baseline = checkpoint
                            .receipts
                            .get("/worker/input-tree")
                            .and_then(Value::as_str)
                            .unwrap_or(&state.binding.candidate_id);
                        let changed = validate_scope(&state.workspace, baseline, &tree, task)?;
                        crate::development_sequence::submission(&state.workspace, &checkpoint, &changed)
                            .map_err(|error|format!("development-rework: {error}"))?;
                        if state.config.task_type == "design" {
                            design::validate_changes(&state.workspace, &changed)
                                .map_err(|error| format!("report-format: {error}"))?;
                        }
                        let task_id = task.id.clone();
                        let protected_paths = verification::protected_paths(&state, &checkpoint)?;
                        for file in &changed {
                            if protected_paths
                                .iter()
                                .any(|path| crate::native_isolation::path_is_protected(file, path))
                            {
                                return Err(format!("Worker 修改了受保护路径：{file}"));
                            }
                        }
                        if managed_limits::enabled(&checkpoint) && !collecting_evidence {
                            let duplicate = managed_limits::record_tree(&mut checkpoint, &tree, state.calls);
                            if duplicate {
                                let reason = "连续两轮提交了相同的源码树，当前派单没有取得进展";
                                state.last_error = reason.into();
                                state.failed_stage = Some(RunPhase::Execute);
                                state.pending = None;
                                state.pending_phase = None;
                                state.report_repairs = 0;
                                if state.config.referee.is_some() && !managed_limits::ruled(&checkpoint) {
                                    checkpoint.phase = RunPhase::Recover;
                                } else {
                                    managed_limits::escalate(&mut checkpoint, reason);
                                }
                                publication_deferred = true;
                            }
                            save_run(&journal, &checkpoint).map_err(err)?;
                            if duplicate {
                                persist(directory, &mut state)?;
                                return Ok(());
                            }
                        }
                        let captured = state.deliveries.iter().rev().find(|row| {
                            row["kind"] == "candidate"
                                && row["call"] == state.calls
                                && row["task_id"] == task_id
                                && row["repository"].as_str().unwrap_or("main")
                                    == state.active_repository
                        });
                        if captured.is_some_and(|row| row["tree"] != tree) {
                            return Err(
                                "已捕获的 Worker 候选在恢复前发生变化，已保留报告与原始证据".into(),
                            );
                        }
                        if captured.is_none() {
                            for result in
                                report["execution_results"].as_array().into_iter().flatten()
                            {
                                let id = result["check_id"]
                                    .as_str()
                                    .ok_or("report-format: 检查编号无效")?;
                                let observed = execution_observation(
                                    &state,
                                    id,
                                    result["command"].as_str().unwrap_or(""),
                                    &tree,
                                )?;
                                let mut receipt =
                                    crate::execution_evidence::capture(result, &tree, observed)
                                        .map_err(|error| format!("report-format: {error}"))?;
                                receipt.repository_id = state.active_repository.clone();
                                state.execution_receipts.push(receipt);
                            }
                            state
                            .deliveries
                                .push(json!({"kind":"candidate","repository":state.active_repository,"call":state.calls,"task_id":task_id,"tree":tree,"at":now()}));
                            persist(directory, &mut state)?;
                        }
                    }
                    let role = if checkpoint.phase == RunPhase::Execute {
                        ReportRole::Worker
                    } else {
                        ReportRole::Reviewer
                    };
                    // Publication must succeed before advancing the acceptance ledger.
                    if checkpoint.phase == RunPhase::Review && report["action"] == "accept" {
                        crate::workflow_contract::pipeline::validate_continuation(&checkpoint, &report)
                            .map_err(|error| format!("report-format: {error}"))?;
                        if crate::workflow_contract::enabled(&checkpoint) {
                            crate::workflow_contract::review(&mut checkpoint.clone(), &report)
                                .map_err(|error| format!("report-format: {error}"))?;
                        }
                        crate::protocol::parse_report(
                            &raw,
                            crate::protocol::ProtocolStage::Review,
                            crate::protocol::ExpectedBindings {
                                task_id: checkpoint
                                    .next_pending()
                                    .ok_or("缺少当前派单")?
                                    .id
                                    .as_str(),
                                candidate_id: &state.binding.candidate_id,
                                input_revision: &state.binding.input_revision,
                            },
                        )
                        .map_err(err)?;
                        if state.config.task_type == "code" {
                            let tree = candidate_tree(&state.workspace, &directory.join("development-review-index"))?;
                            let task = checkpoint.next_pending().ok_or("缺少开发阶段派单")?;
                            let baseline = checkpoint.receipts.get("/worker/input-tree").and_then(Value::as_str)
                                .unwrap_or(&state.binding.candidate_id);
                            let changed = validate_scope(&state.workspace, baseline, &tree, task)?;
                            let mut updated = checkpoint.clone();
                            crate::development_sequence::accept(&state.workspace, &mut updated, &changed, &report)
                                .map_err(|error|format!("report-format: {error}"))?;
                            save_run(&journal, &updated).map_err(err)?;
                        }
                        if state.config.task_type != "code" && state.config.managed_plan && !state.config.manual_module_acceptance.is_empty() {
                            let tree = match candidate_tree(&state.workspace, &directory.join("manual-acceptance-index")) {
                                Ok(tree) => tree,
                                Err(error) => {
                                    signoff_snapshot_error = Some(error);
                                    return Ok(());
                                }
                            };
                            if plan_approval::requires_signoff(&state, &mut checkpoint, &report, &tree,
                            ) {
                                save_run(&journal, &checkpoint).map_err(err)?;
                                awaiting_signoff = true;
                                return Ok(());
                            }
                        }
                        match publish(directory, &mut state, &report, None)? {
                            delivery::Publication::Published => {}
                            delivery::Publication::Deferred => {
                                publication_deferred = true;
                                return Ok(());
                            }
                            delivery::Publication::SourceBlocked(reason) => {
                                source_blocked = Some(reason);
                                return Ok(());
                            }
                            delivery::Publication::FrozenEvidenceBlocked(reason) => {
                                frozen_evidence_blocked = Some(reason);
                                return Ok(());
                            }
                        }
                    }
                    route_report(&journal, &state.binding, role, &raw)
                        .map_err(turn::routing_error)?;
                    if checkpoint.phase == RunPhase::Review
                        && matches!(report["action"].as_str(), Some("revise" | "dispatch"))
                    {
                        state.merge_verification = None;
                    }
                    if checkpoint.phase == RunPhase::Review {
                        let mut updated = open_run(&journal, &state.binding).map_err(err)?;
                        updated.receipts.remove(delivery::OBJECTIVE_REFRESH);
                        updated.receipts.remove("/worker/input-tree");
                        updated.receipts.remove(delivery::INTEGRATION);
                        save_run(&journal, &updated).map_err(err)?;
                    }
                    if checkpoint.phase == RunPhase::Review
                        && report["action"] == "revise"
                        && !crate::workflow_contract::enabled(&checkpoint)
                    {
                        crate::review_guard::observe_rejection(
                            &journal,
                            &state.binding,
                            report["task_id"].as_str().unwrap_or(""),
                            crate::review_guard::Rejection {
                                stage: crate::review_guard::RejectionStage::Review,
                                candidate_id: state.binding.candidate_id.clone(),
                                summary: report["summary"].as_str().unwrap_or("").into(),
                                requests: serde_json::from_value(report["requests"].clone())
                                    .map_err(err)?,
                            },
                        )
                        .map_err(err)?;
                    }
                }
                RunPhase::Rebuttal | RunPhase::Arbitrate => {
                    let mut updated = checkpoint.clone();
                    let transition = if checkpoint.phase == RunPhase::Rebuttal {
                        crate::workflow_contract::respond(&mut updated, &report)
                    } else if report["action"] == "request_check" {
                        crate::workflow_contract::request_check(&mut updated, &report)
                    } else {
                        crate::workflow_contract::rule(&mut updated, &report)
                    };
                    transition.map_err(|error| format!("report-format: {error}"))?;
                    let sender = if checkpoint.phase == RunPhase::Rebuttal { "Worker" } else { "Referee" };
                    crate::workflow_routes::transition(
                        checkpoint.phase, sender, report["action"].as_str().ok_or("报告缺少动作")?,
                        updated.phase,
                    ).map_err(|error| format!("report-format: {error}"))?;
                    if checkpoint.phase == RunPhase::Arbitrate && report["action"] == "rule" {
                        let replan = updated.phase == RunPhase::Plan;
                        managed_limits::record_ruling(&mut updated, replan)
                            .map_err(|error| format!("report-format: {error}"))?;
                    }
                    save_run(&journal, &updated).map_err(err)?;
                }
                RunPhase::Recover => {
                    if recovering_evidence
                        && matches!(
                            report["action"].as_str(),
                            Some("retry_worker" | "retry_reviewer")
                        )
                    {
                        return Err(
                            "report-format: 交付缺口需要重新规划检查和取证方式，或给出明确等待条件"
                                .into(),
                        );
                    }
                    if state.config.managed_plan && state.failed_stage.is_some_and(|stage| {
                        matches!(stage, RunPhase::Verify | RunPhase::Integrate)
                    }) && readonly_assignment(&checkpoint)
                        && matches!(report["action"].as_str(), Some("retry_worker" | "retry_reviewer"))
                    {
                        return Err("report-format: 只读验收的客观检查已失败，须重排可写修复派单，或明确等待条件；不能重试原 Worker 或 Reviewer".into());
                    }
                    if state.config.managed_plan && report["action"] == "retry_worker"
                        && !report["requests"].as_array().is_some_and(|requests| {
                            requests.len() == 1 && requests[0].as_str().is_some_and(|text| !text.trim().is_empty())
                        })
                    {
                        return Err("report-format: 返回 Worker 修复时，裁判须在 requests 给出唯一且可执行的修改指令".into());
                    }
                    if phase_progress::arbitration_trace(&checkpoint).is_some()
                        && !matches!(report["action"].as_str(), Some("replan" | "wait"))
                    {
                        return Err("report-format: 跨阶段循环须返回 replan 并说明要调整的派单及验证方法，或返回 wait 并说明具体外部条件".into());
                    }
                    let arbitration =
                        crate::review_guard::pending_arbitration(&checkpoint).map_err(err)?;
                    let failed =
                        state
                            .failed_stage
                            .unwrap_or_else(|| match arbitration.map(|a| a.stage) {
                                Some(crate::review_guard::RejectionStage::Plan) => RunPhase::Plan,
                                Some(crate::review_guard::RejectionStage::Coverage | crate::review_guard::RejectionStage::DesignDetail) => {
                                    RunPhase::Coverage
                                }
                                _ => RunPhase::Review,
                            });
                    let failed = match failed {
                        RunPhase::Plan | RunPhase::PlanAssignments => {
                            crate::recovery::FailedStage::Plan
                        }
                        RunPhase::Coverage => crate::recovery::FailedStage::Coverage,
                        RunPhase::Execute => crate::recovery::FailedStage::Execute,
                        _ => crate::recovery::FailedStage::Review,
                    };
                    let (_, mut updated) =
                        crate::recovery::prepare_recovery(&journal, &state.binding, failed, &raw)
                            .map_err(|error| match error {
                                crate::supervisor::RouteError::NoBoundSubmission =>
                                    "report-format: 当前失败阶段没有可重新审查的 Worker 提交，请重试 Worker、重规划或说明等待条件".into(),
                                _ => turn::routing_error(error),
                            })?;
                    if state.config.task_type == "code" && report["action"] == "retry_worker" {
                        managed_limits::allow_final_attempt(&mut updated);
                    }
                    if ["retry_worker", "retry_reviewer", "replan"]
                        .contains(&report["action"].as_str().unwrap_or(""))
                    {
                        let tree =
                            candidate_tree(&state.workspace, &directory.join("recovery-index"))?;
                        let mut retry_scope = json!([
                            tree,
                            state
                                .execution_receipts
                                .iter()
                                .map(|r| &r.artifacts)
                                .collect::<Vec<_>>()
                        ]);
                        // Preserve existing retry keys until an actual wait
                        // observation introduces a new recovery premise.
                        if let Some(observation) = checkpoint
                            .receipts
                            .get("/recovery/observation")
                            .filter(|observation| observation["binding"] == json!(state.binding))
                        {
                            retry_scope
                                .as_array_mut()
                                .unwrap()
                                .push(observation["fingerprint"].clone());
                        }
                        let key =
                            crate::execution_evidence::digest(retry_scope.to_string().as_bytes());
                        let admission = crate::recovery::admit_route_retry(
                            directory,
                            &key,
                            &crate::recovery::retry_reason(state.failed_stage, &report),
                            state.calls,
                        )
                        .map_err(err)?;
                        match admission.status {
                            crate::recovery::RetryStatus::Admitted => {}
                            crate::recovery::RetryStatus::DuplicateFailure => {
                            return Err(REPEATED_RECOVERY.into());
                        }
                            crate::recovery::RetryStatus::Exhausted => {
                                return Err("report-format: 同一候选的自动恢复次数已用完，请给出可核对的等待条件或交由人工处理".into());
                            }
                            crate::recovery::RetryStatus::JournalFull => {
                                return Err("report-format: 自动恢复记录已达上限，请给出可核对的等待条件或交由人工处理".into());
                            }
                        }
                    }
                    save_run(&journal, &updated)
                        .map_err(err)?;
                }
                _ => return Err("不支持的角色阶段，已保留检查点".into()),
            }
            Ok(())
        })();
        if let Err(mut error) = routing {
            state.last_error = error.clone();
            if error.starts_with("development-rework:") {
                let id = checkpoint.next_pending().ok_or("缺少开发阶段派单")?.id.clone();
                let key = format!("/development/rework/{id}");
                let attempts = checkpoint.receipts.get(&key).and_then(Value::as_u64).unwrap_or(0) + 1;
                checkpoint.receipts.insert(key,json!(attempts));
                checkpoint.receipts.insert("/planning/feedback".into(),json!({"requests":[error],"task_id":id}));
                state.pending = None; state.pending_phase = None; state.invalid_report = None; state.report_repairs = 0;
                checkpoint.phase = RunPhase::Execute;
                if attempts >= 3 { managed_limits::escalate(&mut checkpoint,&error); }
                save_run(&journal,&checkpoint).map_err(err)?;
                persist(directory,&mut state)?;
                if attempts >= 3 { return Ok(WorkflowOutcome::Waiting(error)); }
                continue;
            }
            let rejected_recovery =
                checkpoint.phase == RunPhase::Recover && error == REPEATED_RECOVERY;
            if (rejected_recovery || error.starts_with("report-format:")
                || matches!(
                    checkpoint.phase,
                    RunPhase::Plan | RunPhase::PlanAssignments | RunPhase::Coverage
                ))
                && state.report_repairs < 2
            {
                report_correction::capture_invalid(&mut state, report_phase, report);
                state.report_repairs += 1;
                persist(directory, &mut state)?;
                continue;
            }
            let correcting_cycle_plan = phase_progress::awaiting_revised_plan(&checkpoint)
                && matches!(checkpoint.phase, RunPhase::Plan | RunPhase::PlanAssignments | RunPhase::Coverage);
            if rejected_recovery || error.starts_with("report-format:") || state.config.managed_plan {
                report_correction::capture_invalid(&mut state, report_phase, report);
                if correcting_cycle_plan {
                    error = phase_progress::block_replan(&mut checkpoint, &error);
                    state.last_error = error.clone();
                    save_run(&journal, &checkpoint).map_err(err)?;
                }
            }
            persist(directory, &mut state)?;
            if state.config.managed_plan || error.starts_with("report-format:") {
                managed_limits::escalate(&mut checkpoint, &error);
                save_run(&journal, &checkpoint).map_err(err)?;
                return Ok(WorkflowOutcome::Waiting(error));
            }
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::ConfigurationChanged,
                error,
            );
        }
        if let Some(error) = signoff_snapshot_error {
            state.last_error = error.clone();
            persist(directory, &mut state)?;
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::ConfigurationChanged,
                error,
            );
        }
        if publication_deferred {
            continue;
        }
        if let Some(reason) = frozen_evidence_blocked {
            state.last_error = reason.clone();
            state.pending = Some(report);
            state.pending_phase = Some(RunPhase::Review);
            persist(directory, &mut state)?;
            return Ok(WorkflowOutcome::Waiting(reason));
        }
        if let Some(reason) = source_blocked {
            state.last_error = reason.clone();
            state.pending = Some(report);
            state.pending_phase = Some(RunPhase::Review);
            persist(directory, &mut state)?;
            return crate::native_wait::defer(
                directory,
                &state,
                crate::native_wait::WaitProbe::SourceCheckoutReady {
                    repository: state.active_repository.clone(),
                },
                reason,
            );
        }
        if awaiting_signoff {
            let reason = "模块已通过独立审查，请在需求页确认验收后继续";
            state.last_error = reason.into();
            state.pending = Some(report);
            state.pending_phase = Some(RunPhase::Review);
            persist(directory, &mut state)?;
            return Ok(WorkflowOutcome::Waiting(reason.into()));
        }
        state.pending = None;
        state.pending_phase = None;
        state.report_repairs = 0;
        state.invalid_report = None;
        state.invalid_report_phase = None;
        state.last_error.clear();
        if report["action"] == "wait" {
            state.last_error = report["wait_condition"].as_str().unwrap_or("").into();
        }
        persist(directory, &mut state)?;
        if let Err(error) = cleanup_turn_temporaries(directory, &state, &report) {
            emit(
                "stderr",
                format!("临时产物清理保留现场：{error}\n").as_bytes(),
            );
        }
        if let Err(error) = crate::native_retention::after_turn(directory, &state) {
            emit("stderr", format!("日志清理保留现场：{error}\n").as_bytes());
        }
        let role = crate::workflow_routes::stage(checkpoint.phase.workflow_stage())
            .and_then(|stage| stage.role.as_deref())
            .ok_or("角色结论缺少当前阶段责任人")?;
        let conclusion = json!({
            "type": "auto_monitor.conclusion",
            "version": report["version"],
            "call": state.calls,
            "at": now(),
            "role": role,
            "phase": checkpoint.phase,
            "task_id": report["task_id"],
            "candidate_id": report["candidate_id"],
            "input_revision": report["input_revision"],
            "action": report["action"],
            "summary": report["summary"],
            "blockers": report["blockers"],
            "requests": report["requests"],
            "wait_condition": report["wait_condition"],
        });
        emit("stdout", format!("\n{conclusion}\n").as_bytes());
    }
}

fn readonly_assignment(checkpoint: &RunCheckpoint) -> bool {
    checkpoint.next_pending().is_some_and(|task| {
        task.contract.get("kind").and_then(Value::as_str) == Some("verification")
    })
}

fn failed_check_ids(result: &Value) -> String {
    result["checks"].as_array().into_iter().flatten()
        .filter(|check| check["passed"] != true)
        .filter_map(|check| check["check_id"].as_str())
        .collect::<Vec<_>>().join("、")
}

fn route_failed_readonly_check(
    state: &mut WorkflowState,
    checkpoint: &mut RunCheckpoint,
    stage: RunPhase,
    checks: &str,
) {
    if !state.config.managed_plan || !readonly_assignment(checkpoint) {
        return;
    }
    state.failed_stage = Some(stage);
    let reason = format!("只读验收的客观检查未通过（{checks}），修复需要可写派单");
    if state.config.referee.is_some() && !managed_limits::ruled(checkpoint) {
        state.last_error = format!("{reason}，已交裁判处理");
        checkpoint.phase = RunPhase::Recover;
    } else {
        state.last_error = format!("{reason}，请补充处理要求并确认新版方案");
        managed_limits::escalate(checkpoint, &state.last_error);
    }
}

fn cleanup_turn_temporaries(
    directory: &Path,
    state: &WorkflowState,
    report: &Value,
) -> Result<(), String> {
    fn references(value: &Value, output: &mut Vec<String>) {
        match value {
            Value::Object(object) => {
                for (key, value) in object {
                    if ["stdout", "stderr", "artifacts", "evidence"].contains(&key.as_str()) {
                        if let Some(text) = value.as_str() {
                            output.push(text.into());
                        }
                        if let Some(items) = value.as_array() {
                            output.extend(items.iter().filter_map(Value::as_str).map(String::from));
                        }
                    } else {
                        references(value, output);
                    }
                }
            }
            Value::Array(values) => {
                for value in values {
                    references(value, output);
                }
            }
            _ => {}
        }
    }
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    let mut protected = Vec::new();
    references(
        &serde_json::to_value(&checkpoint.receipts).map_err(err)?,
        &mut protected,
    );
    references(report, &mut protected);
    for receipt in &state.execution_receipts {
        protected.extend(receipt.artifacts.keys().cloned());
    }
    let call = directory.join("turns").join(format!("{:06}", state.calls));
    for name in [
        "tmp",
        "cache",
        "node_modules",
        "browser-profile",
        "__pycache__",
        ".pytest_cache",
    ] {
        let path = call.join(name);
        if path.is_symlink() || !path.is_dir() {
            continue;
        }
        if protected
            .iter()
            .any(|text| text.contains(path.to_string_lossy().as_ref()))
        {
            continue;
        }
        fs::remove_dir_all(path).map_err(err)?;
    }
    Ok(())
}

fn execution_observation(
    state: &WorkflowState,
    id: &str,
    command: &str,
    tree: &str,
) -> Result<String, String> {
    let source = if let Some(paths) = state
        .config
        .execution_inputs
        .get(id)
        .filter(|paths| !paths.is_empty())
    {
        let mut args = vec!["ls-tree", "-r", tree, "--"];
        args.extend(paths.iter().map(String::as_str));
        git(&state.workspace, &args)?
    } else {
        tree.to_owned()
    };
    let full = git(&state.workspace, &["ls-tree", "-r", tree])?;
    let configuration: Vec<_> = full
        .lines()
        .filter(|line| {
            line.split('\t').nth(1).is_some_and(|path| {
                matches!(
                    Path::new(path).file_name().and_then(|v| v.to_str()),
                    Some(
                        "Cargo.lock"
                            | "Cargo.toml"
                            | "package.json"
                            | "package-lock.json"
                            | "pnpm-lock.yaml"
                            | "pyproject.toml"
                            | "requirements.txt"
                            | "uv.lock"
                            | "rust-toolchain.toml"
                    )
                )
            })
        })
        .collect();
    let environment: BTreeMap<_, _> = [
        "PATH",
        "RUSTFLAGS",
        "RUSTUP_TOOLCHAIN",
        "CC",
        "CFLAGS",
        "LDFLAGS",
    ]
    .into_iter()
    .map(|name| (name, std::env::var(name).unwrap_or_default()))
    .collect();
    let mut executables = BTreeMap::new();
    let path = state
        .config
        .build_environment
        .get("PATH")
        .cloned()
        .unwrap_or_else(|| std::env::var("PATH").unwrap_or_default());
    for command in std::iter::once(command).chain(state.config.checks.values().map(String::as_str))
    {
        for token in shlex::split(command).unwrap_or_default() {
            let candidate = if token.contains('/') || token.contains('\\') {
                Some(state.workspace.join(&token))
            } else {
                std::env::split_paths(&path)
                    .map(|root| root.join(&token))
                    .find(|file| file.is_file())
            };
            if let Some(file) = candidate.filter(|file| file.is_file()) {
                let file = file.canonicalize().map_err(err)?;
                let metadata = fs::metadata(&file).map_err(err)?;
                executables.insert(file.to_string_lossy().into_owned(),json!({"bytes":metadata.len(),"modified":metadata.modified().map_err(err)?.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()}));
            }
        }
    }
    Ok(crate::execution_evidence::digest(json!({"repository":state.active_repository,"source_root":state.source_root(),"source":source,"configuration":configuration,"checks":state.config.checks,"environment":environment,"configured_environment":state.config.build_environment,"executables":executables,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"native_cache":build_cache(state)?}).to_string().as_bytes()))
}

fn build_cache(state: &WorkflowState) -> Result<Option<PathBuf>, String> {
    if state.config.task_type == "design"
        || (!state.workspace.join("Cargo.toml").is_file()
            && !state.workspace.join("src-tauri/Cargo.toml").is_file())
    {
        return Ok(None);
    }
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(std::env::consts::OS.as_bytes());
    hasher.update(std::env::consts::ARCH.as_bytes());
    for name in [
        "rust-toolchain",
        "rust-toolchain.toml",
        ".cargo/config",
        ".cargo/config.toml",
    ] {
        if let Ok(bytes) = fs::read(state.workspace.join(name)) {
            hasher.update(bytes);
        }
    }
    for key in [
        "RUSTUP_TOOLCHAIN",
        "RUSTFLAGS",
        "CARGO_BUILD_TARGET",
        "CC",
        "CFLAGS",
    ] {
        hasher.update(
            state
                .config
                .build_environment
                .get(key)
                .cloned()
                .unwrap_or_else(|| std::env::var(key).unwrap_or_default())
                .as_bytes(),
        );
    }
    for parent in state.workspace.ancestors().skip(1) {
        for name in [".cargo/config", ".cargo/config.toml"] {
            if let Ok(bytes) = fs::read(parent.join(name)) {
                hasher.update(bytes);
            }
        }
    }
    let cargo_home = state
        .config
        .build_environment
        .get("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CARGO_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")));
    if let Some(home) = cargo_home {
        for name in ["config", "config.toml"] {
            if let Ok(bytes) = fs::read(home.join(name)) {
                hasher.update(bytes);
            }
        }
    }
    let output = crate::execution::background_command("rustc")
        .arg("--version")
        .current_dir(&state.workspace)
        .envs(&state.config.build_environment)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .output()
        .map_err(err)?;
    if !output.status.success() {
        return Err("Rust 项目的工具链探测失败，请准备工具链后恢复".into());
    }
    hasher.update(output.stdout);
    let hash: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let root = crate::native_cache::directory(state.source_root(), &hash[..24])?;
    Ok(Some(root))
}
pub(crate) fn directory_bytes(directory: &Path) -> Result<u64, String> {
    let mut size = 0u64;
    for entry in fs::read_dir(directory).map_err(err)? {
        let entry = entry.map_err(err)?;
        let kind = entry.file_type().map_err(err)?;
        if kind.is_symlink() {
            continue;
        }
        size = size.saturating_add(if kind.is_dir() {
            directory_bytes(&entry.path())?
        } else {
            entry.metadata().map_err(err)?.len()
        });
    }
    Ok(size)
}

fn validate_scope(
    workspace: &Path,
    before: &str,
    after: &str,
    task: &crate::run_checkpoint::RunTask,
) -> Result<Vec<String>, String> {
    let changed = git_output(
        workspace,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-z",
            "-r",
            before,
            after,
        ],
    )?;
    let verification = task.contract.get("kind").and_then(Value::as_str) == Some("verification");
    let mut allowed = Vec::new();
    if !verification {
        if let Some(file) = task.contract.get("file").and_then(Value::as_str) {
            allowed.push(file);
        }
        for key in ["edit_files", "test_files"] {
            if let Some(files) = task.contract.get(key).and_then(Value::as_array) {
                allowed.extend(files.iter().filter_map(Value::as_str));
            }
        }
        if let Some(targets) = task.contract.get("targets").and_then(Value::as_array) {
            allowed.extend(targets.iter().filter_map(|target| target["file"].as_str()));
        }
    }
    for path in &allowed {
        if Path::new(path).is_absolute()
            || Path::new(path)
                .components()
                .any(|p| matches!(p, std::path::Component::ParentDir))
        {
            return Err("派单文件范围包含越界路径".into());
        }
    }
    let changed: Vec<String> = changed.split_terminator('\0').map(str::to_owned).collect();
    for path in &changed {
        if !allowed.contains(&path.as_str()) {
            return Err(format!(
                "Worker 修改了派单范围外的文件：{path}；须由 Reviewer 调整权限后修复"
            ));
        }
    }
    Ok(changed)
}

#[path = "agent_inputs.rs"]
mod inputs;
#[path = "agent_management.rs"]
mod management;
#[path = "agent_report_correction.rs"]
mod report_correction;
pub(crate) use inputs::{apply_saved_inputs, final_delivery_pending_for_run};
pub use inputs::{pending_inputs, submit_input};
#[path = "agent_repositories.rs"]
mod repositories;
#[path = "agent_verification.rs"]
mod verification;
pub use management::{cleanup_completed, manage};
pub(crate) use repositories::verify_final_evidence;
use management::{persist_successor, recover_input_update, update_input};
pub use repositories::RepositoryWorkspace;

#[path = "agent_delivery.rs"]
pub(crate) mod delivery;
pub(crate) use delivery::publication_ready;
pub(crate) use delivery::candidate_tree;
use delivery::publish;
#[path = "agent_acceptance.rs"]
mod acceptance;
pub use acceptance::RequirementDefinition;

#[cfg(test)]
#[path = "workflow_edge_tests.rs"]
mod edge_tests;
