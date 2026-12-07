//! A planned application restart pauses AI work and retains explicit user control.
use super::*;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Handoff {
    version: u32,
    tasks: Vec<String>,
}
const HANDOFF: &str = "native-restart.json";
impl Session {
    pub fn prepare_restart(&self) -> Result<(), String> {
        self.0.closing.store(true, Ordering::Release);
        let directory = self
            .0
            .directory
            .as_ref()
            .ok_or("重启交接需要持久化任务目录")?;
        let tasks = {
            let state = self.0.state.lock().unwrap();
            let tasks = if directory.join(HANDOFF).exists() {
                let saved: Handoff =
                    serde_json::from_slice(&fs::read(directory.join(HANDOFF)).map_err(message)?)
                        .map_err(message)?;
                if saved.version != 1 {
                    return Err("重启交接版本无效".into());
                }
                saved.tasks
            } else {
                state
                    .records
                    .iter()
                    .filter(|row| {
                        row.agent.is_some()
                            && state.running.contains_key(&row.task.id)
                            && !matches!(row.task.status, RunStatus::Pausing | RunStatus::Stopping)
                    })
                    .map(|row| row.task.id.clone())
                    .collect::<Vec<_>>()
            };
            save_json(
                &directory.join(HANDOFF),
                &Handoff {
                    version: 1,
                    tasks: tasks.clone(),
                },
            )
            .map_err(message)?;
            for (id, control) in &state.running {
                if tasks.contains(id) {
                    control.store(1, Ordering::Release);
                } else if state
                    .records
                    .iter()
                    .find(|row| row.task.id == *id)
                    .is_none_or(|row| row.agent.is_none())
                {
                    Self::request_control(directory, id, "stop")?;
                    control.store(2, Ordering::Release);
                }
            }
            tasks
        };
        self.0.installations.stop();
        self.0.browsers.lock().unwrap().clear();
        self.0.previews.lock().unwrap().clear();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !self.0.state.lock().unwrap().running.is_empty() || self.0.installations.active() > 0
        {
            if std::time::Instant::now() >= until {
                return Err("重启前任务尚未完成检查点保存，已保留原程序和交接记录".into());
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        let mut state = self.0.state.lock().unwrap();
        apply(directory, &mut state.records, &tasks)?;
        for record in &state.records {
            self.persist(record)?;
        }
        Ok(())
    }
}
fn apply(directory: &Path, records: &mut [Record], tasks: &[String]) -> Result<(), String> {
    for id in tasks {
        let Some(row) = records
            .iter_mut()
            .find(|row| row.task.id == *id && row.agent.is_some())
        else {
            continue;
        };
        let control = crate::control::read_control(
            directory.join("native-control").join(format!("{id}.json")),
        )
        .map_err(message)?;
        if matches!(
            control,
            Some(crate::control::ControlAction::Pause | crate::control::ControlAction::Stop)
        ) {
            continue;
        }
        if !matches!(row.task.status, RunStatus::Paused | RunStatus::Interrupted) {
            continue;
        }
        row.task.status = RunStatus::Interrupted;
        for module in &mut row.task.modules {
            if !matches!(
                module.status,
                ModuleStatus::Succeeded | ModuleStatus::Failed | ModuleStatus::Stopped
            ) {
                module.status = ModuleStatus::Interrupted;
                row.details.insert(
                    module.id.clone(),
                    "程序重启交接已保存；沿原候选与累计预算继续".into(),
                );
            }
        }
    }
    Ok(())
}
pub(super) fn recover(directory: &Path, records: &mut [Record]) -> Result<bool, String> {
    let path = directory.join(HANDOFF);
    if !path.exists() {
        return Ok(false);
    }
    let saved: Handoff =
        serde_json::from_slice(&fs::read(&path).map_err(message)?).map_err(message)?;
    if saved.version != 1 {
        return Err("重启交接记录版本无效，保留现场".into());
    }
    for id in &saved.tasks {
        validate_id(id)?;
    }
    apply(directory, records, &saved.tasks)?;
    Ok(true)
}
pub(super) fn complete(directory: &Path) -> Result<(), String> {
    fs::remove_file(directory.join(HANDOFF)).map_err(message)
}
