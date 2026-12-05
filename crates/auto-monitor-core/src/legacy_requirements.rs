//! Translate retained user input into native continuation requirements.
use super::*;
use crate::agent_workflow::AgentTask;
use base64::Engine;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn capture(root: &Path, state: &Value, protocol: &Value) -> Result<Value, String> {
    fn records(root: &Path, name: &str, field: &str) -> Result<Value, String> {
        let path = root.join(name);
        if !path.exists() && !path.is_symlink() {
            return Ok(json!([]));
        }
        let value = read_json(&path)?;
        match value.get(field) {
            Some(Value::Array(rows)) => Ok(json!(rows)),
            _ => Err(format!("旧任务输入 {name} 的 {field} 须为列表")),
        }
    }
    let routing = protocol
        .get("routing")
        .filter(|value| value.is_object())
        .unwrap_or(state);
    Ok(json!({
        "directions":records(root,"directions.json","messages")?,
        "queue":records(root,"requirement-queue.json","items")?,
        "attachments":records(root,"requirement-attachments.json","attachments")?,
        "cycles":routing.get("requirement_cycles").or_else(|| state.get("requirement_cycles")).cloned().unwrap_or(json!([])),
        "active":routing.get("active_queued_requirement").or_else(||state.get("active_queued_requirement")).cloned().unwrap_or(Value::Null),
    }))
}

fn items<'a>(value: &'a Value, field: &str, maximum: usize) -> Result<&'a [Value], String> {
    let rows = value[field]
        .as_array()
        .ok_or_else(|| format!("旧任务输入 {field} 须为列表"))?;
    if rows.len() > maximum {
        return Err(format!("旧任务输入 {field} 超过 {maximum} 条"));
    }
    Ok(rows)
}

fn text<'a>(row: &'a Value, field: &str) -> Result<&'a str, String> {
    row[field]
        .as_str()
        .filter(|text| !text.trim().is_empty() && text.len() <= 128 * 1024 && !text.contains('\0'))
        .ok_or_else(|| format!("旧任务输入缺少有效的 {field}"))
}

fn matches_queue(item: &Value, checkpoint: &Value) -> bool {
    // Older protocol checkpoints kept only id/text/at when promoting a queue
    // item. Restore its attachments from the retained queue, while rejecting
    // conflicting fields that the checkpoint actually includes.
    ["id", "text", "at", "attachments"].iter().all(|field| {
        checkpoint
            .get(field)
            .is_none_or(|value| item[*field] == *value)
    })
}

/// Validate retained inputs before creating a worktree. The returned history
/// remains separate from native acceptance and is saved with the new workflow.
pub fn prepare_task(legacy: &Value, data: &Path, agent: &mut AgentTask) -> Result<Value, String> {
    inherit_acceptance(legacy, agent)?;
    for (old, current) in [
        ("memory_bytes", &mut agent.memory_mb),
        ("file_bytes", &mut agent.file_size_mb),
        ("max_history_bytes", &mut agent.max_history_mb),
        ("max_agent_state_bytes", &mut agent.max_agent_state_mb),
    ] {
        if *current == 0 {
            if let Some(value) = legacy["state"]["usage"]
                .get(old)
                .or_else(|| legacy["state"].get(old))
            {
                let bytes = value.as_u64().ok_or("旧任务资源上限无效")?;
                if bytes % (1024 * 1024) != 0 {
                    return Err(
                        "旧任务资源上限不是整 MB，请在续接配置中明确填写对应 MB 上限".into(),
                    );
                }
                *current = bytes / (1024 * 1024);
            }
        }
    }
    agent.validate_resource_limits()?;
    // Keep existing positive caps unless the continuation explicitly supplies a replacement.
    let policy = &legacy["state"]["quality_policy"];
    if agent.max_tokens == 0 {
        if let Some(value) = policy.get("max_tokens") {
            agent.max_tokens = value
                .as_u64()
                .filter(|v| *v <= 1_000_000_000_000)
                .ok_or("旧任务 Token 上限无效")?;
        }
    }
    if agent.max_cost_usd == 0.0 {
        if let Some(value) = policy.get("max_cost_usd") {
            agent.max_cost_usd = value
                .as_f64()
                .filter(|v| v.is_finite() && (0.0..=1_000_000_000.0).contains(v))
                .ok_or("旧任务费用上限无效")?;
        }
    }
    crate::provider_usage::UsageMeter::from_legacy(
        &legacy["state"]["usage"]["provider_reported"],
        legacy["state"]["usage"]["agent_calls"]
            .as_u64()
            .unwrap_or(0),
    )?;
    let inputs = &legacy["inputs"];
    let directions = items(inputs, "directions", 64)?;
    let queue = items(inputs, "queue", 200)?;
    let cycles = items(inputs, "cycles", 200)?;
    let initial = items(inputs, "attachments", 200)?;
    let mut ids = BTreeSet::new();
    for row in queue {
        if !ids.insert(text(row, "id")?) {
            return Err("旧任务后续队列编号重复".into());
        }
    }
    let mut completed = BTreeSet::new();
    for cycle in cycles {
        if let Some(queued) = cycle["handoff"]
            .get("queued_requirement")
            .filter(|item| !item.is_null())
        {
            let id = text(queued, "id")?;
            if !completed.insert(id.to_owned()) {
                return Err("旧任务需求周期重复接收同一队列项".into());
            }
            if let Some(item) = queue.iter().find(|item| item["id"] == id) {
                if !matches_queue(item, queued) {
                    return Err(format!("旧任务已完成队列项与周期记录不一致：{id}"));
                }
            }
        }
    }
    let active = inputs.get("active").filter(|row| !row.is_null());
    if let Some(active) = active {
        let id = text(active, "id")?;
        if completed.contains(id) {
            return Err("旧任务当前需求已经出现在已完成周期中".into());
        }
        if let Some(item) = queue.iter().find(|item| item["id"] == id) {
            if !matches_queue(item, active) {
                return Err("旧任务当前需求与队列记录不一致".into());
            }
        }
        if legacy["original_status"] == "done" {
            completed.insert(id.to_owned());
        }
    }
    let mut appendix = String::new();
    let mut converted = agent.attachments.clone();
    let mut imported = BTreeMap::new();
    attach(initial, legacy, data, &mut imported, &mut converted)?;
    let mut seen = BTreeSet::new();
    for row in directions {
        let id = text(row, "id")?;
        if !seen.insert(id) {
            return Err("旧任务补充要求编号重复".into());
        }
        let amendment = text(row, "text")?;
        appendix.push_str(&format!(
            "\n\n[旧任务追加要求 {} · {}]\n{amendment}",
            id,
            row["at"].as_str().unwrap_or("时间未记录")
        ));
        attach_row(row, legacy, data, &mut imported, &mut converted)?;
    }
    if let Some(active) = active
        .filter(|row| !completed.contains(row["id"].as_str().unwrap_or("")))
        .map(|row| {
            queue
                .iter()
                .find(|item| item["id"] == row["id"])
                .unwrap_or(row)
        })
    {
        appendix.push_str(&format!(
            "\n\n[旧任务当前需求 {}]\n{}",
            text(active, "id")?,
            text(active, "text")?
        ));
        attach_row(active, legacy, data, &mut imported, &mut converted)?;
    }
    let mut pending = Vec::new();
    for row in queue {
        let id = text(row, "id")?;
        if completed.contains(id) || active.is_some_and(|active| active["id"] == id) {
            continue;
        }
        let mut files = Vec::new();
        attach_row(row, legacy, data, &mut imported, &mut files)?;
        pending.push(json!({"text":text(row,"text")?,"attachments":files,"legacy_id":id,"legacy_at":row["at"]}));
    }
    // Preserve the newest instruction after the retained amendments, so explicit
    // changes in the continuation request keep their original ordering.
    let original = legacy["requirement"].as_str().unwrap_or("");
    let mut requirement = format!(
        "{original}{appendix}\n\n[本次续接要求]\n{}",
        agent.requirement
    );
    requirement.push_str("\n\n核对历史候选与当前源码，保留已交付行为及需求周期，只实施剩余要求；历史接收记录供独立审查判断适用范围。");
    let total = converted.len()
        + pending
            .iter()
            .filter_map(|row| row["attachments"].as_array())
            .map(Vec::len)
            .sum::<usize>();
    if total > 20 {
        return Err("旧任务与本次续接累计附件超过原生任务的 20 个上限，请拆分续接范围".into());
    }
    let mut next = agent.clone();
    next.requirement = requirement;
    next.attachments = converted;
    next.validate()?;
    *agent = next;
    Ok(
        json!({"directions":directions,"cycles":cycles,"active":active,"completed_queue_ids":completed,"queue":pending,"attachments":imported,"current_attachments":agent.attachments,"native_acceptance":false}),
    )
}

fn inherit_acceptance(legacy: &Value, agent: &mut AgentTask) -> Result<(), String> {
    let state = &legacy["state"];
    let inherit_modules = agent.modules.is_empty()
        && state["modules"]
            .as_array()
            .is_some_and(|modules| !modules.is_empty());
    let inherit_requirements = agent.requirements.is_empty()
        && state["quality_policy"]["requirements"]
            .as_array()
            .is_some_and(|items| !items.is_empty());
    if inherit_modules {
        agent.modules = state["modules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|module| {
                let definition: serde_json::Map<String, Value> =
                    ["id", "title", "acceptance", "depends_on", "checks", "files"]
                        .iter()
                        .filter_map(|key| {
                            module.get(key).map(|value| ((*key).into(), value.clone()))
                        })
                        .collect();
                Value::Object(definition)
            })
            .collect();
    }
    if inherit_requirements {
        agent.requirements =
            serde_json::from_value(state["quality_policy"]["requirements"].clone())
                .map_err(|error| format!("旧任务逐条验收配置无效：{error}"))?;
    }
    if inherit_modules || inherit_requirements {
        for (index, command) in state["checks"].as_array().into_iter().flatten().enumerate() {
            let command = command.as_str().ok_or("旧任务检查命令无效")?;
            agent
                .checks
                .entry(format!("check:{}", index + 1))
                .or_insert_with(|| command.into());
        }
    }
    Ok(())
}

fn attach_row(
    row: &Value,
    legacy: &Value,
    data: &Path,
    imported: &mut BTreeMap<String, Value>,
    output: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if let Some(records) = row.get("attachments") {
        let records = records.as_array().ok_or("旧任务附件须为列表")?;
        attach(records, legacy, data, imported, output)?;
    }
    Ok(())
}

fn attach(
    records: &[Value],
    legacy: &Value,
    data: &Path,
    imported: &mut BTreeMap<String, Value>,
    output: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for record in records {
        let id = text(record, "id")?;
        let mut paths = vec![text(record, "path")?];
        if let Some(path) = record["text_path"].as_str().filter(|path| !path.is_empty()) {
            paths.push(path);
        }
        if let Some(images) = record.get("image_paths") {
            for image in images.as_array().ok_or("旧任务需求图片须为列表")? {
                paths.push(image.as_str().ok_or("旧任务需求图片路径无效")?);
            }
        }
        let mut files = Vec::new();
        for origin in paths {
            let evidence = legacy["evidence"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["origin"] == origin)
                .ok_or_else(|| format!("旧任务附件未保留，需重新导入原任务：{origin}"))?;
            let file = evidence["file"].as_str().ok_or_else(|| {
                format!(
                    "旧任务附件缺失：{origin}，{}",
                    evidence["reason"].as_str().unwrap_or("未保留文件")
                )
            })?;
            let expected = evidence["sha256"].as_str().ok_or("旧任务附件缺少摘要")?;
            let path = PathBuf::from(file);
            let archive = data
                .join("native-legacy")
                .join(
                    legacy["origin"]
                        .as_str()
                        .map(|origin| {
                            format!(
                                "legacy-{}",
                                &crate::execution_evidence::digest(origin.as_bytes())[..20]
                            )
                        })
                        .ok_or("旧任务来源无效")?,
                )
                .join("evidence");
            if path.ancestors().any(Path::is_symlink)
                || !path
                    .canonicalize()
                    .map_err(|e| e.to_string())?
                    .starts_with(archive.canonicalize().map_err(|e| e.to_string())?)
            {
                return Err("旧任务附件副本越出导入目录".into());
            }
            let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
            if size > 10 * 1024 * 1024 {
                return Err(format!("旧任务附件超过 10 MiB：{origin}"));
            }
            if crate::execution_evidence::file_hash(&path)? != expected {
                return Err(format!("旧任务附件摘要不匹配：{origin}"));
            }
            if origin == record["path"].as_str().unwrap_or("")
                && record["sha256"]
                    .as_str()
                    .is_some_and(|hash| hash != expected)
            {
                return Err(format!("旧任务附件原始摘要不匹配：{origin}"));
            }
            if size == 0 && record["text_path"] == origin {
                continue;
            }
            let name = Path::new(origin)
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("旧任务附件文件名无效")?;
            let bytes = fs::read(&path).map_err(|error| error.to_string())?;
            let extension = Path::new(name)
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ["txt", "md", "json", "csv", "log"].contains(&extension.as_str())
                && std::str::from_utf8(&bytes).is_err()
                && record["text_path"]
                    .as_str()
                    .is_some_and(|text_path| text_path != origin)
            {
                // Legacy uploads retain their UTF-8 extraction alongside the
                // original UTF-16/GB text; native input uses that saved text.
                continue;
            }
            let uploaded = crate::attachments::upload(
                data,
                &json!({"name":name,"base64":base64::engine::general_purpose::STANDARD.encode(bytes)}),
            )?;
            let native_id = uploaded["id"].as_str().ok_or("导入附件编号无效")?;
            let native_path = crate::attachments::resolve(data, native_id)?;
            if !files.contains(&native_path) {
                files.push(native_path);
            }
        }
        if let Some(previous) = imported.get(id) {
            if previous["original"] != *record {
                return Err(format!("旧任务附件编号内容冲突：{id}"));
            }
        } else {
            imported.insert(id.to_owned(), json!({"original":record,"files":files}));
        }
        for file in files {
            if !output.contains(&file) {
                output.push(file);
            }
        }
    }
    Ok(())
}
