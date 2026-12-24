// AM-CONTRACT ER3: 输入沿既有任务和候选绑定，只读recovery-status返回当前绑定、phase、task及计数摘要；grant-attempt仅checkpoint保存，仍经Session单写锁，不修改原业务报告。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
//! Idle-task input changes and durable recovery of version updates.
use super::*;

/// Task-local management is serialized by Session while roles are idle.
pub fn manage(directory: &Path, action: &str, payload: &Value) -> Result<Value, String> {
    if ![
        "recovery-status",
        "detail",
        "progress",
        "history",
        "delivery-manifest",
        "resource-usage",
        "report-draft",
        "plan-approval",
        "publication-queue",
        "history-evaluate",
        "design-artifacts",
        "design-preview",
        "business-progress",
        "git-record",
        "audit-history",
    ]
    .contains(&action)
    {
        recover_input_update(directory)?;
        report_correction::recover(directory)?;
        delivery::recover_merge(directory)?;
        delivery::recover_conflict(directory)?;
        delivery::recover_source_publication(directory)?;
    }
    let mut state = read(directory)?;
    match action {
        "recovery-status" | "grant-attempt" => {
            let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
            if action == "recovery-status" { return Ok(managed_limits::recovery_status(&checkpoint)); }
            if state.active_since.is_some() { return Err("任务正在执行，请先停止后授权续接".into()); }
            let receipt = managed_limits::grant_attempt(&mut checkpoint, payload)?;
            save_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
            return Ok(receipt);
        }
        "history-evaluate" => return crate::history_evaluation::evaluate(directory),
        "publication-queue" => return delivery::publication_queue(&state, directory),
        "design-artifacts" => return design::delivered(&state),
        "design-preview" => {
            let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
            return design::preview(&state, &checkpoint, payload);
        }
        "plan-approval" | "approve-plan" | "approve-module" => {
            let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
            if action == "plan-approval" {
                return Ok(plan_approval::status(&state, &checkpoint, true));
            }
            let result = plan_approval::approve(&state, &mut checkpoint, action, payload)?;
            save_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
            return Ok(result);
        }
        "business-progress" => {
            let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
            return Ok(history::business(&state, &checkpoint));
        }
        "git-record" => return history::git_record(directory, &state, payload),
        "audit-history" => {
            let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
            return history::maintain(directory, &state, &checkpoint, payload);
        }
        "delivery-manifest" => {
            let path = directory.join("delivery-manifest.json");
            if !path.is_file() {
                return Ok(json!({"available":false,"reason":"当前任务尚未生成交付清单"}));
            }
            let mut manifest: Value =
                serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)?;
            manifest["current"] =
                json!(manifest["binding"]["input_revision"] == state.binding.input_revision);
            return Ok(manifest);
        }
        "detail" | "progress" | "history" => {
            let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
            let current_assignment = if checkpoint.phase == RunPhase::Done {
                None
            } else {
                checkpoint.next_pending().map(|task| &task.id)
            };
            return Ok(
                json!({"workflow":state,"checkpoint":checkpoint,"current_assignment":current_assignment,"acceptance":acceptance::status(&state,&checkpoint)}),
            );
        }
        "cache-cleanup" => {
            let mut rows = Vec::new();
            for name in
                std::iter::once("main").chain(state.config.repositories.keys().map(String::as_str))
            {
                let repo = state.repository(name)?;
                let result = crate::native_cache::prune(
                    &repo.source_root,
                    0,
                    payload["preview"].as_bool().unwrap_or(true),
                )?;
                rows.push(json!({"repository":name,"result":result}));
            }
            return Ok(json!({"repositories":rows}));
        }
        "resource-usage" => {
            return crate::native_quota::observe(directory, &state, true);
        }
        "budget" => {
            for (key, field) in [
                ("memory_mb", &mut state.config.memory_mb),
                ("file_size_mb", &mut state.config.file_size_mb),
                ("max_history_mb", &mut state.config.max_history_mb),
                ("max_agent_state_mb", &mut state.config.max_agent_state_mb),
                ("max_shared_cache_mb", &mut state.config.max_shared_cache_mb),
            ] {
                if let Some(value) = payload.get(key) {
                    *field = value
                        .as_u64()
                        .filter(|v| *v <= 1_048_576)
                        .ok_or("进程与共享存储上限须为 0–1048576 MB，0 表示不限制")?;
                }
            }
            state.config.validate_resource_limits()?;
            state.config.validate_service_limits(
                directory
                    .parent()
                    .and_then(Path::parent)
                    .ok_or("任务数据目录无效")?,
            )?;

            if let Some(value) = payload.get("max_tokens") {
                state.config.max_tokens = value
                    .as_u64()
                    .filter(|v| {
                        *v <= 1_000_000_000_000 && (*v == 0 || *v >= state.provider_usage.tokens)
                    })
                    .ok_or("Token 上限须为不小于已报告用量的整数，0 表示不限制")?;
            }
            if let Some(value) = payload.get("max_cost_usd") {
                state.config.max_cost_usd = value
                    .as_f64()
                    .filter(|v| {
                        v.is_finite()
                            && (0.0..=1_000_000_000.0).contains(v)
                            && (*v == 0.0 || *v >= state.provider_usage.cost_usd)
                    })
                    .ok_or("费用上限须不小于已报告费用，0 表示不限制")?;
            }
            if let Some(value) = payload.get("max_storage_mb") {
                state.config.max_storage_mb = value
                    .as_u64()
                    .filter(|n| *n > 0 && *n <= 20480)
                    .ok_or("项目存储上限须为 1–20480 MB")?;
            }
            for (key, current, used) in [
                (
                    "max_agent_calls",
                    &mut state.config.max_agent_calls,
                    state.calls,
                ),
                (
                    "max_runtime_seconds",
                    &mut state.config.max_runtime_seconds,
                    state.elapsed_seconds.ceil() as u64,
                ),
            ] {
                if let Some(value) = payload.get(key) {
                    let total = value
                        .as_u64()
                        .filter(|n| *n >= used && *n > 0)
                        .ok_or("新上限须为不小于已消耗用量的正整数")?;
                    *current = total;
                }
            }
        }
        "execution-settings" => {
            let object = payload.as_object().ok_or("执行参数须为对象")?;
            if object.keys().any(|key| {
                ![
                    "turn_timeout_seconds",
                    "idle_timeout_seconds",
                    "network_retry_seconds",
                    "retry_delay_seconds",
                    "max_output_bytes",
                ]
                .contains(&key.as_str())
            }) {
                return Err("执行参数包含未知字段".into());
            }
            for (key, field) in [
                (
                    "turn_timeout_seconds",
                    &mut state.config.turn_timeout_seconds,
                ),
                (
                    "idle_timeout_seconds",
                    &mut state.config.idle_timeout_seconds,
                ),
                (
                    "network_retry_seconds",
                    &mut state.config.network_retry_seconds,
                ),
                ("retry_delay_seconds", &mut state.config.retry_delay_seconds),
            ] {
                if let Some(value) = payload.get(key) {
                    *field = value.as_u64().ok_or("执行时限须为非负整数秒")?;
                }
            }
            if let Some(value) = payload.get("max_output_bytes") {
                state.config.max_output_bytes = value
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or("输出上限须为整数字节")?;
            }
            state.config.validate_execution_policy()?;
        }
        "roles" => {
            let mut next = state.config.clone();
            if let Some(role) = payload.get("worker") {
                next.worker = serde_json::from_value(role.clone()).map_err(err)?;
            }
            if let Some(role) = payload.get("reviewer") {
                next.reviewer = serde_json::from_value(role.clone()).map_err(err)?;
            }
            // Resolve inherited roles before validation so all role updates commit together.
            let referee_inherits_reviewer = if let Some(role) = payload.get("referee") {
                next.referee = serde_json::from_value(role.clone()).map_err(err)?;
                next.task_type == "code" && next.referee.is_none()
            } else {
                state.referee_inherits_reviewer
            };
            if referee_inherits_reviewer {
                next.referee = Some(next.reviewer.clone());
            }
            next.validate()?;
            next.validate_service_limits(
                directory
                    .parent()
                    .and_then(Path::parent)
                    .ok_or("任务数据目录无效")?,
            )?;
            state.config = next;
            state.referee_inherits_reviewer = referee_inherits_reviewer;
        }
        "directions" | "queue" => {
            let mut result = submit_input(directory, action, payload)?;
            match inputs::apply(directory, &mut state) {
                Ok(true) => result["status"] = json!("applied"),
                Err(error) => {
                    result["application_error"] =
                        json!(format!("需求已保存，应用失败，修复后恢复任务：{error}"))
                }
                _ => {}
            }
            result["updated_at"] = json!(state.updated_at);
            result["calls"] = json!(state.calls);
            result["elapsed_seconds"] = json!(state.elapsed_seconds);
            return Ok(result);
        }
        "queue-remove" => {
            let index = payload["index"].as_u64().ok_or("缺少队列位置")? as usize;
            if index >= state.requirement_queue.len() {
                return Err("队列位置不存在".into());
            }
            state.requirement_queue.remove(index);
        }
        "queue-move" => {
            let from = payload["from"].as_u64().ok_or("缺少队列原位置")? as usize;
            let to = payload["to"].as_u64().ok_or("缺少队列目标位置")? as usize;
            if from >= state.requirement_queue.len() || to >= state.requirement_queue.len() {
                return Err("队列位置不存在".into());
            }
            let row = state.requirement_queue.remove(from);
            state.requirement_queue.insert(to, row);
        }
        "checks" => {
            if state.config.task_type == "design" {
                return Err("界面设计使用内置图纸验收".into());
            }
            if state.pending.is_some() {
                return Err("存在未接收报告，请先处理报告后调整检查".into());
            }
            let checks: BTreeMap<String, String> =
                serde_json::from_value(payload["checks"].clone()).map_err(err)?;
            if checks.iter().any(|(id, command)| {
                id.trim().is_empty() || command.trim().is_empty() || command.len() > 16000
            }) {
                return Err("检查编号和命令不能为空，单条命令不能超过 16000 字节".into());
            }
            let mut checkpoint =
                open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
            let mut next = state.config.clone();
            next.checks = checks;
            if let Some(collectors) = payload.get("coverage_collectors") {
                next.coverage_collectors =
                    serde_json::from_value(collectors.clone()).map_err(err)?;
            } else {
                next.coverage_collectors
                    .retain(|id, _| next.checks.contains_key(id));
            }
            if next.coverage_collectors.len() > 30 {
                return Err("覆盖率采集配置最多 30 项".into());
            }
            for (id, collector) in &next.coverage_collectors {
                if !next.checks.contains_key(id) {
                    return Err(format!("覆盖率采集引用未登记检查：{id}"));
                }
                collector.freeze()?;
            }
            next.acceptance_plan = None;
            acceptance::validate(&next)?;
            project_pipeline::validate(&next, &state.project_policies)?;
            state.config = next;
            state.config.requirement.push_str(&format!(
                "\n\n[检查配置调整 {}]\n{}",
                now(),
                serde_json::to_string(&json!({"checks":state.config.checks,"coverage_collectors":state.config.coverage_collectors})).map_err(err)?
            ));
            update_input(directory, &mut state, &mut checkpoint)?;
        }
        "report-draft" => return report_correction::draft(directory, &state),
        "retry-report" => return report_correction::correct(directory, &mut state, payload),
        "replan-recovery" => return report_correction::replan(directory, &mut state, payload),
        "resume-wait" => {
            let mut checkpoint =
                open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
            if let Some(revision) = payload.get("recovery_revision") {
                if *revision != managed_limits::recovery_status(&checkpoint)["revision"] {
                    return Err("等待条件已变化，请重新读取诊断后续接".into());
                }
            }
            if checkpoint.phase != RunPhase::Waiting {
                return Err("当前没有角色等待条件".into());
            }
            if managed_limits::reason(&checkpoint).is_some() {
                return Err("当前等待人工裁决，请通过 replan-recovery 提交具体处理记录；直接继续不能解除升级或续期次数".into());
            }
            crate::native_wait::resume_manual(directory, &state, &mut checkpoint)?;
        }
        _ => return Err("未知原生 AI 任务操作".into()),
    }
    if action == "budget" {
        let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
        checkpoint.budget.authorized =
            serde_json::from_value(state.config.authorized_budget()).map_err(err)?;
        checkpoint.budget.used = serde_json::from_value(state.used_budget()).map_err(err)?;
        save_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
    }
    persist(directory, &mut state)?;
    if ["budget", "roles", "retry-report", "execution-settings"].contains(&action) {
        crate::native_wait::nudge(directory)?;
    }
    Ok(
        json!({"updated_at":state.updated_at,"calls":state.calls,"elapsed_seconds":state.elapsed_seconds}),
    )
}

pub(super) fn update_input(
    directory: &Path,
    state: &mut WorkflowState,
    checkpoint: &mut RunCheckpoint,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    crate::review_guard::supersede_arbitration(checkpoint).map_err(err)?;
    let spec_check = crate::workflow_contract::SPEC_CHECK;
    if let Some((version, receipt)) = crate::workflow_contract::version(checkpoint)
        .as_str()
        .zip(checkpoint.receipts.get(spec_check))
        .filter(|(version, receipt)| {
            receipt["passed"] == true && receipt["spec_version"] == *version
        })
    {
        checkpoint
            .receipts
            .insert(format!("{spec_check}/{version}"), receipt.clone());
    }
    state.binding.input_revision = Sha256::digest(state.config.requirement.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    state.checkpoint_directory = directory
        .join("revisions")
        .join(&state.binding.input_revision);
    checkpoint.binding = state.binding.clone();
    checkpoint.phase = RunPhase::Plan;
    // An archived input keeps its original protocol. A fresh code revision starts with serial design.
    if state.config.task_type == "code" {
        checkpoint.receipts.insert(worker_design::REQUIRED.into(), json!(1));
    }
    checkpoint.receipts.remove("/planning/proposal");
    checkpoint.receipts.remove("/planning/feedback");
    checkpoint
        .receipts
        .remove(crate::workflow_contract::WORK_PLAN);
    checkpoint.receipts.remove("/contract/coverage-collectors");
    // The next assignment starts from the retained candidate. Its execution
    // baseline must not include changes already submitted by the previous role.
    checkpoint.receipts.remove("/worker/input-tree");
    state.last_error.clear();
    state.pending = None;
    state.pending_phase = None;
    state.invalid_report = None;
    state.invalid_report_phase = None;
    state.report_repairs = 0;
    state.failed_stage = None;
    state.merge_verification = None;
    persist_successor(directory, state, checkpoint)
}
pub(super) fn persist_successor(
    directory: &Path,
    state: &mut WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<(), String> {
    // Authoritative version transaction survives a crash between the journals.
    save_json(
        &directory.join("input-update.json"),
        &json!({"workflow":state,"checkpoint":checkpoint}),
    )
    .map_err(err)?;
    fs::create_dir_all(&state.checkpoint_directory).map_err(err)?;
    create_run(&state.checkpoint_directory, checkpoint).map_err(err)?;
    persist(directory, state)?;
    fs::remove_file(directory.join("input-update.json")).map_err(err)
}
pub(super) fn recover_input_update(directory: &Path) -> Result<(), String> {
    let path = directory.join("input-update.json");
    if !path.exists() {
        return Ok(());
    }
    let transaction: Value = serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
    let checkpoint: RunCheckpoint =
        serde_json::from_value(transaction["checkpoint"].clone()).map_err(err)?;
    let mut state: WorkflowState =
        serde_json::from_value(transaction["workflow"].clone()).map_err(err)?;
    fs::create_dir_all(&state.checkpoint_directory).map_err(err)?;
    if state.checkpoint_directory.join("state.json").exists() {
        open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    } else {
        create_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
    }
    persist(directory, &mut state)?;
    fs::remove_file(path).map_err(err)
}

pub fn cleanup_completed(directory: &Path) -> Result<Value, String> {
    let state = read(directory)?;
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    if checkpoint.phase != RunPhase::Done {
        return Err("任务尚未完成，保留工作副本".into());
    }
    repositories::verify_final_evidence(&state)?;
    repositories::complete(directory, &state, &checkpoint)?;
    repositories::cleanup(directory, &state)
}
