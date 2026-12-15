//! Version-bound evidence selection. No test execution or business acceptance here.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Receipt {
    #[serde(default = "main_repository")]
    pub repository_id: String,
    pub check_id: String,
    pub command: String,
    pub source_tree: String,
    pub observed_inputs: String,
    pub fingerprints: Value,
    pub artifacts: BTreeMap<String, String>,
    pub recorded_at: u64,
    pub expires_at: u64,
    pub original: Value,
}
fn main_repository() -> String {
    "main".into()
}
impl Receipt {
    pub(crate) fn has_all_artifact_references(&self) -> bool {
        self.original["artifacts"].as_array().is_some_and(|paths| {
            paths.iter().all(|value| {
                value.as_str().is_some_and(|path| {
                    Path::new(path).is_absolute() && self.artifacts.contains_key(path)
                })
            })
        }) && ["stdout", "stderr"].iter().all(|key| {
            self.original[*key].as_str().is_some_and(|path| {
                !Path::new(path).is_absolute() || self.artifacts.contains_key(path)
            })
        })
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}
pub fn file_hash(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("原始证据不是普通文件：{}", path.display()));
    }
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect())
}
/// Resolve existing relative artifact references without guessing between roots.
/// The original report remains unchanged on any invalid or ambiguous reference.
pub fn resolve_artifact_paths(
    report: &mut Value,
    workspace: &Path,
    execution_root: &Path,
) -> Result<Vec<Value>, String> {
    use std::path::Component;
    let mut resolved = report.clone();
    let mut changes = Vec::new();
    for (row_index, result) in resolved["execution_results"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .enumerate()
    {
        for value in result["artifacts"].as_array_mut().into_iter().flatten() {
            let Some(name) = value.as_str() else {
                continue;
            };
            let path = Path::new(name);
            if path.is_absolute() {
                continue;
            }
            if name.is_empty()
                || name.contains('\0') || (!cfg!(windows) && name.contains('\\'))
                || path
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
            {
                return Err(format!(
                    "执行产物路径无效：{name}；请返回当前工作副本或执行目录内文件的绝对路径"
                ));
            }
            let mut candidates = BTreeSet::new();
            for base in [workspace, execution_root] {
                if let (Ok(base), Ok(target)) =
                    (base.canonicalize(), base.join(path).canonicalize())
                {
                    if target.starts_with(&base) && target.is_file() {
                        candidates.insert(target);
                    }
                }
            }
            if candidates.len() != 1 {
                return Err(format!("执行产物 {name} 在工作副本或执行目录中不存在或存在歧义，请提供可核对的绝对路径"));
            }
            let absolute = candidates.into_iter().next().unwrap();
            let absolute = absolute.to_str().ok_or("执行产物路径不是有效 UTF-8")?;
            changes.push(json!({"result_index":row_index,"original":name,"absolute":absolute}));
            *value = json!(absolute);
        }
    }
    *report = resolved;
    Ok(changes)
}

pub fn capture(result: &Value, tree: &str, observed: String) -> Result<Receipt, String> {
    let check_id = result["check_id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("执行结果缺少检查编号")?
        .to_owned();
    let command = result["command"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("执行结果缺少实际命令")?
        .to_owned();
    if !["passed", "failed", "blocked"].contains(&result["status"].as_str().unwrap_or(""))
        || (!result["exit_code"].is_null() && result["exit_code"].as_i64().is_none())
    {
        return Err("执行状态或退出码格式无效".into());
    }
    let paths = result["artifacts"].as_array().ok_or("artifacts 须为数组")?;
    let mut artifacts = BTreeMap::new();
    let mut names = Vec::new();
    for value in paths {
        names.push(value.as_str().ok_or("产物路径须为字符串")?);
    }
    for key in ["stdout", "stderr"] {
        let output = result[key].as_str().ok_or("stdout/stderr 须为字符串")?;
        if Path::new(output).is_absolute() {
            names.push(output);
        }
    }
    for name in names {
        let path = Path::new(name);
        if !path.is_absolute() {
            return Err(format!("执行产物须使用绝对路径：{name}（检查 {check_id}）"));
        }
        // Missing evidence remains an actual failed observation, never a reusable pass.
        if let Ok(hash) = file_hash(path) {
            artifacts.insert(name.to_owned(), hash);
        }
    }
    Ok(Receipt {
        repository_id: main_repository(),
        check_id,
        command,
        source_tree: tree.into(),
        observed_inputs: observed,
        fingerprints: result.get("fingerprints").cloned().unwrap_or(Value::Null),
        artifacts,
        recorded_at: now(),
        expires_at: now() + 7 * 86400,
        original: result.clone(),
    })
}
pub fn select(receipts: &[Receipt], observations: &BTreeMap<String, String>) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    let mut selected = Vec::new();
    let mut hashes = BTreeMap::new();
    for receipt in receipts.iter().rev() {
        if !seen.insert((&receipt.repository_id, &receipt.check_id)) {
            continue;
        }
        if receipt.expires_at <= now()
            || receipt.original["status"] != "passed"
            || receipt.original["exit_code"] != 0
            || receipt.artifacts.is_empty()
            || observations.get(&receipt.check_id) != Some(&receipt.observed_inputs)
        {
            continue;
        }
        let fingerprints = receipt.fingerprints.as_object();
        if !fingerprints.is_some_and(|v| {
            v.len() == 5
                && [
                    "source",
                    "configuration",
                    "toolchain",
                    "environment",
                    "dependencies",
                ]
                .iter()
                .all(|key| {
                    v.get(*key)
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.is_empty())
                })
        }) {
            continue;
        }
        let mut intact = true;
        for (path, hash) in &receipt.artifacts {
            let actual = hashes
                .entry(path.clone())
                .or_insert_with(|| file_hash(Path::new(path)));
            if actual.as_ref().ok() != Some(hash) {
                intact = false;
                break;
            }
        }
        for path in receipt.original["artifacts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(
                ["stdout", "stderr"]
                    .into_iter()
                    .filter_map(|key| receipt.original[key].as_str())
                    .filter(|path| Path::new(path).is_absolute()),
            )
        {
            if !receipt.artifacts.contains_key(path) {
                intact = false;
                break;
            }
        }
        if intact {
            selected.push(json!({"source_tree":receipt.source_tree,"recorded_at":receipt.recorded_at,"result":receipt.original,"artifact_hashes":receipt.artifacts}));
        }
    }
    selected.reverse();
    selected
}
