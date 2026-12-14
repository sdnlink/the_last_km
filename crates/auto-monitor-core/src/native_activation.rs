//! Explicit activation of an independently accepted native artifact, with rollback.
use crate::{
    execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts},
    execution_evidence::file_hash,
    storage::save_json,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) fn preflight(run: &Path, payload: &Value) -> Result<Value, String> {
    let state = crate::agent_workflow::read(run)?;
    crate::agent_workflow::project_pipeline::verify_current(&state)?;
    let requested_source = PathBuf::from(payload["source"].as_str().ok_or("缺少已验收程序路径")?);
    let destination = PathBuf::from(payload["destination"].as_str().ok_or("缺少激活目标路径")?);
    validate_path(&requested_source)?;
    validate_path(&destination)?;
    let archives = crate::artifact_archive::read(run)?;
    let source = if requested_source.is_file() {
        requested_source.clone()
    } else {
        state
            .execution_receipts
            .iter()
            .rev()
            .find_map(|receipt| {
                receipt
                    .artifacts
                    .get(requested_source.to_string_lossy().as_ref())
                    .and_then(|hash| {
                        crate::artifact_archive::resolve(run, &archives, &requested_source, hash)
                    })
            })
            .ok_or("已验收程序不存在，也没有对应的封存副本")?
    };
    let hash = file_hash(&source)?;
    let accepted = state
        .deliveries
        .iter()
        .filter(|row| row["kind"] == "accepted" && row["available"] == true)
        .filter_map(|row| {
            row["tree"]
                .as_str()
                .map(|tree| (tree, row["repository"].as_str().unwrap_or("main")))
        })
        .any(|(tree, repository)| {
            state.execution_receipts.iter().any(|receipt| {
                receipt.repository_id == repository
                    && receipt.source_tree == tree
                    && (receipt.artifacts.get(source.to_string_lossy().as_ref()) == Some(&hash)
                        || archives.iter().any(|entry| {
                            entry.repository == repository
                                && entry.path == source
                                && entry.sha256 == hash
                                && crate::artifact_archive::valid_entry(run, entry)
                                && receipt
                                    .artifacts
                                    .get(entry.original.to_string_lossy().as_ref())
                                    == Some(&hash)
                        }))
            })
        });
    if !accepted {
        return Err("程序未绑定到已接收候选的原始产物，不能激活".into());
    }
    use std::io::Read;
    let mut header = [0; 4];
    fs::File::open(&source)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|e| e.to_string())?;
    if !(header.starts_with(b"\x7fELF")
        || header.starts_with(b"MZ")
        || header.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
        || header.starts_with(&[0xca, 0xfe, 0xba, 0xbe]))
    {
        return Err("激活产物必须是原生可执行文件，不能是 Python 或 shell 启动脚本".into());
    }
    let request = ExecutionRequest {
        program: source.clone(),
        args: vec!["--help".into()],
        cwd: source.parent().unwrap().into(),
        environment: vec![],
    };
    let stop = || false;
    let check = run_with_limits(
        &request,
        ExecutionTimeouts {
            turn_timeout: Duration::from_secs(15),
            idle_timeout: Duration::from_secs(10),
        }
        .with_stop_request(&stop)
        .with_output_limit(65536),
        |_| {},
    )
    .map_err(|e| e.to_string())?;
    if !check.status.success() || check.interruption.is_some() {
        return Err("原生程序在当前系统启动失败，尚未激活；请核对 glibc 和运行库".into());
    }
    Ok(
        json!({"source":requested_source,"artifact_source":source,"destination":destination,"sha256":hash}),
    )
}

pub fn activate(run: &Path, payload: &Value) -> Result<Value, String> {
    activate_expected(run, payload, None)
}
pub(crate) fn activate_expected(
    run: &Path,
    payload: &Value,
    expected: Option<&str>,
) -> Result<Value, String> {
    let _lock = activation_lock(run)?;
    crate::deployment_approval::guard_activation(run, payload)?;
    let mut record = preflight(run, payload)?;
    let source = PathBuf::from(record["artifact_source"].as_str().unwrap());
    let destination = PathBuf::from(record["destination"].as_str().unwrap());
    let hash = record["sha256"].as_str().unwrap().to_owned();
    if expected.is_some_and(|expected| expected != hash) {
        return Err("升级产物在派发后发生变化，尚未替换程序".into());
    }
    let activation_path = run.join("activation.json");
    if activation_path.is_file() {
        let mut prior = read_record(run)?;
        if prior["status"] != "rolled_back" {
            if prior["sha256"] != hash || prior["destination"] != record["destination"] {
                return Err("另一次激活尚未回滚，已保留激活记录和备份".into());
            }
            if current_hash(&destination)? == Some(hash.clone()) {
                prior["status"] = json!("installed");
                save_json(&activation_path, &prior).map_err(|e| e.to_string())?;
                return Ok(prior);
            }
            if prior["status"] != "prepared" || !matches_previous(&destination, &prior)? {
                return Err("目标程序在激活期间发生变化，已保留现场".into());
            }
            // Keep the original backup after interruption; never back up the candidate as the old version.
            record = prior;
        }
    }
    if record["status"] != "prepared" {
        let backup = run.join("activation-backup");
        fs::create_dir_all(&backup).map_err(|e| e.to_string())?;
        let previous = if destination.exists() {
            let original = file_hash(&destination)?;
            let path = backup.join(&original);
            if !path.exists() {
                fs::copy(&destination, &path).map_err(|e| e.to_string())?;
                fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .and_then(|file| file.sync_all())
                    .map_err(|e| e.to_string())?;
            }
            if file_hash(&path)? != original {
                return Err("原程序备份损坏，尚未替换目标".into());
            }
            Some(json!({"path":path,"sha256":original}))
        } else {
            None
        };
        record["previous"] = json!(previous);
        record["status"] = json!("prepared");
        save_json(&activation_path, &record).map_err(|e| e.to_string())?;
    }
    if !matches_previous(&destination, &record)? || file_hash(&source)? != hash {
        return Err("激活前程序或目标发生变化，已保留原程序".into());
    }
    replace(&source, &destination)?;
    record["status"] = json!("installed");
    save_json(&run.join("activation.json"), &record).map_err(|e| e.to_string())?;
    Ok(record)
}
pub fn rollback(run: &Path) -> Result<Value, String> {
    let _lock = activation_lock(run)?;
    let path = run.join("activation.json");
    let mut record = read_record(run)?;
    let destination = PathBuf::from(record["destination"].as_str().ok_or("激活记录缺少目标")?);
    validate_path(&destination)?;
    // Reconcile replacement-before-journal interruptions without replacing the old program twice.
    if matches_previous(&destination, &record)? {
        record["status"] = json!("rolled_back");
        save_json(&path, &record).map_err(|e| e.to_string())?;
        return Ok(record);
    }
    if record["status"] == "rolled_back"
        || current_hash(&destination)?.as_deref() != record["sha256"].as_str()
    {
        return Err("目标程序在激活后又有变化，回滚已保留现场".into());
    }
    record["status"] = json!("rolling_back");
    save_json(&path, &record).map_err(|e| e.to_string())?;
    if record["previous"].is_null() {
        fs::remove_file(&destination).map_err(|e| e.to_string())?;
    } else {
        let backup = PathBuf::from(record["previous"]["path"].as_str().ok_or("回滚备份缺失")?);
        validate_path(&backup)?;
        if backup.parent() != Some(run.join("activation-backup").as_path())
            || file_hash(&backup)?
                != record["previous"]["sha256"]
                    .as_str()
                    .ok_or("回滚备份哈希缺失")?
        {
            return Err("回滚备份已变化".into());
        }
        replace(&backup, &destination)?;
    }
    record["status"] = json!("rolled_back");
    save_json(&path, &record).map_err(|e| e.to_string())?;
    Ok(record)
}
pub(crate) struct ActivationLock(fs::File);
impl Drop for ActivationLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
pub(crate) fn activation_lock(run: &Path) -> Result<ActivationLock, String> {
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(run.join("activation.lock"))
        .map_err(|e| e.to_string())?;
    file.try_lock()
        .map_err(|_| "该任务正在激活或回滚程序".to_owned())?;
    Ok(ActivationLock(file))
}
fn read_record(run: &Path) -> Result<Value, String> {
    serde_json::from_slice(&fs::read(run.join("activation.json")).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
fn current_hash(path: &Path) -> Result<Option<String>, String> {
    if path.try_exists().map_err(|e| e.to_string())? {
        file_hash(path).map(Some)
    } else {
        Ok(None)
    }
}
fn matches_previous(destination: &Path, record: &Value) -> Result<bool, String> {
    if record["previous"].is_null() {
        Ok(current_hash(destination)?.is_none())
    } else {
        Ok(current_hash(destination)?.as_deref()
            == Some(
                record["previous"]["sha256"]
                    .as_str()
                    .ok_or("回滚备份哈希缺失")?,
            ))
    }
}
fn validate_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        || path.ancestors().any(Path::is_symlink)
    {
        return Err("激活路径须为不含符号链接的绝对路径".into());
    }
    Ok(())
}
fn replace(source: &Path, destination: &Path) -> Result<(), String> {
    let parent = destination.parent().ok_or("激活目录无效")?;
    if !parent.is_dir() {
        return Err("激活目录不存在".into());
    }
    let temporary = parent.join(format!(".auto-monitor-activate-{}", std::process::id()));
    use std::io::{Read, Write};
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        let mut input = fs::File::open(source).map_err(|e| e.to_string())?;
        let mut buffer = [0; 65536];
        loop {
            let count = input.read(&mut buffer).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            out.write_all(&buffer[..count]).map_err(|e| e.to_string())?;
        }
        out.sync_all().map_err(|e| e.to_string())?;
        fs::set_permissions(
            &temporary,
            fs::metadata(source)
                .map_err(|e| e.to_string())?
                .permissions(),
        )
        .map_err(|e| e.to_string())?;
        drop(out);
        crate::storage::replace_run_file(&temporary, destination).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> (Fixture, PathBuf, Value) {
        let root = std::env::temp_dir().join(format!(
            "native-activation-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("activation-backup")).unwrap();
        let root = root.canonicalize().unwrap();
        let destination = root.join("installed");
        let backup = root.join("activation-backup/old");
        fs::write(&destination, "candidate").unwrap();
        fs::write(&backup, "original").unwrap();
        let record = json!({"status":"installed","destination":destination,"sha256":file_hash(&destination).unwrap(),"previous":{"path":backup,"sha256":file_hash(&backup).unwrap()}});
        save_json(&root.join("activation.json"), &record).unwrap();
        (Fixture(root), destination, record)
    }
    #[test]
    fn completed_operation_unlocks_even_with_an_inherited_file_description() {
        let (root, _, _) = fixture();
        let lock = activation_lock(&root.0).unwrap();
        let inherited = lock.0.try_clone().unwrap();
        assert!(activation_lock(&root.0).is_err());
        drop(lock);
        let next =
            activation_lock(&root.0).expect("已完成操作须释放锁，不能等待其他 fork 的子进程 exec");
        drop(next);
        drop(inherited);
    }
    #[test]
    fn interrupted_restore_is_reconciled_and_foreign_change_is_preserved() {
        let (root, destination, mut record) = fixture();
        record["status"] = json!("rolling_back");
        save_json(&root.0.join("activation.json"), &record).unwrap();
        fs::write(&destination, "original").unwrap();
        assert_eq!(rollback(&root.0).unwrap()["status"], "rolled_back");
        fs::write(&destination, "later user version").unwrap();
        assert!(rollback(&root.0).unwrap_err().contains("保留现场"));
        assert_eq!(
            fs::read_to_string(destination).unwrap(),
            "later user version"
        );
    }
    #[test]
    fn tampered_backup_never_replaces_the_candidate() {
        let (root, destination, record) = fixture();
        fs::write(record["previous"]["path"].as_str().unwrap(), "tampered").unwrap();
        assert!(rollback(&root.0).unwrap_err().contains("备份已变化"));
        assert_eq!(fs::read_to_string(destination).unwrap(), "candidate");
    }
    #[test]
    fn interrupted_first_install_removal_can_be_completed_twice() {
        let (root, destination, mut record) = fixture();
        record["previous"] = Value::Null;
        record["status"] = json!("rolling_back");
        save_json(&root.0.join("activation.json"), &record).unwrap();
        fs::remove_file(&destination).unwrap();
        assert_eq!(rollback(&root.0).unwrap()["status"], "rolled_back");
        assert_eq!(rollback(&root.0).unwrap()["status"], "rolled_back");
        assert!(!destination.exists());
    }
}
