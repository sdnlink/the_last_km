//! Only registered native build caches may be pruned; active leases prevent deletion.
use crate::storage::save_json;
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn lease(path: &Path) -> Result<File, String> {
    acquire(path, false)
}
pub(crate) fn exclusive_lease(path: &Path) -> Result<File, String> {
    acquire(path, true)
}
fn acquire(path: &Path, exclusive: bool) -> Result<File, String> {
    let name = path
        .file_name()
        .ok_or("缓存路径无效")?
        .to_str()
        .ok_or("缓存路径编码无效")?;
    let parent = path.parent().ok_or("缓存目录无效")?;
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(parent.join(format!("{name}.lease")))
        .map_err(|e| e.to_string())?;
    if exclusive {
        file.try_lock()
            .map_err(|_| "预览缓存仍被使用，请停止现有预览后重试".to_owned())?;
    } else {
        file.lock_shared().map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(path).map_err(|e| e.to_string())?;
    save_json(
        &parent.join(format!("{name}.cache.json")),
        &json!({"version":1,"key":name,"used_at":now()}),
    )
    .map_err(|e| e.to_string())?;
    Ok(file)
}
pub fn prune(project: &Path, limit_bytes: u64, preview: bool) -> Result<Value, String> {
    let parent = project.join("target/auto-monitor-shared");
    if !parent.is_dir() {
        return Ok(json!({"candidates":[],"removed_bytes":0,"retained_bytes":0,"preview":preview}));
    }
    if parent.ancestors().any(Path::is_symlink) {
        return Err("共享缓存路径含符号链接，清理已停止".into());
    }
    let mut entries = Vec::<(u64, String, PathBuf, u64)>::new();
    for entry in fs::read_dir(&parent).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if !entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            continue;
        }
        let key = entry.file_name().to_string_lossy().into_owned();
        if key.len() != 24 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let marker = parent.join(format!("{key}.cache.json"));
        if marker.is_symlink() {
            continue;
        }
        let Ok(bytes) = fs::read(marker) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if value["version"] != 1 || value["key"] != key {
            continue;
        }
        entries.push((
            value["used_at"].as_u64().unwrap_or(now()),
            key,
            path,
            bytes_in(&entry.path())?,
        ));
    }
    entries.sort_by_key(|row| row.0);
    let mut total = entries.iter().map(|row| row.3).sum::<u64>();
    let mut removed = 0u64;
    let mut candidates = Vec::new();
    for (used, key, path, size) in entries {
        if total <= limit_bytes {
            break;
        }
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(parent.join(format!("{key}.lease")))
            .map_err(|e| e.to_string())?;
        if lock.try_lock().is_err() {
            continue;
        }
        // Recheck marker after acquiring the lease; another process may just have used it.
        let marker = parent.join(format!("{key}.cache.json"));
        let current: Value = serde_json::from_slice(&fs::read(&marker).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if current["used_at"].as_u64() != Some(used) {
            continue;
        }
        candidates.push(json!({"path":path,"bytes":size,"used_at":used}));
        if !preview {
            fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
            fs::remove_file(marker).map_err(|e| e.to_string())?;
        }
        total = total.saturating_sub(size);
        removed = removed.saturating_add(size);
    }
    Ok(
        json!({"candidates":candidates,"removed_bytes":if preview{0}else{removed},"reclaimable_bytes":removed,"retained_bytes":total,"preview":preview}),
    )
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn bytes_in(path: &Path) -> Result<u64, String> {
    let mut total = 0u64;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            continue;
        }
        total = total.saturating_add(if kind.is_dir() {
            bytes_in(&entry.path())?
        } else {
            entry.metadata().map_err(|e| e.to_string())?.len()
        });
    }
    Ok(total)
}

/// Share the generated-directory exclusion across toolchain caches and preview snapshots.
pub(crate) fn directory(project: &Path, key: &str) -> Result<PathBuf, String> {
    if key.len() != 24 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("缓存编号无效".into());
    }
    let root = project.join("target/auto-monitor-shared").join(key);
    if root.ancestors().any(Path::is_symlink) {
        return Err("共享缓存不能通过符号链接写入".into());
    }
    let mut command = crate::execution::background_command("git");
    crate::execution::restore_desktop_environment(&mut command);
    let result = command
        .arg("-C")
        .arg(project)
        .args(["rev-parse", "--git-common-dir"])
        .output();
    if result.is_err() && project.join(".git").exists() {
        return Err("无法读取项目的 Git 缓存目录，请检查 Git 工具".into());
    }
    if let Some(result) = result.ok().filter(|r| r.status.success()) {
        let common = PathBuf::from(String::from_utf8_lossy(&result.stdout).trim());
        let common = project.join(common);
        fs::create_dir_all(common.join("info")).map_err(|e| e.to_string())?;
        let exclude = common.join("info/exclude");
        let rule = "/target/auto-monitor-shared/";
        if !fs::read_to_string(&exclude)
            .unwrap_or_default()
            .lines()
            .any(|line| line == rule)
        {
            use std::io::Write;
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(exclude)
                .map_err(|e| e.to_string())?;
            writeln!(file, "\n{rule}")
                .and_then(|_| file.sync_all())
                .map_err(|e| e.to_string())?;
        }
    }
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    Ok(root)
}
