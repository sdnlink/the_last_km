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

pub fn activate(run: &Path, payload: &Value) -> Result<Value, String> {
    let state = crate::agent_workflow::read(run)?;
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
    let activation_path = run.join("activation.json");
    if activation_path.is_file() {
        let mut prior: Value =
            serde_json::from_slice(&fs::read(&activation_path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if prior["sha256"] == hash
            && prior["destination"] == destination.to_string_lossy().as_ref()
            && prior["status"] != "rolled_back"
        {
            if destination.is_file() && file_hash(&destination)? == hash {
                prior["status"] = json!("installed");
                save_json(&activation_path, &prior).map_err(|e| e.to_string())?;
                return Ok(prior);
            }
            if prior["status"] == "installed" {
                return Err("目标程序在激活后发生变化，已保留现场".into());
            }
        }
    }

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
    let backup = run.join("activation-backup");
    fs::create_dir_all(&backup).map_err(|e| e.to_string())?;
    let previous = if destination.exists() {
        let original = file_hash(&destination)?;
        let path = backup.join(&original);
        if !path.exists() {
            fs::copy(&destination, &path).map_err(|e| e.to_string())?;
        }
        Some(json!({"path":path,"sha256":original}))
    } else {
        None
    };
    let record = json!({"status":"prepared","source":requested_source,"artifact_source":source,"destination":destination,"sha256":hash,"previous":previous});
    save_json(&run.join("activation.json"), &record).map_err(|e| e.to_string())?;
    replace(&source, &destination)?;
    let mut record = record;
    record["status"] = json!("installed");
    save_json(&run.join("activation.json"), &record).map_err(|e| e.to_string())?;
    Ok(record)
}
pub fn rollback(run: &Path) -> Result<Value, String> {
    let path = run.join("activation.json");
    let mut record: Value = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if record["status"] == "rolled_back" {
        return Ok(record);
    }
    let destination = PathBuf::from(record["destination"].as_str().ok_or("激活记录缺少目标")?);
    validate_path(&destination)?;
    if file_hash(&destination)? != record["sha256"].as_str().ok_or("激活记录缺少哈希")? {
        return Err("目标程序在激活后又有变化，回滚已保留现场".into());
    }
    if record["previous"].is_null() {
        fs::remove_file(&destination).map_err(|e| e.to_string())?;
    } else {
        let backup = PathBuf::from(record["previous"]["path"].as_str().ok_or("回滚备份缺失")?);
        if !backup.starts_with(run.join("activation-backup"))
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
