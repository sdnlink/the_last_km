//! Durable user inputs have one writer separate from the active role's workflow journal.
use super::*;
use std::fs::{File, OpenOptions};
use std::io::BufReader;

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Inbox {
    next_id: u64,
    messages: Vec<Input>,
    reviewed: BTreeMap<String, Input>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    id: u64,
    action: String,
    text: String,
    created_at: u64,
    attachments: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review: Option<Value>,
}
fn lock(directory: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("input-inbox.lock"))
        .map_err(err)?;
    file.lock().map_err(err)?;
    Ok(file)
}
fn read_inbox(directory: &Path) -> Result<Inbox, String> {
    let path = directory.join("input-inbox.json");
    if !path.exists() {
        return Ok(Inbox::default());
    }
    if fs::metadata(&path).map_err(err)?.len() > 32 * 1024 * 1024 {
        return Err("待处理需求记录超过 32 MiB，已保留原始内容".into());
    }
    let inbox: Inbox = serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)?;
    if inbox.messages.len() > 200
        || inbox.messages.windows(2).any(|p| p[0].id >= p[1].id)
        || inbox.messages.iter().any(|m| {
            m.id == 0
                || m.id > inbox.next_id
                || !["directions", "queue"].contains(&m.action.as_str())
        })
    {
        return Err("待处理需求记录无效，已保留原始内容".into());
    }
    Ok(inbox)
}
pub fn pending_inputs(directory: &Path) -> Result<Value, String> {
    let state = read(directory)?;
    Ok(json!(read_inbox(directory)?
        .messages
        .into_iter()
        .filter(|m| m.id > state.last_input_id)
        .collect::<Vec<_>>()))
}
pub(crate) fn apply_saved_inputs(directory: &Path) -> Result<bool, String> {
    recover_input_update(directory)?;
    let mut state = read(directory)?;
    apply(directory, &mut state)
}

// AM-CONTRACT FIO-02: A completed check phase still owns its input until its manifest is saved.
pub(crate) fn final_delivery_pending(directory: &Path, state: &WorkflowState, checkpoint: &RunCheckpoint) -> Result<bool, String> {
    if checkpoint.phase != RunPhase::Done {
        return Ok(false);
    }
    let path = directory.join("delivery-manifest.json");
    match fs::symlink_metadata(&path) {
        Ok(info) => {
            if !info.is_file() {
                return Ok(true);
            }
            #[derive(Deserialize)]
            struct ManifestBinding {
                binding: RunBinding,
            }
            history::safe_path(&path)?;
            let current = File::open(path).ok()
                .and_then(|file| serde_json::from_reader::<_, ManifestBinding>(BufReader::new(file)).ok())
                .is_some_and(|manifest| manifest.binding == state.binding);
            Ok(!current)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) fn final_delivery_pending_for_run(directory: &Path) -> Result<bool, String> {
    let state = read(directory)?;
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    final_delivery_pending(directory, &state, &checkpoint)
}

/// Save input without touching a role's binding, candidate or captured report.
pub fn submit_input(directory: &Path, action: &str, payload: &Value) -> Result<Value, String> {
    if !["directions", "queue"].contains(&action) {
        return Err("未知需求操作".into());
    }
    let _lock = lock(directory)?;
    let state = read(directory)?;
    let mut inbox = read_inbox(directory)?;
    let key = payload["review_key"].as_str();
    if let Some(previous) = key.and_then(|key| inbox.reviewed.get(key)) {
        return Ok(json!({"saved":true,"status":"pending","input":previous,"duplicate":true}));
    }
    if key.is_some() && inbox.reviewed.len() >= 200 {
        return Err("需求分析记录已达 200 项上限".into());
    }
    inbox.messages.retain(|m| m.id > state.last_input_id);
    let paths: Vec<PathBuf> = serde_json::from_value(
        payload
            .get("attachment_paths")
            .cloned()
            .unwrap_or_else(|| json!([])),
    )
    .map_err(|_| "附件路径无效")?;
    let text = payload
        .get("text")
        .map(|value| value.as_str().ok_or("需求文字须为文本"))
        .transpose()?
        .unwrap_or("");
    if text.len() > 128 * 1024 || (text.trim().is_empty() && paths.is_empty()) {
        return Err("请填写需求或添加附件，文字不能超过 128 KiB".into());
    }
    if inbox.messages.len() >= 200 {
        return Err("待处理需求最多 200 项".into());
    }
    let reserved = state.config.attachments.len()
        + state
            .requirement_queue
            .iter()
            .filter_map(|r| r["attachments"].as_array())
            .map(Vec::len)
            .sum::<usize>()
        + inbox
            .messages
            .iter()
            .map(|m| m.attachments.len())
            .sum::<usize>();
    if reserved + paths.len() > 20 {
        return Err("任务累计附件超过 20 个".into());
    }
    if action == "queue"
        && state.requirement_queue.len()
            + inbox
                .messages
                .iter()
                .filter(|m| m.action == "queue")
                .count()
            >= 200
    {
        return Err("后续需求最多 200 项".into());
    }
    let id = inbox
        .next_id
        .max(state.last_input_id)
        .checked_add(1)
        .ok_or("需求编号已达到上限")?;
    let mut copied = Vec::new();
    let saved = (|| -> Result<Value, String> {
        for (index, path) in paths.iter().enumerate() {
            let meta = fs::symlink_metadata(path).map_err(err)?;
            if !meta.is_file() || meta.len() > 10 * 1024 * 1024 {
                return Err("附件须为不超过 10 MiB 的普通文件".into());
            }
            let target = directory.join("inputs").join(format!(
                "inbox-{id}-{index}.{}",
                path.extension()
                    .and_then(|s| s.to_str())
                    .ok_or("附件扩展名无效")?
            ));
            copied.push(target.clone());
            fs::copy(path, &target).map_err(err)?;
            File::open(&target)
                .and_then(|f| f.sync_all())
                .map_err(err)?;
        }
        let message = Input {
            id,
            action: action.into(),
            text: if text.trim().is_empty() {
                "根据新增附件补充需求".into()
            } else {
                text.into()
            },
            created_at: now(),
            attachments: copied.clone(),
            review: payload.get("review").cloned(),
        };
        inbox.next_id = id;
        inbox.messages.push(message.clone());
        if let Some(key) = key {
            inbox.reviewed.insert(key.into(), message.clone());
        }
        save_json(&directory.join("input-inbox.json"), &inbox).map_err(err)?;
        Ok(json!({"saved":true,"status":"pending","input":message}))
    })();
    if saved.is_err() {
        for path in copied {
            let _ = fs::remove_file(path);
        }
    }
    saved
}
/// Called only by the workflow owner after it has routed any captured report.
pub(super) fn apply(directory: &Path, state: &mut WorkflowState) -> Result<bool, String> {
    // Earlier versions left this rejected decision pending, so every
    // resume replayed it and stopped before applying the new requirements.
    if state.pending.is_some()
        && state.pending_phase == Some(RunPhase::Recover)
        && state.last_error == REPEATED_RECOVERY
    {
        state.invalid_report = state.pending.take();
        state.pending_phase = None;
        persist(directory, state)?;
    }
    let _lock = lock(directory)?;
    let mut inbox = read_inbox(directory)?;
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    if !inbox.messages.is_empty() && final_delivery_pending(directory, state, &checkpoint)? {
        return Ok(false);
    }
    if state.pending.is_some() {
        let operator_revision = state.config.managed_plan
            && plan_approval::status(state, &checkpoint, false)["status"] == "module_pending"
            && inbox.messages.iter().any(|message| message.id > state.last_input_id && message.action == "directions");
        if !operator_revision {
            return Ok(false);
        }
        // Signoff had not happened. Keep the captured review and draft
        // signoff in the old revision and route the operator's new input.
    }
    let original_len = inbox.messages.len();
    let mut changed = false;
    let mut revised = false;
    for message in inbox
        .messages
        .iter()
        .filter(|m| m.id > state.last_input_id)
        .cloned()
        .collect::<Vec<_>>()
    {
        if message.action == "queue" {
            state.requirement_queue.push(json!({"input_id":message.id,"text":message.text,"attachments":message.attachments,"created_at":message.created_at,"review":message.review}));
        } else {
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
            state.config.requirement.push_str(&format!(
                "\n\n[追加要求 {} #{}]\n{}",
                message.created_at, message.id, message.text
            ));
            state.config.attachments.extend(message.attachments.clone());
            checkpoint.receipts.insert(format!("/input/inbox-{}",message.id),json!({"text":message.text,"at":message.created_at,"attachments":message.attachments,"previous_binding":state.binding}));
            revised = true;
        }
        state.last_input_id = message.id;
        changed = true;
    }
    if revised {
        update_input(directory, state, &mut checkpoint)?;
    } else if changed {
        persist(directory, state)?;
    }
    inbox.messages.retain(|m| m.id > state.last_input_id);
    if changed || original_len != inbox.messages.len() {
        save_json(&directory.join("input-inbox.json"), &inbox).map_err(err)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_workflow::project_pipeline::edge_tests::Project;

    #[test]
    fn input_handoff_requires_a_regular_manifest_for_the_exact_done_binding() {
        let project = Project::new();
        let state = project.state();
        let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
            "binding":state.binding,"phase":"plan","tasks":[],"accepted":[],
            "budget":{"authorized":{},"used":{}},"receipts":{}
        })).unwrap();
        let path = project.0.join("delivery-manifest.json");
        assert!(!final_delivery_pending(&project.0, &state, &checkpoint).unwrap());
        checkpoint.phase = RunPhase::Done;
        assert!(final_delivery_pending(&project.0, &state, &checkpoint).unwrap());
        fs::create_dir(&path).unwrap();
        assert!(final_delivery_pending(&project.0, &state, &checkpoint).unwrap());
        fs::remove_dir(&path).unwrap();
        fs::write(&path, "invalid manifest").unwrap();
        assert!(final_delivery_pending(&project.0, &state, &checkpoint).unwrap());
        let mut old = state.binding.clone();
        old.input_revision = "older".into();
        save_json(&path, &json!({"binding":old})).unwrap();
        assert!(final_delivery_pending(&project.0, &state, &checkpoint).unwrap());
        save_json(&path, &json!({"binding":state.binding})).unwrap();
        assert!(!final_delivery_pending(&project.0, &state, &checkpoint).unwrap());
    }
}
