//! Journal every destructive operation before touching a recognized log.
use super::*;
use std::io::{Seek, SeekFrom};
const JOURNAL: &str = "native-retention-transaction.json";
#[derive(Serialize, Deserialize)]
struct Entry {
    row: plan::Candidate,
    hash: String,
    replacement_hash: Option<String>,
    discarded_before: u64,
}
#[derive(Serialize, Deserialize)]
struct Transaction {
    version: u32,
    committed: bool,
    at: u64,
    entries: Vec<Entry>,
}
fn lock(directory: &Path) -> Result<File, String> {
    let path = directory.join("native-retention.lock");
    safe(&path)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(message)?;
    file.try_lock().map_err(|_| "其他清理操作正在进行")?;
    Ok(file)
}
fn target(directory: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err("清理记录包含无效相对路径".into());
    }
    let result = directory.join(relative);
    safe(&result)?;
    Ok(result)
}
fn staged(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        "{}.retention-backup",
        path.file_name().unwrap_or_default().to_string_lossy()
    ))
}
fn no_mount(directory: &Path, path: &Path) -> Result<(), String> {
    #[cfg(not(unix))]
    let _ = (directory, path);
    #[cfg(target_os = "linux")]
    {
        let mounts = fs::read_to_string("/proc/self/mountinfo").map_err(message)?;
        for line in mounts.lines() {
            if let Some(mount) = line.split_whitespace().nth(4) {
                let mount = mount
                    .replace("\\040", " ")
                    .replace("\\011", "\t")
                    .replace("\\134", "\\");
                let mount = Path::new(&mount);
                if mount != directory && mount.starts_with(directory) && path.starts_with(mount) {
                    return Err("清理文件位于嵌套挂载中，保留现场".into());
                }
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let device = fs::metadata(path).map_err(message)?.dev();
        for parent in path
            .ancestors()
            .skip(1)
            .take_while(|p| p.starts_with(directory))
        {
            if fs::metadata(parent).map_err(message)?.dev() != device {
                return Err("清理文件位于独立挂载中，保留现场".into());
            }
        }
    }
    Ok(())
}
fn receipt_path(directory: &Path, relative: &Path) -> PathBuf {
    directory.join("native-retention-receipts").join(format!(
        "{}.json",
        digest(relative.to_string_lossy().as_bytes())
    ))
}
pub(super) fn receipt(directory: &Path, path: &Path) -> Result<Option<Value>, String> {
    let relative = path.strip_prefix(directory).map_err(message)?;
    let record = receipt_path(directory, relative);
    if record.exists() {
        Ok(Some(read_json(&record)?))
    } else {
        Ok(None)
    }
}
fn rollback(directory: &Path, transaction: &Transaction) -> Result<(), String> {
    for entry in transaction.entries.iter().rev() {
        let path = target(directory, &entry.row.relative)?;
        let backup = staged(&path);
        safe(&backup)?;
        if !backup.exists() {
            continue;
        }
        if file_hash(&backup)? != entry.hash {
            return Err("清理暂存文件摘要变化，保留现场".into());
        }
        if path.exists() {
            if entry.replacement_hash.as_ref() != Some(&file_hash(&path)?) {
                return Err("清理恢复目标已经变化，保留原件和暂存副本".into());
            }
            fs::remove_file(&path).map_err(message)?;
        }
        fs::rename(&backup, &path).map_err(message)?;
        log_store::set_dropped(&path, entry.discarded_before)?;
    }
    Ok(())
}
fn finish(directory: &Path, transaction: &Transaction) -> Result<(), String> {
    let root = directory.join("native-retention-receipts");
    safe(&root)?;
    fs::create_dir_all(root).map_err(message)?;
    for entry in &transaction.entries {
        let path = target(directory, &entry.row.relative)?;
        let backup = staged(&path);
        safe(&backup)?;
        if backup.exists() {
            if file_hash(&backup)? != entry.hash {
                return Err("清理暂存摘要变化，保留现场".into());
            }
            let (current, _, _) = record(directory, &entry.row.task_id)?;
            let refs = plan::protected(directory, &current, None)?;
            if plan::pinned(&path, &refs) {
                let restoration = Transaction {
                    version: 1,
                    committed: false,
                    at: transaction.at,
                    entries: vec![Entry {
                        row: entry.row.clone(),
                        hash: entry.hash.clone(),
                        replacement_hash: entry.replacement_hash.clone(),
                        discarded_before: entry.discarded_before,
                    }],
                };
                rollback(directory, &restoration)?;
                continue;
            }
            save_json(&receipt_path(directory,&entry.row.relative),&json!({"version":1,"path":entry.row.relative,"action":entry.row.action,"bytes_before":entry.row.bytes,"sha256":entry.hash,"at":transaction.at})).map_err(message)?;
            fs::remove_file(backup).map_err(message)?;
        }
    }
    Ok(())
}
pub(super) fn recover(directory: &Path) -> Result<(), String> {
    let _lock = lock(directory)?;
    recover_locked(directory)
}
fn recover_locked(directory: &Path) -> Result<(), String> {
    let path = directory.join(JOURNAL);
    safe(&path)?;
    if !path.exists() {
        return Ok(());
    }
    let transaction: Transaction = read_json(&path)?;
    if transaction.version != 1
        || transaction.entries.len() > 10000
        || transaction
            .entries
            .iter()
            .any(|e| !plan::recognized(&e.row) || !crate::agent_workflow::history::hex(&e.hash))
    {
        return Err("清理事务版本无效".into());
    }
    // A committed transaction only lacks backup disposal. Before commit every file
    // can be restored byte for byte; no workflow state or budget is rewritten.
    if transaction.committed {
        finish(directory, &transaction)?;
    } else {
        rollback(directory, &transaction)?;
    }
    fs::remove_file(path).map_err(message)
}
pub(super) fn execute(
    directory: &Path,
    request: &Value,
    active: Option<&crate::agent_workflow::WorkflowState>,
) -> Result<Value, String> {
    safe(directory)?;
    let _lock = lock(directory)?;
    recover_locked(directory)?;
    let preview = plan::preview(directory, request, active)?;
    if request["revision"] != preview["revision"] {
        return Err("清理预览已变化，请重新预览后执行".into());
    }
    let rows: Vec<plan::Candidate> =
        serde_json::from_value(preview["files"].clone()).map_err(message)?;
    let mut transaction = Transaction {
        version: 1,
        committed: false,
        at: now(),
        entries: Vec::new(),
    };
    for row in rows.into_iter().filter(|r| r.selected) {
        if !plan::recognized(&row) {
            return Err("清理候选不是已登记的日志或审计归档".into());
        }
        let path = target(directory, &row.relative)?;
        no_mount(directory, &path)?;
        if !plan::unchanged(&path, &row)? {
            return Err("清理文件已变化，请重新预览".into());
        }
        let backup = staged(&path);
        safe(&backup)?;
        if backup.exists() {
            return Err("发现未登记的清理暂存文件，保留现场".into());
        }
        transaction.entries.push(Entry {
            hash: file_hash(&path)?,
            discarded_before: dropped(&path)?,
            row,
            replacement_hash: None,
        });
    }
    if transaction.entries.is_empty() {
        return Ok(json!({"at":now(),"removed_files":0,"reclaimed_bytes":0}));
    }
    let journal = directory.join(JOURNAL);
    safe(&journal)?;
    save_json(&journal, &transaction).map_err(message)?;
    let result = (|| -> Result<(), String> {
        for i in 0..transaction.entries.len() {
            let entry = &transaction.entries[i];
            let path = target(directory, &entry.row.relative)?;
            if !plan::unchanged(&path, &entry.row)? || file_hash(&path)? != entry.hash {
                return Err("清理期间文件变化，恢复原件".into());
            }
            if entry.row.action == "trim_aggregate" {
                // Prepare a bounded replacement before moving the original. A hard link
                // held elsewhere keeps its original bytes.
                let temp = path.with_extension("retention-tail");
                safe(&temp)?;
                let mut output = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&temp)
                    .map_err(message)?;
                let mut input = File::open(&path).map_err(message)?;
                input
                    .seek(SeekFrom::Start(
                        entry.row.bytes.saturating_sub(entry.row.keep_bytes),
                    ))
                    .map_err(message)?;
                std::io::copy(&mut input.take(entry.row.keep_bytes), &mut output)
                    .map_err(message)?;
                output.sync_all().map_err(message)?;
                drop(output);
                transaction.entries[i].replacement_hash = Some(file_hash(&temp)?);
                save_json(&journal, &transaction).map_err(message)?;
                fs::rename(&path, staged(&path)).map_err(message)?;
                fs::rename(temp, &path).map_err(message)?;
                let entry = &transaction.entries[i];
                log_store::set_dropped(
                    &path,
                    entry
                        .discarded_before
                        .saturating_add(entry.row.bytes.saturating_sub(entry.row.keep_bytes)),
                )?;
            } else {
                fs::rename(&path, staged(&path)).map_err(message)?;
            }
        }
        transaction.committed = true;
        save_json(&journal, &transaction).map_err(message)?;
        finish(directory, &transaction)?;
        fs::remove_file(&journal).map_err(message)?;
        Ok(())
    })();
    if let Err(error) = result {
        if !transaction.committed {
            rollback(directory, &transaction)?;
            fs::remove_file(journal).map_err(message)?;
        }
        return Err(error);
    }
    Ok(
        json!({"at":transaction.at,"removed_files":transaction.entries.len(),"reclaimed_bytes":preview["candidate_bytes"],"evidence_retained":true,"checkpoints_retained":true}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_cleanup_restores_original_bytes_and_discard_count() {
        let directory =
            std::env::temp_dir().join(format!("retention-journal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("native-logs/task-1/module-1")).unwrap();
        let directory = directory.canonicalize().unwrap();
        let relative = PathBuf::from("native-logs/task-1/module-1/1.stdout");
        let path = directory.join(&relative);
        fs::write(&path, "original retained evidence").unwrap();
        let hash = file_hash(&path).unwrap();
        let row = plan::Candidate {
            relative,
            task_id: "task-1".into(),
            bytes: 26,
            modified_nanos: "0".into(),
            action: "trim_aggregate".into(),
            keep_bytes: 4,
            selected: true,
            reason: "test".into(),
        };
        let transaction = Transaction {
            version: 1,
            committed: false,
            at: now(),
            entries: vec![Entry {
                row,
                hash,
                replacement_hash: Some(digest(b"tail")),
                discarded_before: 7,
            }],
        };
        save_json(&directory.join(JOURNAL), &transaction).unwrap();
        fs::rename(&path, staged(&path)).unwrap();
        fs::write(&path, "tail").unwrap();
        log_store::set_dropped(&path, 29).unwrap();
        recover(&directory).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "original retained evidence"
        );
        assert_eq!(dropped(&path).unwrap(), 7);
        assert!(!directory.join(JOURNAL).exists());
        assert!(!staged(&path).exists());
        fs::remove_dir_all(directory).unwrap();
    }
}
