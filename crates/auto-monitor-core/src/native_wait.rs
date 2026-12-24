// AM-CONTRACT FLOW-16: 人工和 Watchdog 只恢复合法的原阶段。 验收 FLOW3。
//! Persisted, read-only readiness observations. Roles still own checks and acceptance.
use crate::{
    agent_workflow::{self, WorkflowOutcome, WorkflowState},
    execution_evidence::{digest, file_hash},
    run_checkpoint::{open_run, save_run, RunBinding, RunCheckpoint, RunPhase},
    storage::save_json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    net::{SocketAddr, TcpStream},
    path::{Component, Path},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const FILE: &str = "recovery-wait.json";
const SOURCE: &str = "/recovery/wait-source";
const OBSERVATION: &str = "/recovery/observation";
pub(crate) const MAX_RESUMES: u32 = 3;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WaitProbe {
    PathExists {
        repository: String,
        location: Location,
        path: String,
    },
    TcpReady {
        address: String,
    },
    RetryAfter {
        seconds: u64,
    },
    TransportRetry {
        seconds: u64,
    },
    ConfigurationChanged,
    ProjectPolicyReady,
    BudgetAvailable,
    StorageAvailable,
    SharedStorageAvailable,
    SourceCheckoutReady { repository: String,
    },
    FinalEvidenceReady,
    SessionCleanup,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Location {
    Source,
    Workspace,
}

impl WaitProbe {
    pub(crate) fn from_report(value: &Value) -> Result<Option<Self>, String> {
        if value.is_null() {
            return Ok(None);
        }
        let object = value.as_object().ok_or("wait_probe 须为对象或 null")?;
        let allowed: &[&str] = match object.get("kind").and_then(Value::as_str) {
            Some("path_exists") => &["kind", "repository", "location", "path"],
            Some("tcp_ready") => &["kind", "address"],
            Some("retry_after") => &["kind", "seconds"],
            Some("configuration_changed") => &["kind"],
            _ => return Err("wait_probe 的 kind 未登记".into()),
        };
        if object.keys().any(|key| !allowed.contains(&key.as_str())) {
            return Err("wait_probe 含有未登记字段".into());
        }
        let probe: Self =
            serde_json::from_value(value.clone()).map_err(|e| format!("wait_probe 无效：{e}"))?;
        match &probe {
            Self::PathExists { repository, path, .. } => {
                if repository.is_empty() || repository.len()>64 || !repository.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                    || path.is_empty() || path.len()>4096 || path.contains(['\\',':','\0']) || Path::new(path).is_absolute()
                    || Path::new(path).components().any(|p| !matches!(p, Component::Normal(_) | Component::CurDir)) {
                    return Err("wait_probe 的仓库编号或项目相对路径无效".into());
                }
            }
            Self::TcpReady { address } => { socket(address)?; }
            Self::RetryAfter { seconds } if (15..=3600).contains(seconds) => {}
            Self::ConfigurationChanged => {}
            _ => return Err("wait_probe 仅支持 path_exists、tcp_ready、retry_after（15–3600 秒）或 configuration_changed".into()),
        }
        Ok(Some(probe))
    }
    pub(crate) fn validate_context(&self, state: &WorkflowState) -> Result<(), String> {
        if let Self::PathExists { repository, .. } = self {
            state.repository(repository)?;
        }
        Ok(())
    }
}
fn socket(address: &str) -> Result<SocketAddr, String> {
    let address: SocketAddr = address
        .parse()
        .map_err(|_| "tcp_ready 须使用数字 IP:端口，不进行 DNS 查询")?;
    if address.ip().is_unspecified() || address.port() == 0 {
        return Err("tcp_ready 须指定实际监听地址和非零端口".into());
    }
    Ok(address)
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WaitRecord {
    version: u8,
    binding: RunBinding,
    key: String,
    condition: String,
    probe: WaitProbe,
    resume_phase: RunPhase,
    role_wait: bool,
    status: Status,
    expected_calls: u64,
    pub(crate) attempts: u32,
    probes: u32,
    pub(crate) next_probe_at: u64,
    last_probe_at: Option<u64>,
    config_digest: String,
    last_observation: Value,
    last_error: String,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Waiting,
    Starting,
    Started,
}
fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn delay(probes: u32) -> u64 {
    (15u64 << probes.min(5)).min(300)
}
fn read(directory: &Path) -> Result<Option<WaitRecord>, String> {
    let path = directory.join(FILE);
    let info = match fs::symlink_metadata(&path) {
        Ok(info) => info,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if !info.is_file() || info.len() > 64 * 1024 || path.ancestors().any(Path::is_symlink) {
        return Err("自动恢复记录不是有效普通文件或超过 64 KiB".into());
    }
    let record: WaitRecord = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let supported_phase = match record.resume_phase {
        RunPhase::Done => matches!(record.probe, WaitProbe::FinalEvidenceReady | WaitProbe::ProjectPolicyReady)
            && !record.role_wait,
        phase => matches!(
            phase,
            RunPhase::Plan
                | RunPhase::SpecCheck
                | RunPhase::PlanAssignments
                | RunPhase::Coverage
                | RunPhase::Execute
                | RunPhase::Verify
                | RunPhase::Review
                | RunPhase::Rebuttal
                | RunPhase::Arbitrate
                | RunPhase::ArbitrationCheck
                | RunPhase::Integrate
                | RunPhase::Recover
        ),
    };
    if record.version != 1 || !supported_phase {
        return Err("自动恢复记录的版本或恢复阶段无效".into());
    }
    match record.probe {
        WaitProbe::TransportRetry { seconds: 0..=60 } if !record.role_wait => {}
        WaitProbe::SourceCheckoutReady { ref repository }
            if !record.role_wait && !repository.is_empty() && repository.len() <= 64 => {}
        WaitProbe::BudgetAvailable
        | WaitProbe::StorageAvailable
        | WaitProbe::SharedStorageAvailable
        | WaitProbe::ProjectPolicyReady
        | WaitProbe::SessionCleanup
            if !record.role_wait => {}
        WaitProbe::FinalEvidenceReady if !record.role_wait && record.resume_phase == RunPhase::Done => {}
        _ => {
            WaitProbe::from_report(
                &serde_json::to_value(&record.probe).map_err(|e| e.to_string())?,
            )?;
        }
    }
    Ok(Some(record))
}
fn write(directory: &Path, record: &WaitRecord) -> Result<(), String> {
    save_json(&directory.join(FILE), record).map_err(|e| e.to_string())
}
fn config_digest(directory: &Path, state: &WorkflowState) -> Result<String, String> {
    let settings = directory
        .parent()
        .and_then(Path::parent)
        .ok_or("无效运行目录")?
        .join("agent-settings.json");
    let settings = if settings.exists() {
        if settings.is_symlink()
            || fs::metadata(&settings).map_err(|e| e.to_string())?.len() > 2 * 1024 * 1024
        {
            return Err("执行器设置无效或超过 2 MiB".into());
        }
        Some(file_hash(&settings)?)
    } else {
        None
    };
    let settings_directory = directory
        .parent()
        .and_then(Path::parent)
        .ok_or("无效运行目录")?;
    let mcp_settings = settings_directory.join("mcp-settings.json");
    let mcp_digest = if mcp_settings.exists() {
        if mcp_settings.is_symlink()
            || fs::metadata(&mcp_settings)
                .map_err(|e| e.to_string())?
                .len()
                > 1024 * 1024
        {
            return Err("MCP 设置无效或超过 1 MiB".into());
        }
        Some(file_hash(&mcp_settings)?)
    } else {
        None
    };
    let executables:Vec<_>=[&state.config.worker,&state.config.reviewer].into_iter().chain(state.config.referee.iter()).map(|role|{
        let program=if role.provider=="mcp" {
            role.mcp.as_ref().and_then(|binding|crate::mcp::load(settings_directory,&binding.server).ok()).map(|server|server.program).unwrap_or_default()
        } else {role.program.clone()};
        let metadata=fs::metadata(&program).ok();
        json!({"program":program,"bytes":metadata.as_ref().map(fs::Metadata::len),"modified":metadata.and_then(|m|m.modified().ok()).and_then(|t|t.duration_since(UNIX_EPOCH).ok()).map(|d|d.as_nanos().to_string())})
    }).collect();
    Ok(digest(
        json!([
            state.config,
            settings,
            executables,
            state.pending,
            mcp_digest
        ])
        .to_string()
        .as_bytes(),
    ))
}
fn fresh(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    probe: WaitProbe,
    resume_phase: RunPhase,
    role_wait: bool,
    condition: String,
) -> Result<WaitRecord, String> {
    let initial_delay = match probe {
        WaitProbe::RetryAfter { seconds } | WaitProbe::TransportRetry { seconds } => seconds,
        _ => 15,
    };
    let key = digest(
        json!([
            state.binding,
            checkpoint.next_pending().map(|t| &t.id),
            probe,
            resume_phase
        ])
        .to_string()
        .as_bytes(),
    );
    Ok(WaitRecord {
        version: 1,
        binding: state.binding.clone(),
        key,
        condition,
        probe,
        resume_phase,
        role_wait,
        status: Status::Waiting,
        expected_calls: state.calls,
        attempts: 0,
        probes: 0,
        next_probe_at: clock().saturating_add(initial_delay),
        last_probe_at: None,
        config_digest: config_digest(directory, state)?,
        last_observation: Value::Null,
        last_error: String::new(),
    })
}
fn remember(directory: &Path, mut record: WaitRecord) -> Result<(), String> {
    if let Some(previous) = read(directory)?.filter(|old| old.key == record.key) {
        record.attempts = previous.attempts;
        record.probes = previous.probes;
        record.last_probe_at = previous.last_probe_at;
        record.last_observation = previous.last_observation;
        let minimum = match record.probe {
            WaitProbe::RetryAfter { seconds } | WaitProbe::TransportRetry { seconds } => seconds,
            _ => 15,
        };
        let interval = match record.probe {
            WaitProbe::TransportRetry { seconds } => {
                (seconds.max(1) << record.attempts.min(6)).min(60)
            }
            _ => delay(record.attempts).max(minimum),
        };
        record.next_probe_at = clock().saturating_add(interval);
    }
    write(directory, &record)
}
fn role_record(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<WaitRecord, String> {
    let source = &checkpoint
        .receipts
        .get(SOURCE)
        .cloned()
        .unwrap_or(Value::Null);
    let resume_phase = serde_json::from_value(source["phase"].clone())
        .unwrap_or(state.failed_stage.unwrap_or(RunPhase::Plan));
    let probe = WaitProbe::from_report(&source["report"]["wait_probe"])?
        .unwrap_or(WaitProbe::ConfigurationChanged);
    probe.validate_context(state)?;
    let condition = source["report"]["wait_condition"]
        .as_str()
        .unwrap_or(&state.last_error)
        .to_owned();
    fresh(
        directory,
        state,
        checkpoint,
        probe,
        resume_phase,
        true,
        condition,
    )
}
pub(crate) fn defer_role(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<WorkflowOutcome, String> {
    let record = role_record(directory, state, checkpoint)?;
    let reason = record.condition.clone();
    remember(directory, record)?;
    Ok(WorkflowOutcome::Waiting(reason))
}
pub(crate) fn defer(
    directory: &Path,
    state: &WorkflowState,
    probe: WaitProbe,
    condition: String,
) -> Result<WorkflowOutcome, String> {
    let checkpoint =
        open_run(&state.checkpoint_directory, &state.binding).map_err(|e| e.to_string())?;
    remember(
        directory,
        fresh(
            directory,
            state,
            &checkpoint,
            probe,
            checkpoint.phase,
            false,
            condition.clone(),
        )?,
    )?;
    Ok(WorkflowOutcome::Waiting(condition))
}
pub(crate) fn status(directory: &Path) -> Result<Value, String> {
    let record = match read(directory) {
        Ok(record) => record,
        Err(error) => {
            return Ok(
                json!({"status":"invalid","last_error":format!("自动恢复记录不可用，显式恢复可沿原检查点重建：{error}")}),
            )
        }
    };
    record
        .map(serde_json::to_value)
        .transpose()
        .map_err(|e| e.to_string())
        .map(|v| v.unwrap_or(Value::Null))
}
pub(crate) fn started(directory: &Path) -> Result<(), String> {
    if let Some(mut record) = read(directory)
        .unwrap_or(None)
        .filter(|r| r.status == Status::Starting)
    {
        record.status = Status::Started;
        write(directory, &record)?;
    }
    Ok(())
}

pub(crate) struct Observation {
    guard: String,
    record: WaitRecord,
    ready: bool,
    value: Value,
    config: String,
}
fn guard(state: &WorkflowState, checkpoint: &RunCheckpoint, record: &Option<WaitRecord>) -> String {
    digest(
        json!([
            state.binding,
            state.calls,
            state.config,
            state.pending,
            checkpoint.phase,
            record
        ])
        .to_string()
        .as_bytes(),
    )
}
fn check(
    directory: &Path,
    state: &WorkflowState,
    record: &WaitRecord,
    config: &str,
) -> Result<(bool, Value), String> {
    match &record.probe {
        WaitProbe::ConfigurationChanged => Ok((
            config != record.config_digest,
            json!({"config_digest":config}),
        )),
        WaitProbe::ProjectPolicyReady => {
            let reason = agent_workflow::project_pipeline::verify_current(state).err();
            Ok((reason.is_none(), json!({"reason":reason})))
        }
        WaitProbe::RetryAfter { .. }
        | WaitProbe::TransportRetry { .. }
        | WaitProbe::SessionCleanup => Ok((
            true,
            json!({"retry":record.attempts,"config_digest":config}),
        )),
        WaitProbe::BudgetAvailable => Ok((
            state.pending.is_some() || state.budget_block_reason().is_none(),
            json!({"calls":state.calls,"elapsed_seconds":state.elapsed_seconds,"max_agent_calls":state.config.max_agent_calls,"max_runtime_seconds":state.config.max_runtime_seconds,"provider_usage":state.provider_usage,"max_tokens":state.config.max_tokens,"max_cost_usd":state.config.max_cost_usd}),
        )),
        WaitProbe::SharedStorageAvailable => {
            let (reason, snapshot) = crate::native_quota::gate(directory, state)?;
            Ok((state.pending.is_some() || reason.is_none(), snapshot))
        }
        WaitProbe::SourceCheckoutReady { repository } => {
            let repo = state.repository(repository)?;
            let reason = agent_workflow::source_checkout_blocker(&repo.source_root, &repo.source_branch)?;
            let ready = reason.is_none() && agent_workflow::publication_ready(&repo.source_root, directory)?;
            Ok((
                ready,json!({"repository":repository,"branch":repo.source_branch,"reason":reason,"publication_ready":ready}),
            ))
        }
        WaitProbe::FinalEvidenceReady => {
            let reason = agent_workflow::verify_final_evidence(state).err();
            Ok((reason.is_none(), json!({"reason":reason})))
        }
        WaitProbe::StorageAvailable => {
            let bytes = agent_workflow::directory_bytes(directory)?;
            Ok((
                bytes <= state.config.max_storage_mb * 1024 * 1024,
                json!({"bytes":bytes,"max_storage_mb":state.config.max_storage_mb}),
            ))
        }
        WaitProbe::TcpReady { address } => {
            let ready =
                TcpStream::connect_timeout(&socket(address)?, Duration::from_millis(200)).is_ok();
            Ok((ready, json!({"address":address,"connected":ready})))
        }
        WaitProbe::PathExists {
            repository,
            location,
            path,
        } => {
            let repo = state.repository(repository)?;
            let root = match location {
                Location::Source => repo.source_root,
                Location::Workspace => repo.workspace,
            };
            let target = root.join(path);
            if target.ancestors().any(Path::is_symlink) {
                return Err("等待探测路径包含符号链接".into());
            }
            match fs::metadata(&target) {
                Ok(info) => Ok((
                    true,
                    json!({"exists":true,"bytes":info.len(),"modified":info.modified().ok().and_then(|t|t.duration_since(UNIX_EPOCH).ok()).map(|d|d.as_nanos().to_string())}),
                )),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Ok((false, json!({"exists":false})))
                }
                Err(error) => Err(error.to_string()),
            }
        }
    }
}
/// Observe outside Session's mutex; apply() rejects stale input before any mutation.
pub(crate) fn observe(directory: &Path, now: u64) -> Result<Option<Observation>, String> {
    let state = agent_workflow::read(directory)?;
    let checkpoint =
        open_run(&state.checkpoint_directory, &state.binding).map_err(|e| e.to_string())?;
    if checkpoint.phase == RunPhase::Waiting && checkpoint.receipts.contains_key("/managed/escalated") {
        return Ok(None);
    }
    let saved = read(directory)?;
    let mut record = match &saved {
        Some(record) if record.binding == state.binding => record.clone(),
        None if checkpoint.phase == RunPhase::Waiting => {
            role_record(directory, &state, &checkpoint)?
        }
        _ => return Ok(None),
    };
    if record.status == Status::Started
        || record.expected_calls != state.calls
        || record.status == Status::Waiting
            && record.role_wait
            && checkpoint.phase != RunPhase::Waiting
        || record.status == Status::Starting
            && ![RunPhase::Waiting, record.resume_phase].contains(&checkpoint.phase)
    {
        return Ok(None);
    }
    if record.next_probe_at > now && saved.is_some() {
        return Ok(None);
    }
    let stamp = guard(&state, &checkpoint, &saved);
    let config = config_digest(directory, &state)?;
    if config != record.config_digest {
        record.attempts = 0;
    }
    record.last_error.clear();
    let result = if record.status == Status::Starting {
        Ok((true, record.last_observation.clone()))
    } else {
        check(directory, &state, &record, &config)
    };
    let (mut ready, value) = match result {
        Ok(value) => value,
        Err(error) => {
            record.last_error = error;
            (false, Value::Null)
        }
    };
    if record.status == Status::Waiting
        && record.attempts >= MAX_RESUMES
        && !matches!(
            record.probe,
            WaitProbe::SessionCleanup
                | WaitProbe::BudgetAvailable
                | WaitProbe::StorageAvailable
                | WaitProbe::SharedStorageAvailable
        )
    {
        ready = false;
        record.last_error =
            "同一等待已自动恢复 3 次；请修正探测条件、更新执行配置或显式恢复".into();
    }
    record.last_probe_at = Some(now);
    record.probes = record.probes.saturating_add(1);
    let interval = match record.probe {
        WaitProbe::TransportRetry { seconds } => (seconds.max(1) << record.attempts.min(6)).min(60),
        WaitProbe::RetryAfter { seconds } => seconds.max(delay(record.probes - 1)),
        _ => delay(record.probes - 1),
    };
    record.next_probe_at = now.saturating_add(interval);
    Ok(Some(Observation {
        guard: stamp,
        record,
        ready,
        value,
        config,
    }))
}
/// Called only under Session's idle-task lock. A ready observation is not acceptance.
pub(crate) fn apply(directory: &Path, mut observed: Observation) -> Result<bool, String> {
    let state = agent_workflow::read(directory)?;
    let mut checkpoint =
        open_run(&state.checkpoint_directory, &state.binding).map_err(|e| e.to_string())?;
    if checkpoint.phase == RunPhase::Waiting && checkpoint.receipts.contains_key("/managed/escalated") {
        return Ok(false);
    }
    if guard(&state, &checkpoint, &read(directory)?) != observed.guard {
        return Ok(false);
    }
    if config_digest(directory, &state)? != observed.config {
        return Ok(false);
    }
    if observed.record.status == Status::Waiting
        && observed.record.role_wait
        && observed.record.attempts < MAX_RESUMES
        && observed.record.last_error.is_empty()
        && state.budget_block_reason().is_none()
    {
        if let WaitProbe::PathExists {
            repository,
            location: Location::Source,
            path,
        } = &observed.record.probe
        {
            if repository == "main"
                && crate::native_followup::on_path_wait(
                    directory,
                    &state,
                    path,
                    &observed.record.key,
                    &observed.record.condition,
                    observed.value["exists"] == false,
                )?
            {
                (observed.ready, observed.value) =
                    check(directory, &state, &observed.record, &observed.config)?;
            }
        }
    }
    // Finalizing a saved delivery does not reserve another role call.
    if observed.ready
        && !matches!(observed.record.probe, WaitProbe::SessionCleanup | WaitProbe::FinalEvidenceReady)
        && !(observed.record.probe == WaitProbe::ProjectPolicyReady && checkpoint.phase == RunPhase::Done)
        && state.pending.is_none()
        && state.budget_block_reason().is_some()
    {
        observed.ready = false;
        observed.record.last_error = state.budget_block_reason().unwrap();
    }
    observed.record.last_observation = observed.value;
    if observed.ready {
        if observed.record.status != Status::Starting {
            observed.record.attempts = observed.record.attempts.saturating_add(1);
        }
        observed.record.status = Status::Starting;
        observed.record.config_digest = observed.config;
        write(directory, &observed.record)?;
        resume(directory, &state, &mut checkpoint, &observed.record, "Watchdog")?;
    } else {
        write(directory, &observed.record)?;
    }
    Ok(observed.ready)
}
fn resume(
    _directory: &Path,
    state: &WorkflowState,
    checkpoint: &mut RunCheckpoint,
    record: &WaitRecord,
    actor: &str,
) -> Result<(), String> {
    if checkpoint.phase == RunPhase::Waiting {
        let action = if actor == "Human" { "resume-wait" } else { "ready" };
        checkpoint.phase = crate::workflow_routes::transition(
            checkpoint.phase, actor, action, record.resume_phase,
        )?;
    }
    checkpoint.receipts.insert(OBSERVATION.into(),json!({"binding":state.binding,"probe":record.probe,"observation":record.last_observation,"fingerprint":digest(json!([record.probe,record.last_observation]).to_string().as_bytes()),"acceptance":false}));
    save_run(&state.checkpoint_directory, checkpoint).map_err(|e| e.to_string())
}
pub(crate) fn resume_manual(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &mut RunCheckpoint,
) -> Result<(), String> {
    let saved = match read(directory) {
        Ok(saved) => saved,
        Err(_) => {
            static INVALID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let sequence = INVALID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            fs::rename(
                directory.join(FILE),
                directory.join(format!(
                    "recovery-wait.invalid-{}-{sequence}.json",
                    std::process::id()
                )),
            )
            .map_err(|e| e.to_string())?;
            None
        }
    };
    let mut record = match saved.filter(|r| r.binding == state.binding) {
        Some(record) => record,
        None => role_record(directory, state, checkpoint)?,
    };
    record.attempts = 0;
    record.status = Status::Starting;
    record.expected_calls = state.calls;
    record.next_probe_at = 0;
    record.last_observation =
        json!({"manual":true,"config_digest":config_digest(directory,state)?});
    record.last_error.clear();
    write(directory, &record)?;
    resume(directory, state, checkpoint, &record, "Human")
}
pub(crate) fn launch_failed(directory: &Path, error: &str) -> Result<(), String> {
    if let Some(mut record) = read(directory)? {
        record.last_error = error.into();
        write(directory, &record)?;
    }
    Ok(())
}
pub(crate) fn nudge(directory: &Path) -> Result<(), String> {
    if let Some(mut record) = read(directory)
        .unwrap_or(None)
        .filter(|r| r.status == Status::Waiting)
    {
        record.next_probe_at = 0;
        write(directory, &record)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_checkpoint::{create_run, RunBudget};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(std::path::PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture(probe: Value) -> (Fixture, std::path::PathBuf, WorkflowState, RunCheckpoint) {
        let root = std::env::temp_dir().join(format!(
            "native-wait-journal-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let run = root.join("data/native-runs/task-1");
        fs::create_dir_all(&run).unwrap();
        let role = json!({"program":std::env::current_exe().unwrap()});
        let state:WorkflowState=serde_json::from_value(json!({
            "config":{"requirement":"测试等待恢复","cwd":root,"worker":role,"reviewer":role},
            "binding":{"run_id":"task-1","candidate_id":"candidate","input_revision":"revision"},
            "workspace":root,"checkpoint_directory":run.join("checkpoint"),"source_branch":"main","task_branch":"task","creation_fingerprint":"baseline",
            "calls":1,"elapsed_seconds":0.0,"created_at":0,"updated_at":0,"last_error":"等待配置","pending":null,"failed_stage":null,"deliveries":[]
        })).unwrap();
        let checkpoint = RunCheckpoint {
            binding: state.binding.clone(),
            phase: RunPhase::Waiting,
            tasks: vec![],
            accepted: vec![],
            budget: RunBudget {
                authorized: Default::default(),
                used: Default::default(),
            },
            receipts: std::collections::BTreeMap::from([(
                SOURCE.into(),
                json!({"phase":"plan","report":{"wait_condition":"等待配置","wait_probe":probe}}),
            )]),
        };
        fs::create_dir_all(&state.checkpoint_directory).unwrap();
        create_run(&state.checkpoint_directory, &checkpoint).unwrap();
        save_json(&run.join("workflow.json"), &state).unwrap();
        defer_role(&run, &state, &checkpoint).unwrap();
        (Fixture(root), run, state, checkpoint)
    }
    #[test]
    fn human_escalation_cannot_be_resumed_by_an_old_probe_or_configuration_change() {
        let (_fixture, run, state, mut checkpoint) = fixture(json!({"kind":"configuration_changed"}));
        let observed = observe(&run, u64::MAX).unwrap().unwrap();
        checkpoint.receipts.insert("/managed/escalated".into(), json!({"reason":"待人工核对范围"}));
        save_run(&state.checkpoint_directory, &checkpoint).unwrap();
        assert!(!apply(&run, observed).unwrap());
        assert!(observe(&run, u64::MAX).unwrap().is_none());
        assert_eq!(open_run(&state.checkpoint_directory, &state.binding).unwrap(), checkpoint);
    }

    #[test]
    fn final_evidence_wait_at_the_call_limit_can_recover_without_a_role_call() {
        let (_fixture, run, mut state, mut checkpoint) =
            fixture(json!({"kind":"configuration_changed"}));
        state.config.max_agent_calls = state.calls;
        assert!(state.budget_block_reason().is_some());
        checkpoint.phase = RunPhase::Done;
        let report = run.join("accepted-report.json");
        let good = b"approved report";
        fs::write(&report, b"changed report").unwrap();
        state.deliveries.push(json!({"kind":"accepted","task_id":"FINAL",
            "input_revision":state.binding.input_revision,
            "controller_check":{"report":report,"report_sha256":digest(good),"artifact_hashes":{}}}));
        save_run(&state.checkpoint_directory, &checkpoint).unwrap();
        save_json(&run.join("workflow.json"), &state).unwrap();
        defer(&run, &state, WaitProbe::FinalEvidenceReady, "缺少最终交付证据".into()).unwrap();
        let first = observe(&run, clock() + 30).unwrap().unwrap();
        assert!(!apply(&run, first).unwrap());
        assert_eq!(read(&run).unwrap().unwrap().attempts, 0);
        fs::write(report, good).unwrap();
        let next = observe(&run, clock() + 120).unwrap().unwrap();
        assert!(apply(&run, next).unwrap());
        let saved = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        assert_eq!(saved.phase, RunPhase::Done);
        assert_eq!(saved.budget, checkpoint.budget);
        assert_eq!(saved.receipts[OBSERVATION]["acceptance"], false);
        assert_eq!(agent_workflow::read(&run).unwrap().calls, state.calls);
    }

    #[test]
    fn long_retry_delay_and_a_reserved_last_resume_survive_an_incomplete_transition() {
        let (_fixture, run, state, checkpoint) =
            fixture(json!({"kind":"retry_after","seconds":3600}));
        let now = clock();
        assert!(observe(&run, now + 15).unwrap().is_none());
        let mut record = read(&run).unwrap().unwrap();
        record.attempts = 2;
        write(&run, &record).unwrap();
        assert!(apply(&run, observe(&run, now + 3601).unwrap().unwrap()).unwrap());
        assert_eq!(read(&run).unwrap().unwrap().attempts, 3);
        // Reproduce a crash after saving Starting and before changing the phase.
        save_run(&state.checkpoint_directory, &checkpoint).unwrap();
        let resumed = observe(&run, now + 7202).unwrap().unwrap();
        assert!(apply(&run, resumed).unwrap());
        assert_eq!(read(&run).unwrap().unwrap().attempts, 3);
        assert_eq!(
            open_run(&state.checkpoint_directory, &state.binding)
                .unwrap()
                .phase,
            RunPhase::Plan
        );
        started(&run).unwrap();
        assert!(observe(&run, now + 10800).unwrap().is_none());
    }
    #[test]
    fn a_configuration_update_invalidates_a_readiness_observation_before_mutation() {
        let (_fixture, run, mut state, _checkpoint) =
            fixture(json!({"kind":"retry_after","seconds":15}));
        let observation = observe(&run, clock() + 30).unwrap().unwrap();
        state.config.reviewer.model = "new-model".into();
        save_json(&run.join("workflow.json"), &state).unwrap();
        assert!(!apply(&run, observation).unwrap());
        assert_eq!(
            open_run(&state.checkpoint_directory, &state.binding)
                .unwrap()
                .phase,
            RunPhase::Waiting
        );
        assert_eq!(read(&run).unwrap().unwrap().attempts, 0);
    }
}
