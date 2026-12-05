//! Reversible task removal. Only the task record moves; delivery evidence stays in place.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ArchiveMetadata {
    action: String,
    at: u64,
    #[serde(default)]
    restored_at: Option<u64>,
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn record(directory: &Path, id: &str) -> Result<Record, String> {
    validate_id(id)?;
    let path = directory.join("native-archive").join(format!("{id}.json"));
    let meta = fs::symlink_metadata(&path).map_err(message)?;
    if !meta.is_file() || meta.len() > 16 * 1024 * 1024 {
        return Err("归档记录不是有效普通文件或超过 16 MiB".into());
    }
    let record: Record =
        serde_json::from_reader(File::open(path).map_err(message)?).map_err(message)?;
    if record.version != 1 || record.task.id != id {
        return Err("归档版本或任务编号不一致".into());
    }
    for module in &record.task.modules {
        validate_id(&module.id)?;
    }
    for command in &record.commands {
        validate_command(&record, command)?;
    }
    Ok(record)
}
fn view(record: &Record) -> Value {
    json!({"id":record.task.id,"name":record.task.name,"status":record.task.status,"kind":if record.legacy{"legacy"}else if record.agent.is_some(){"agent"}else{"command"},"archive":record.archive,"evidence_retained":true})
}
impl Session {
    pub(super) fn archive_task(
        &self,
        state: &mut SessionState,
        index: usize,
        action: &str,
    ) -> Result<Value, String> {
        let directory = self.0.directory.as_ref().ok_or("归档需要持久化数据目录")?;
        let record = &state.records[index];
        if state.running.contains_key(&record.task.id) {
            return Err("请先暂停或停止任务，再归档或移除".into());
        }
        let root = directory.join("native-archive");
        fs::create_dir_all(&root).map_err(message)?;
        let destination = root.join(format!("{}.json", record.task.id));
        if destination.exists() {
            return Err("归档编号已存在，保留当前任务".into());
        }
        // Preserve the user's control state across archive/restore and never let a stale
        // continue request revive a restored task.
        Self::request_control(directory, &record.task.id, "pause")?;
        self.0.previews.lock().unwrap().remove(&record.task.id);
        let mut archived = record.clone();
        archived.archive = Some(ArchiveMetadata {
            action: action.into(),
            at: now(),
            restored_at: None,
        });
        self.persist(&archived)?;
        fs::rename(
            directory
                .join("native-tasks")
                .join(format!("{}.json", record.task.id)),
            destination,
        )
        .map_err(message)?;
        state.records.remove(index);
        Ok(
            json!({"archived":true,"removed":action=="delete","evidence_retained":true,"at":archived.archive.as_ref().unwrap().at}),
        )
    }
    pub(super) fn archive_operation(&self, action: &str, payload: &Value) -> Result<Value, String> {
        let directory = self.0.directory.as_ref().ok_or("归档需要持久化数据目录")?;
        let mut state = self.0.state.lock().unwrap();
        if action == "archives" {
            let offset = payload["offset"].as_u64().unwrap_or(0).min(1_000_000) as usize;
            let limit = payload["limit"].as_u64().unwrap_or(100).clamp(1, 200) as usize;
            let mut ids = Vec::new();
            let root = directory.join("native-archive");
            if root.is_dir() {
                for entry in fs::read_dir(root).map_err(message)? {
                    let path = entry.map_err(message)?.path();
                    if path.extension().is_some_and(|s| s == "json") {
                        if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
                            ids.push(id.to_owned());
                        }
                    }
                }
            }
            ids.sort();
            let total = ids.len();
            let rows: Vec<_> = ids
                .into_iter()
                .skip(offset)
                .take(limit)
                .map(|id| match record(directory, &id) {
                    Ok(record) => view(&record),
                    Err(error) => json!({"id":id,"error":error}),
                })
                .collect();
            return Ok(
                json!({"tasks":rows,"total":total,"offset":offset,"next_offset":if offset+rows.len()<total{Some(offset+rows.len())}else{None}}),
            );
        }
        let id = payload["task_id"].as_str().ok_or("缺少归档任务编号")?;
        let mut record = record(directory, id)?;
        match action {
            "restore-task" => {
                let destination = directory.join("native-tasks").join(format!("{id}.json"));
                if state.records.iter().any(|r| r.task.id == id) || destination.exists() {
                    return Err("任务编号已被使用，不能覆盖现有任务".into());
                }
                let controls = directory.join("native-control");
                fs::create_dir_all(&controls).map_err(message)?;
                save_json(
                    &controls.join(format!("{id}.json")),
                    &json!({"action":"pause"}),
                )
                .map_err(message)?;
                if record.task.status != RunStatus::Succeeded {
                    record.task.status = RunStatus::Paused;
                }
                for module in &mut record.task.modules {
                    if matches!(
                        module.status,
                        ModuleStatus::Running | ModuleStatus::Pausing | ModuleStatus::Stopping
                    ) {
                        module.status = ModuleStatus::Interrupted;
                    }
                }
                if let Some(metadata) = &mut record.archive {
                    metadata.restored_at = Some(now());
                }
                let source = directory.join("native-archive").join(format!("{id}.json"));
                save_json(&source, &record).map_err(message)?;
                fs::rename(source, destination).map_err(message)?;
                let value = view(&record);
                state.records.push(record);
                Ok(value)
            }
            "archive-detail" => {
                let mut result = json!({"task":record.task,"archive":record.archive,"details":record.details,"attempts":record.attempts,"evidence_retained":true});
                if record.agent.is_some() {
                    match crate::agent_workflow::manage(
                        &directory.join("native-runs").join(id),
                        "detail",
                        &json!({}),
                    ) {
                        Ok(detail) => result["workflow_detail"] = detail,
                        Err(error) => result["workflow_error"] = json!(error),
                    }
                } else if record.legacy {
                    match crate::legacy_import::read(directory, id) {
                        Ok(detail) => result["legacy_detail"] = detail,
                        Err(error) => result["workflow_error"] = json!(error),
                    }
                }
                Ok(result)
            }
            "archive-log" => {
                let module = payload["module_id"].as_str().ok_or("缺少模块编号")?;
                let attempt = payload["attempt"].as_u64().ok_or("缺少日志尝试编号")?;
                let stream = payload["stream"].as_str().ok_or("缺少日志流名称")?;
                let path = log_location(directory, &record, module, attempt, stream)?;
                let mut file = File::open(path).map_err(message)?;
                let total = file.metadata().map_err(message)?.len();
                let offset = payload["offset"].as_u64().unwrap_or(0);
                if offset > total {
                    return Err("读取位置超出日志长度".into());
                }
                file.seek(SeekFrom::Start(offset)).map_err(message)?;
                let mut bytes = Vec::new();
                (&mut file)
                    .take(
                        payload["limit"]
                            .as_u64()
                            .unwrap_or(65536)
                            .clamp(1, 1024 * 1024),
                    )
                    .read_to_end(&mut bytes)
                    .map_err(message)?;
                Ok(
                    json!({"bytes":bytes,"offset":offset,"next_offset":offset+bytes.len() as u64,"total_bytes":total,"eof":offset+bytes.len() as u64>=total}),
                )
            }
            _ => Err("未知归档操作".into()),
        }
    }
}
