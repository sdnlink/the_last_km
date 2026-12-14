//! Local release approval bound to an accepted artifact, destination and candidate.
use crate::{
    agent_workflow,
    execution_evidence::{digest, file_hash},
    storage::save_json,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn error_text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

const RECORD: &str = "deployment-approval.json";

struct ApprovalLock(fs::File);
impl Drop for ApprovalLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn read(run: &Path) -> Result<Value, String> {
    let record: Value = serde_json::from_slice(&fs::read(run.join(RECORD)).map_err(error_text)?)
        .map_err(error_text)?;
    if record["version"] != 1
        || !record["audit"].is_array()
        || !record["request"].is_object()
        || record["id"] != digest(&serde_json::to_vec(&record["request"]).map_err(error_text)?)
    {
        return Err("部署审批记录损坏，已保留现场".into());
    }
    Ok(record)
}

fn current_hash(path: &Path) -> Result<Option<String>, String> {
    if path.try_exists().map_err(error_text)? {
        file_hash(path).map(Some)
    } else {
        Ok(None)
    }
}

fn save(run: &Path, record: &Value) -> Result<(), String> {
    save_json(&run.join(RECORD), record).map_err(error_text)
}

fn event(record: &mut Value, action: &str, actor: &str) {
    record["audit"].as_array_mut().expect("created audit array").push(json!({"action":action,"actor":actor,"at":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()}));
}

fn validate(run: &Path, record: &Value) -> Result<(), String> {
    let state = agent_workflow::read(run)?;
    agent_workflow::project_pipeline::verify_current(&state)?;
    if record["request"]["binding"] != json!(state.binding)
        || record["request"]["deliveries"]
            != json!(state
                .deliveries
                .iter()
                .filter(|row| row["kind"] == "accepted" && row["available"] == true)
                .collect::<Vec<_>>())
    {
        return Err("部署候选或验收记录已变化，请重新发起审批".into());
    }
    let release = &record["request"]["release"];
    let source = Path::new(
        release["artifact_source"]
            .as_str()
            .ok_or("部署产物路径缺失")?,
    );
    if json!(file_hash(source)?) != release["sha256"] {
        return Err("部署产物已变化，请重新发起审批".into());
    }
    Ok(())
}

fn validate_target(run: &Path, record: &Value) -> Result<(), String> {
    let release = &record["request"]["release"];
    let destination = Path::new(release["destination"].as_str().ok_or("部署目标无效")?);
    let current = json!(current_hash(destination)?);
    if current == record["request"]["previous"] {
        return Ok(());
    }
    // Replacement may have succeeded before either journal saved its final
    // state. Only this approval's native transaction can explain that image.
    if current == release["sha256"] {
        let activation: Value =
            serde_json::from_slice(&fs::read(run.join("activation.json")).map_err(|error| {
                format!("无法读取本次部署的原生事务：{error}；请恢复审批前目标或核对原事务后再续接")
            })?)
            .map_err(|error| {
                format!("原生部署事务记录无效：{error}；已保留现场，请先核对原事务")
            })?;
        if matches!(
            activation["status"].as_str(),
            Some("prepared" | "installed")
        ) && activation["sha256"] == release["sha256"]
            && activation["destination"] == release["destination"]
            && activation["previous"]["sha256"] == record["request"]["previous"]
        {
            return Ok(());
        }
    }
    Err("部署目标在审批后发生变化，不能以续接方式接收外部修改".into())
}

/// A configured release must pass through apply; legacy activations without a
/// release request retain their existing behavior. Called under activation lock.
pub(crate) fn guard_activation(run: &Path, payload: &Value) -> Result<(), String> {
    if !run.join(RECORD).exists() {
        return Ok(());
    }
    let record = read(run)?;
    if !matches!(record["status"].as_str(), Some("deploying" | "deployed")) {
        return Err("该任务已有部署审批，请完成审批并使用 deployment-apply 执行".into());
    }
    let release = &record["request"]["release"];
    if payload["source"] != release["source"] || payload["destination"] != release["destination"] {
        return Err("激活产物或目标不属于本次部署审批".into());
    }
    validate(run, &record)?;
    validate_target(run, &record)
}

pub fn operation(run: &Path, action: &str, payload: &Value) -> Result<Value, String> {
    if action == "deployment-status" {
        return if run.join(RECORD).exists() {
            read(run)
        } else {
            Ok(json!({"status":"unconfigured"}))
        };
    }
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(run.join("deployment-approval.lock"))
        .map_err(error_text)?;
    lock.try_lock()
        .map_err(|_| "部署审批正在更新，请稍后重试")?;
    let _lock = ApprovalLock(lock);
    let _activation = if matches!(action, "deployment-request" | "deployment-decide") {
        Some(crate::native_activation::activation_lock(run)?)
    } else {
        None
    };
    if action == "deployment-request" {
        let target = payload["target"]
            .as_str()
            .filter(|text| !text.trim().is_empty() && text.len() <= 200)
            .ok_or("缺少部署目标标识，最多 200 字节")?;
        let release = crate::native_activation::preflight(run, payload)?;
        let state = agent_workflow::read(run)?;
        let checkpoint =
            crate::run_checkpoint::open_run(&state.checkpoint_directory, &state.binding)
                .map_err(error_text)?;
        if checkpoint.phase != crate::run_checkpoint::RunPhase::Done {
            return Err("部署审批须等待任务完成全部验收".into());
        }
        let destination = PathBuf::from(release["destination"].as_str().ok_or("部署目标无效")?);
        let mut request = json!({"binding":state.binding,"deliveries":state.deliveries.iter().filter(|row| row["kind"] == "accepted" && row["available"] == true).collect::<Vec<_>>(),"release":release,"target":target,"previous":current_hash(&destination)?,"generation":1});
        if run.join(RECORD).exists() {
            let previous = read(run)?;
            if ["binding", "deliveries", "release", "target"]
                .iter()
                .all(|key| previous["request"][*key] == request[*key])
                && (matches!(previous["status"].as_str(), Some("deploying" | "deployed"))
                    || previous["request"]["previous"] == request["previous"])
                && !matches!(
                    previous["status"].as_str(),
                    Some("cancelled" | "rejected" | "rolled_back")
                )
            {
                return Ok(previous);
            }
            if previous["status"] == "deploying" {
                return Err("原部署尚待恢复，请先完成原事务".into());
            }
            request["generation"] = json!(previous["request"]["generation"]
                .as_u64()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("审批版本已达上限")?);
            fs::create_dir_all(run.join("deployment-history")).map_err(error_text)?;
            save_json(
                &run.join("deployment-history").join(format!(
                    "{}.json",
                    previous["id"].as_str().ok_or("审批编号无效")?
                )),
                &previous,
            )
            .map_err(error_text)?;
        }
        let id = digest(&serde_json::to_vec(&request).map_err(error_text)?);
        let mut record =
            json!({"version":1,"id":id,"request":request,"status":"pending","audit":[]});
        event(&mut record, "requested", "local-user");
        save(run, &record)?;
        return Ok(record);
    }
    let mut record = read(run)?;
    if payload["request_id"] != record["id"] {
        return Err("部署审批编号已变化，请刷新后提交当前 request_id".into());
    }
    match action {
        "deployment-decide" => {
            let actor = payload["actor"]
                .as_str()
                .filter(|text| !text.trim().is_empty() && text.len() <= 200)
                .ok_or("缺少审批操作人标识")?;
            let status = match payload["decision"].as_str() {
                Some("approve") => "approved",
                Some("reject") => "rejected",
                Some("cancel") => "cancelled",
                _ => return Err("审批决定须为 approve、reject 或 cancel".into()),
            };
            if record["status"] == status {
                return Ok(record);
            }
            if record["status"] != "pending"
                && !(record["status"] == "approved" && status == "cancelled")
            {
                return Err("当前审批阶段不接受此决定，请保留原部署记录".into());
            }
            if status == "approved" {
                validate(run, &record)?;
            }
            record["status"] = json!(status);
            event(&mut record, status, actor);
        }
        "deployment-apply" => {
            if !matches!(
                record["status"].as_str(),
                Some("approved" | "deploying" | "deployed")
            ) {
                return Err("部署尚未获得当前候选的审批".into());
            }
            validate(run, &record)?;
            let release = record["request"]["release"].clone();
            if record["status"] == "approved" {
                let destination =
                    PathBuf::from(release["destination"].as_str().ok_or("部署目标无效")?);
                if json!(current_hash(&destination)?) != record["request"]["previous"] {
                    return Err("部署目标在审批后发生变化，请重新发起审批".into());
                }
                record["status"] = json!("deploying");
                event(&mut record, "deploying", "local-user");
                save(run, &record)?;
            }
            let installed = crate::native_activation::activate_expected(
                run,
                &release,
                release["sha256"].as_str(),
            )?;
            if installed["previous"]["sha256"] != record["request"]["previous"] {
                return Err("原生激活备份不属于本次审批的原目标，请先恢复原事务再重新审批".into());
            }
            if record["status"] != "deployed" {
                event(&mut record, "deployed", "local-user");
            }
            record["status"] = json!("deployed");
            record["activation"] = installed;
        }
        "deployment-rollback" => {
            if !matches!(
                record["status"].as_str(),
                Some("deployed" | "deploying" | "rolled_back")
            ) {
                return Err("当前审批没有可回滚的部署".into());
            }
            record["activation"] = crate::native_activation::rollback(run)?;
            if record["status"] != "rolled_back" {
                event(&mut record, "rolled_back", "local-user");
            }
            record["status"] = json!("rolled_back");
        }
        _ => return Err("未知部署审批操作".into()),
    }
    save(run, &record)?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_release_reconciles_only_its_approved_preimage_and_native_transaction() {
        let run = std::env::temp_dir().join(format!("approval-target-{}", std::process::id()));
        fs::create_dir_all(&run).unwrap();
        let destination = run.join("program");
        fs::write(&destination, "before").unwrap();
        let before = file_hash(&destination).unwrap();
        let after = digest(b"after");
        let record = json!({"request":{"previous":before,"release":{"destination":destination,"sha256":after}}});
        validate_target(&run, &record).unwrap();
        fs::write(&destination, "external edit").unwrap();
        assert!(validate_target(&run, &record)
            .unwrap_err()
            .contains("外部修改"));
        fs::write(&destination, "after").unwrap();
        assert!(
            validate_target(&run, &record).is_err(),
            "相同制品也须有本次原生事务"
        );
        let mut activation = json!({"status":"prepared","destination":destination,"sha256":after,"previous":{"sha256":before}});
        save_json(&run.join("activation.json"), &activation).unwrap();
        validate_target(&run, &record).unwrap();
        activation["previous"]["sha256"] = json!("another transaction");
        save_json(&run.join("activation.json"), &activation).unwrap();
        assert!(validate_target(&run, &record).is_err());
        fs::write(run.join("activation.json"), "invalid").unwrap();
        assert!(validate_target(&run, &record)
            .unwrap_err()
            .contains("事务记录无效"));
        let mut empty = record;
        empty["request"]["previous"] = Value::Null;
        fs::remove_file(&destination).unwrap();
        validate_target(&run, &empty).unwrap();
        fs::remove_dir_all(run).unwrap();
    }

    #[test]
    fn approval_errors_keep_the_saved_request_and_release_the_lock() {
        let run = std::env::temp_dir().join(format!("approval-errors-{}", std::process::id()));
        fs::create_dir_all(&run).unwrap();
        assert_eq!(
            operation(&run, "deployment-status", &json!({})).unwrap()["status"],
            "unconfigured"
        );
        assert!(operation(&run, "deployment-request", &json!({})).is_err());
        let request = json!({"release":{"source":"/tmp/unused-source","destination":"/tmp/unused-destination"}});
        let id = digest(&serde_json::to_vec(&request).unwrap());
        let record = json!({"version":1,"id":id,"request":request,"status":"pending","audit":[]});
        save(&run, &record).unwrap();
        let initial = fs::read(run.join(RECORD)).unwrap();
        for payload in [
            json!({"request_id":"stale"}),
            json!({"request_id":id,"actor":"user","decision":"invalid"}),
            json!({"request_id":id,"decision":"approve"}),
        ] {
            assert!(operation(&run, "deployment-decide", &payload).is_err());
            assert_eq!(fs::read(run.join(RECORD)).unwrap(), initial);
        }
        let held = fs::OpenOptions::new()
            .write(true)
            .open(run.join("deployment-approval.lock"))
            .unwrap();
        held.lock().unwrap();
        assert!(operation(&run, "deployment-decide", &json!({}))
            .unwrap_err()
            .contains("正在更新"));
        held.unlock().unwrap();
        let payload = json!({"request_id":id,"actor":"user","decision":"reject"});
        let rejected = operation(&run, "deployment-decide", &payload).unwrap();
        assert_eq!(
            operation(&run, "deployment-decide", &payload).unwrap(),
            rejected
        );
        assert!(operation(
            &run,
            "deployment-decide",
            &json!({"request_id":id,"actor":"user","decision":"approve"})
        )
        .is_err());
        assert!(operation(&run, "unknown", &json!({"request_id":id})).is_err());
        assert!(operation(&run, "deployment-rollback", &json!({"request_id":id})).is_err());
        assert!(guard_activation(&run, &json!({})).is_err());
        let mut deploying = rejected;
        deploying["status"] = json!("deploying");
        save(&run, &deploying).unwrap();
        assert!(guard_activation(
            &run,
            &json!({"source":"different","destination":"different"})
        )
        .unwrap_err()
        .contains("不属于"));
        fs::write(run.join(RECORD), "invalid").unwrap();
        assert!(operation(&run, "deployment-status", &json!({})).is_err());
        let mut corrupted = record;
        corrupted["id"] = json!("corrupted");
        save(&run, &corrupted).unwrap();
        assert!(read(&run).unwrap_err().contains("损坏"));
        assert_eq!(current_hash(&run.join("missing")).unwrap(), None);
        assert!(current_hash(&run).is_err());
        fs::remove_dir_all(run).unwrap();
    }
}
