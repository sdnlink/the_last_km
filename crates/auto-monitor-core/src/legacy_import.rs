//! Preserve old checkpoints as history; never turn them into native acceptance.
use crate::storage::save_json;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};
#[path = "legacy_requirements.rs"]
mod requirements;
pub use requirements::prepare_task;

pub fn snapshot(source: &Path, directory: &Path) -> Result<(String, Value), String> {
    snapshot_run(source, directory, true, &mut (512 * 1024 * 1024))
}

fn snapshot_run(
    source: &Path,
    directory: &Path,
    follow_links: bool,
    remaining_bytes: &mut u64,
) -> Result<(String, Value), String> {
    let source = match source.canonicalize() {
        Ok(path) => path,
        Err(error) => {
            // A retained import remains usable after its run directory is removed.
            // Resolve the surviving parent so Windows verbatim paths and macOS
            // temporary-directory aliases keep the identity used during import.
            let resolved = source
                .parent()
                .and_then(|parent| parent.canonicalize().ok())
                .and_then(|parent| source.file_name().map(|name| parent.join(name)));
            let source = resolved.as_deref().unwrap_or(source);
            let identity = crate::execution_evidence::digest(source.to_string_lossy().as_bytes());
            let id = format!("legacy-{}", &identity[..20]);
            if let Ok(saved) = read(directory, &id) {
                if saved["origin"].as_str() == source.to_str() {
                    return Ok((id, saved));
                }
            }
            return Err(error.to_string());
        }
    };
    if !source.is_dir() {
        return Err("请选择旧任务的运行目录".into());
    }
    let identity = crate::execution_evidence::digest(source.to_string_lossy().as_bytes());
    let id = format!("legacy-{}", &identity[..20]);
    let destination = directory.join("native-legacy").join(&id);
    if destination.join("snapshot.json").is_file() {
        let mut value = read(directory, &id)?;
        if follow_links && value.get("linked_deliveries").is_none() {
            value["linked_deliveries"] =
                linked_deliveries(&value["state"], directory, remaining_bytes);
            save_snapshot(&destination.join("snapshot.json"), &value)?;
        }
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
        let bytes = entry.metadata().map_err(|e| e.to_string())?.len();
        if bytes > 64 * 1024 * 1024 || bytes > *remaining_bytes {
            hashes.insert(
                entry.file_name().to_string_lossy().into(),
                json!({"missing":true,"reason":"原始日志超过单文件或整次导入上限"}),
            );
            continue;
        }
        *remaining_bytes -= bytes;
        let target = destination.join("original").join(entry.file_name());
        fs::copy(&path, &target).map_err(|e| e.to_string())?;
        hashes.insert(
            entry.file_name().to_string_lossy().into(),
            json!(crate::execution_evidence::file_hash(&target)?),
        );
    }
    let requirement = fs::read_to_string(source.join("requirement.md"))
        .unwrap_or_else(|_| state["requirement"].as_str().unwrap_or("").into());
    let protocol = if source.join("protocol-pipeline.json").exists() {
        read_json(&source.join("protocol-pipeline.json"))?
    } else {
        state["protocol"].clone()
    };
    let inputs = requirements::capture(&source, &state, &protocol)?;
    let evidence = copy_evidence(
        &source,
        &destination,
        &json!({"state":state,"protocol":protocol,"inputs":inputs}),
        remaining_bytes,
    )?;
    let mut snapshot = json!({"version":1,"origin":source,"original_status":state["status"],"requirement":requirement,"state":state,"protocol":protocol,"files":hashes,"evidence":evidence,"read_only":true,"native_acceptance":false});
    snapshot["inputs"] = inputs;
    if follow_links {
        snapshot["linked_deliveries"] =
            linked_deliveries(&snapshot["state"], directory, remaining_bytes);
    }
    save_snapshot(&destination.join("snapshot.json"), &snapshot)?;
    Ok((id, snapshot))
}

/// Follow only the run directories explicitly linked by the old task. Child
/// imports stay shallow so cycles and chains cannot expand the import scope.
fn linked_deliveries(state: &Value, directory: &Path, remaining_bytes: &mut u64) -> Value {
    let mut links = std::collections::BTreeSet::new();
    let mut output = Vec::new();
    let mut declared: Vec<Value> = state["assignment_deliveries"]
        .as_array()
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    for accepted in state["function_tasks"]["accepted"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let (Some(task), Some(run)) = (
            accepted["task"]["id"].as_str(),
            accepted["external_delivery"]["run_dir"].as_str(),
        ) {
            let link = json!(format!("{task}={run}"));
            if !declared.contains(&link) {
                declared.push(link);
            }
        }
    }
    for link in declared.iter().take(200) {
        let Some((task, path)) = link.as_str().and_then(|link| link.split_once('=')) else {
            output.push(json!({"link":link,"missing":true,"reason":"跨仓关联格式无效"}));
            continue;
        };
        if task.is_empty()
            || task.len() > 200
            || task.chars().any(char::is_control)
            || path.len() > 4096
            || !Path::new(path).is_absolute()
            || !links.insert(task.to_owned())
        {
            output.push(json!({"task_id":task,"origin":path,"missing":true,"reason":"跨仓关联需要唯一派单编号和运行目录绝对路径"}));
            continue;
        }
        if Path::new(path).ancestors().any(Path::is_symlink) {
            output.push(json!({"task_id":task,"origin":path,"missing":true,"reason":"跨仓运行目录包含符号链接"}));
            continue;
        }
        let row = match snapshot_run(Path::new(path), directory, false, remaining_bytes) {
            Ok((id, saved)) => {
                json!({"task_id":task,"legacy_id":id,"origin":saved["origin"],"original_status":saved["original_status"],"native_acceptance":false})
            }
            Err(error) => json!({"task_id":task,"origin":path,"missing":true,"reason":error}),
        };
        output.push(row);
    }
    Value::Array(output)
}

/// Supply the original reports and saved evidence to the native Reviewer.
/// Repository association uses the explicit assignment prefix bindings.
pub fn continuation_receipts(
    legacy: &Value,
    directory: &Path,
    repositories: &std::collections::BTreeMap<String, PathBuf>,
    main: &Path,
) -> Value {
    let state = &legacy["state"];
    let mut output = Vec::new();
    for link in legacy["linked_deliveries"].as_array().into_iter().flatten() {
        let mut row = link.clone();
        if let Some(id) = link["legacy_id"].as_str() {
            match read(directory, id) {
                Ok(saved) => {
                    row["evidence"] = saved["evidence"].clone();
                    row["accepted"] = saved["state"]["function_tasks"]["accepted"].clone();
                    row["protocol"] = saved["protocol"].clone();
                    row["files"] = saved["files"].clone();
                }
                Err(error) => {
                    row["missing"] = json!(true);
                    row["reason"] = json!(error);
                }
            }
        }
        let task_id = link["task_id"].as_str().unwrap_or("");
        let task = state["function_plan"]["tasks"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(
                state["assignment_contracts"]
                    .as_array()
                    .into_iter()
                    .flatten(),
            )
            .find(|task| task["id"] == task_id)
            .or_else(|| {
                state["function_tasks"]["accepted"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|item| item["task"]["id"] == task_id)
                    .map(|item| &item["task"])
            });
        row["task"] = task.cloned().unwrap_or(Value::Null);
        let files: Vec<_> = task
            .into_iter()
            .flat_map(|task| {
                task["file"].as_str().into_iter().chain(
                    task["targets"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|target| target["file"].as_str()),
                )
            })
            .collect();
        let destinations: Option<std::collections::BTreeSet<_>> = files
            .iter()
            .map(|file| {
                state["assignment_workspaces"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter_map(|entry| entry.split_once('='))
                    .filter(|(prefix, _)| Path::new(file).starts_with(prefix))
                    .max_by_key(|(prefix, _)| Path::new(prefix).components().count())
                    .and_then(|(_, root)| Path::new(root).canonicalize().ok())
            })
            .collect();
        let destination = destinations
            .filter(|roots| roots.len() == 1)
            .and_then(|roots| roots.into_iter().next());
        let repository = destination.and_then(|root| {
            let root = root.canonicalize().ok()?;
            if main.canonicalize().ok().as_ref() == Some(&root) {
                return Some("main".to_owned());
            }
            repositories
                .iter()
                .find(|(_, path)| path.canonicalize().ok().as_ref() == Some(&root))
                .map(|(name, _)| name.clone())
        });
        row["repository"] = json!(repository);
        row["native_acceptance"] = json!(false);
        output.push(row);
    }
    json!({"origin":legacy["origin"],"evidence":legacy["evidence"],"protocol":legacy["protocol"],"linked_deliveries":output,"native_acceptance":false})
}
fn copy_evidence(
    source: &Path,
    destination: &Path,
    state: &Value,
    remaining_bytes: &mut u64,
) -> Result<Vec<Value>, String> {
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
                            "review_log",
                            "text_path",
                            "image_paths",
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
                || metadata.len() > *remaining_bytes
            {
                return Err("证据不是普通文件或超出导入上限".into());
            }
            let hash = crate::execution_evidence::file_hash(&canonical)?;
            let target = root.join(&hash);
            if !target.exists() {
                fs::copy(&canonical, &target).map_err(|e| e.to_string())?;
                *remaining_bytes -= metadata.len();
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
    let root = directory.join("native-legacy").join(id);
    let mut value = read_json(&root.join("snapshot.json"))?;
    if value.get("protocol").is_none() {
        let path = root.join("original/protocol-pipeline.json");
        value["protocol"] = if path.is_file() {
            let expected = value["files"]["protocol-pipeline.json"]
                .as_str()
                .ok_or("旧协议日志缺少摘要")?;
            if crate::execution_evidence::file_hash(&path)? != expected {
                return Err("旧协议日志摘要不匹配".into());
            }
            read_json(&path)?
        } else {
            value["state"]["protocol"].clone()
        };
    }
    if value.get("inputs").is_none() {
        for name in [
            "directions.json",
            "requirement-queue.json",
            "requirement-attachments.json",
        ] {
            let path = root.join("original").join(name);
            if let Some(expected) = value["files"][name].as_str() {
                if crate::execution_evidence::file_hash(&path)? != expected {
                    return Err(format!("旧任务输入摘要不匹配：{name}"));
                }
            } else if value["files"].get(name).is_some() || path.exists() {
                return Err(format!("旧任务输入缺少有效摘要：{name}"));
            }
        }
        value["inputs"] =
            requirements::capture(&root.join("original"), &value["state"], &value["protocol"])?;
    }
    Ok(value)
}

pub fn prepare_continuation(directory: &Path, id: &str) -> Result<Value, String> {
    let mut saved = read(directory, id)?;
    if saved.get("linked_deliveries").is_none() {
        saved["linked_deliveries"] =
            linked_deliveries(&saved["state"], directory, &mut (512 * 1024 * 1024));
    }
    let source = PathBuf::from(saved["origin"].as_str().ok_or("旧任务来源无效")?);
    if source.is_dir() && !source.ancestors().any(Path::is_symlink) {
        let root = directory.join("native-legacy").join(id);
        let restored = copy_evidence(&source, &root, &saved["inputs"], &mut (512 * 1024 * 1024))?;
        let rows = saved["evidence"]
            .as_array_mut()
            .ok_or("旧任务证据列表无效")?;
        for row in restored {
            match rows
                .iter_mut()
                .find(|previous| previous["origin"] == row["origin"])
            {
                Some(previous) if previous.get("file").is_none() && row.get("file").is_some() => {
                    *previous = row
                }
                Some(_) => {}
                None => rows.push(row),
            }
        }
    }
    save_snapshot(
        &directory
            .join("native-legacy")
            .join(id)
            .join("snapshot.json"),
        &saved,
    )?;
    Ok(saved)
}
fn save_snapshot(path: &Path, value: &Value) -> Result<(), String> {
    if serde_json::to_vec_pretty(value)
        .map_err(|e| e.to_string())?
        .len()
        > 16 * 1024 * 1024
    {
        return Err("旧任务快照超过 16 MiB，请按运行目录分别导入".into());
    }
    save_json(path, value).map_err(|e| e.to_string())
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
