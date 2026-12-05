//! Preserve old checkpoints as history; never turn them into native acceptance.
use crate::storage::save_json;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn snapshot(source: &Path, directory: &Path) -> Result<(String, Value), String> {
    let source = source.canonicalize().map_err(|e| e.to_string())?;
    if !source.is_dir() {
        return Err("请选择旧任务的运行目录".into());
    }
    let identity = crate::execution_evidence::digest(source.to_string_lossy().as_bytes());
    let id = format!("legacy-{}", &identity[..20]);
    let destination = directory.join("native-legacy").join(&id);
    if destination.join("snapshot.json").is_file() {
        let value = read(directory, &id)?;
        return Ok((id, value));
    }
    let state = read_json(&source.join("state.json"))?;
    if !state.is_object() {
        return Err("旧任务 state.json 不是有效对象".into());
    }
    fs::create_dir_all(destination.join("original")).map_err(|e| e.to_string())?;
    let mut hashes = serde_json::Map::new();
    for entry in fs::read_dir(&source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            continue;
        }
        let path = entry.path();
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !["json", "jsonl", "log", "md"].contains(&extension) {
            continue;
        }
        let target = destination.join("original").join(entry.file_name());
        fs::copy(&path, &target).map_err(|e| e.to_string())?;
        hashes.insert(
            entry.file_name().to_string_lossy().into(),
            json!(crate::execution_evidence::file_hash(&target)?),
        );
    }
    let requirement = fs::read_to_string(source.join("requirement.md"))
        .unwrap_or_else(|_| state["requirement"].as_str().unwrap_or("").into());
    let evidence = copy_evidence(&source, &destination, &state)?;
    let snapshot = json!({"version":1,"origin":source,"original_status":state["status"],"requirement":requirement,"state":state,"files":hashes,"evidence":evidence,"read_only":true,"native_acceptance":false});
    save_json(&destination.join("snapshot.json"), &snapshot).map_err(|e| e.to_string())?;
    Ok((id, snapshot))
}
fn copy_evidence(source: &Path, destination: &Path, state: &Value) -> Result<Vec<Value>, String> {
    fn collect(value: &Value, selected: bool, output: &mut std::collections::BTreeSet<String>) {
        match value {
            Value::String(text)
                if selected
                    && !text.is_empty()
                    && text.len() < 4096
                    && !text.contains(['\n', '\0']) =>
            {
                output.insert(text.clone());
            }
            Value::Array(rows) => {
                for row in rows {
                    collect(row, selected, output)
                }
            }
            Value::Object(rows) => {
                for (key, row) in rows {
                    collect(
                        row,
                        [
                            "stdout",
                            "stderr",
                            "artifacts",
                            "evidence",
                            "attachments",
                            "attachment_paths",
                            "path",
                        ]
                        .contains(&key.as_str()),
                        output,
                    )
                }
            }
            _ => {}
        }
    }
    let mut paths = std::collections::BTreeSet::new();
    collect(state, false, &mut paths);
    let root = destination.join("evidence");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    let mut rows = Vec::new();
    for path in paths.into_iter().take(1024) {
        let raw = PathBuf::from(&path);
        let joined = if raw.is_absolute() {
            raw
        } else {
            source.join(raw)
        };
        let copied = (|| -> Result<Value, String> {
            if joined.ancestors().any(Path::is_symlink) {
                return Err("引用包含符号链接，保留原引用".into());
            }
            let canonical = joined.canonicalize().map_err(|e| e.to_string())?;
            if !canonical.starts_with(source) {
                return Err("引用在旧任务目录外，需保留外部原始产物".into());
            }
            let metadata = fs::metadata(&canonical).map_err(|e| e.to_string())?;
            if !metadata.is_file()
                || metadata.len() > 64 * 1024 * 1024
                || total + metadata.len() > 512 * 1024 * 1024
            {
                return Err("证据不是普通文件或超出导入上限".into());
            }
            let hash = crate::execution_evidence::file_hash(&canonical)?;
            let target = root.join(&hash);
            if !target.exists() {
                fs::copy(&canonical, &target).map_err(|e| e.to_string())?;
                total += metadata.len();
            }
            Ok(
                json!({"origin":path,"file":target,"sha256":hash,"bytes":metadata.len(),"native_acceptance":false}),
            )
        })();
        rows.push(
            copied.unwrap_or_else(|error| json!({"origin":path,"missing":true,"reason":error})),
        );
    }
    Ok(rows)
}
pub fn read(directory: &Path, id: &str) -> Result<Value, String> {
    if !id.starts_with("legacy-")
        || !id[7..].bytes().all(|b| b.is_ascii_hexdigit())
        || id.len() != 27
    {
        return Err("旧任务编号无效".into());
    }
    read_json(
        &directory
            .join("native-legacy")
            .join(id)
            .join("snapshot.json"),
    )
}
fn read_json(path: &Path) -> Result<Value, String> {
    if path.is_symlink() || fs::metadata(path).map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024
    {
        return Err("旧检查点无效或超过 16 MiB".into());
    }
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
pub fn source(input: &Value) -> Result<PathBuf, String> {
    let path = PathBuf::from(input["path"].as_str().ok_or("缺少旧任务运行目录")?);
    if !path.is_absolute() {
        return Err("旧任务运行目录须为绝对路径".into());
    }
    Ok(path)
}
