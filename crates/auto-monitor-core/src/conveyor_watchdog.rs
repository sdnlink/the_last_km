// AM-CONTRACT STRICT5: 只观察授权阈值和运行用量，不参与消息路由。
use serde::Deserialize;
use serde_json::{json, Value};
use std::{fs, io::ErrorKind, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    max_tokens: Option<u64>,
    max_journal_bytes: Option<u64>,
    deadline: Option<String>,
}

pub(super) fn inspect(directory: &Path, config: &Value) -> Result<Value, String> {
    let limits: Limits =
        serde_json::from_value(config.clone()).map_err(|error| error.to_string())?;
    let state = super::journal::read(directory)?;
    let journal_bytes = match fs::metadata(directory.join("messages.jsonl")) {
        Ok(file) => file.len(),
        Err(error) if error.kind() == ErrorKind::NotFound => 0,
        Err(error) => return Err(error.to_string()),
    };
    let deadline = limits
        .deadline
        .map(|value| value.parse::<jiff::Timestamp>())
        .transpose()
        .map_err(|error| error.to_string())?;
    let now = jiff::Timestamp::now();
    let conditions = [
        (
            "tokens",
            limits
                .max_tokens
                .is_some_and(|limit| state.reported_tokens >= limit),
        ),
        (
            "journal_bytes",
            limits
                .max_journal_bytes
                .is_some_and(|limit| journal_bytes >= limit),
        ),
        ("deadline", deadline.is_some_and(|deadline| now >= deadline)),
    ];
    let reasons: Vec<_> = conditions
        .into_iter()
        .filter_map(|(reason, reached)| reached.then_some(reason))
        .collect();
    let folder = directory.join("watchdog");
    let hold = folder.join("hold.json");
    match fs::read(&hold) {
        Ok(bytes) => return serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let value = json!({"held":!reasons.is_empty(),"reasons":reasons,
        "observed_at":now.to_string(),"tokens":state.reported_tokens,"journal_bytes":journal_bytes});
    if !reasons.is_empty() {
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        crate::storage::save_json(&hold, &value).map_err(|error| error.to_string())?;
    }
    Ok(value)
}

pub(super) fn held(directory: &Path) -> bool {
    directory
        .join("watchdog/hold.json")
        .try_exists()
        .unwrap_or(true)
}
