//! Persistent module definitions for a run.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value};

use crate::storage::replace_run_file;

const FIELDS: [&str; 6] = ["id", "title", "acceptance", "depends_on", "checks", "files"];
const MAX_MODULES: usize = 200;
const MAX_DEFINITION_BYTES: usize = 128 * 1024;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Validate user definitions before creating a run or its worktrees.
pub fn validate_definitions(records: &[Value]) -> io::Result<()> {
    validate_batch(records, false)?;
    validate_combined(records, 0)
}

/// Reopen the saved module ledger. A missing ledger represents an empty run.
pub fn load_definitions(path: impl AsRef<Path>) -> io::Result<Vec<Value>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let records: Vec<Value> = serde_json::from_slice(&bytes).map_err(invalid)?;
    validate_batch(&records, true)?;
    validate_combined(&records, 0)?;
    Ok(records)
}

/// Atomically append a validated batch to a ledger file in an existing directory.
///
/// Existing definitions may be repeated with matching fields. Omitted optional
/// fields retain their saved values. A sibling lock file serializes writers
/// across read, validation and replacement of the ledger.
pub fn add_definitions(path: impl AsRef<Path>, batch: &Value) -> io::Result<Vec<Value>> {
    let path = path.as_ref();
    let proposed = batch
        .as_array()
        .ok_or_else(|| invalid("modules must be an array"))?;
    validate_batch(proposed, false)?;

    let name = path
        .file_name()
        .ok_or_else(|| invalid("module ledger requires a filename"))?;
    let mut lock_name = name.to_os_string();
    lock_name.push(".lock");
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_file_name(lock_name))?;
    lock.lock()?;

    let mut combined = load_definitions(path)?;
    let previous_len = combined.len();
    let saved: HashMap<_, _> = combined.iter().map(|record| (id(record), record)).collect();
    let mut additions = Vec::new();
    for item in proposed {
        let key = id(item);
        if let Some(old) = saved.get(key) {
            let fields = item.as_object().expect("validated definition");
            for (field, value) in fields {
                if old.get(field).unwrap_or(&Value::Array(Vec::new())) != value {
                    return Err(invalid(format!(
                        "module {key} definition cannot change ({field})"
                    )));
                }
            }
        } else {
            let mut record = item.clone();
            record["status"] = "pending".into();
            record["evidence"] = Value::Array(Vec::new());
            record["round"] = 0.into();
            additions.push(record);
        }
    }
    combined.extend(additions);
    validate_combined(&combined, previous_len)?;
    if combined.len() != previous_len {
        save(path, &combined)?;
    }
    Ok(combined)
}

fn validate_batch(records: &[Value], saved: bool) -> io::Result<()> {
    if records.len() > MAX_MODULES {
        return Err(invalid("module ledger cannot exceed 200 entries"));
    }
    let mut seen = HashSet::new();
    for (index, record) in records.iter().enumerate() {
        let item = record
            .as_object()
            .ok_or_else(|| invalid(format!("modules[{index}] must be an object")))?;
        let key = record["id"]
            .as_str()
            .filter(|key| {
                key.len() <= 64
                    && key
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphanumeric)
                    && key
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
            })
            .ok_or_else(|| invalid(format!("modules[{index}].id must be a stable identifier")))?;
        if !seen.insert(key) {
            return Err(invalid(format!("duplicate module ID {key}")));
        }
        let bad = |field| invalid(format!("module {key} has invalid {field}"));
        if !saved && item.keys().any(|field| !FIELDS.contains(&field.as_str())) {
            return Err(bad("definition fields"));
        }
        if !text(&record["title"], 500) {
            return Err(bad("title"));
        }
        for field in ["acceptance", "depends_on", "checks", "files"] {
            let required = field == "acceptance";
            if let Some(value) = item.get(field) {
                let entries = value.as_array().ok_or_else(|| bad(field))?;
                if entries.len() > 30
                    || (required && entries.is_empty())
                    || entries.iter().any(|entry| !text(entry, 2000))
                {
                    return Err(bad(field));
                }
            } else if required {
                return Err(bad(field));
            }
        }
        if entries(record, "files").any(|path| !relative_pattern(path)) {
            return Err(bad("files (expected project-relative patterns)"));
        }
        if entries(record, "depends_on").any(|dependency| dependency == key) {
            return Err(invalid(format!("module {key} cannot depend on itself")));
        }
        if saved {
            if !matches!(record["status"].as_str(), Some("pending" | "accepted")) {
                return Err(bad("saved status"));
            }
            if !record["evidence"]
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string))
            {
                return Err(bad("saved evidence"));
            }
            if !record["round"].is_u64() {
                return Err(bad("saved round"));
            }
        }
    }
    Ok(())
}

fn validate_combined(records: &[Value], existing_count: usize) -> io::Result<()> {
    if records.len() > MAX_MODULES {
        return Err(invalid("module ledger cannot exceed 200 entries"));
    }
    let mut bytes = 2 + separator_bytes(records.len());
    for (index, record) in records.iter().enumerate() {
        let mut definition: Map<String, Value> = FIELDS
            .iter()
            .filter_map(|&field| {
                record
                    .get(field)
                    .map(|value| (field.to_owned(), value.clone()))
            })
            .collect();
        // The merge counts defaults for existing definitions without writing them back.
        if index < existing_count {
            for field in ["depends_on", "checks", "files"] {
                definition
                    .entry(field)
                    .or_insert_with(|| Value::Array(Vec::new()));
            }
        }
        // The source limit counts UTF-8 JSON with one space after commas and colons.
        bytes += serde_json::to_vec(&definition).map_err(invalid)?.len()
            + definition.len()
            + separator_bytes(definition.len())
            + definition
                .values()
                .filter_map(Value::as_array)
                .map(|list| separator_bytes(list.len()))
                .sum::<usize>();
        if bytes > MAX_DEFINITION_BYTES {
            return Err(invalid("module definitions cannot exceed 128 KiB in total"));
        }
    }
    let modules: HashMap<_, _> = records.iter().map(|record| (id(record), record)).collect();
    let mut active = HashSet::new();
    let mut visited = HashSet::new();
    for record in records {
        visit(id(record), &modules, &mut active, &mut visited)?;
    }
    Ok(())
}

fn visit<'a>(
    key: &'a str,
    modules: &HashMap<&'a str, &'a Value>,
    active: &mut HashSet<&'a str>,
    visited: &mut HashSet<&'a str>,
) -> io::Result<()> {
    if visited.contains(key) {
        return Ok(());
    }
    if !active.insert(key) {
        return Err(invalid(format!(
            "module dependencies contain a cycle at {key}"
        )));
    }
    for dependency in entries(modules[key], "depends_on") {
        if !modules.contains_key(dependency) {
            return Err(invalid(format!(
                "module {key} has unknown module dependency {dependency}"
            )));
        }
        visit(dependency, modules, active, visited)?;
    }
    active.remove(key);
    visited.insert(key);
    Ok(())
}

fn save(path: &Path, records: &[Value]) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(records).map_err(invalid)?;
    bytes.push(b'\n');
    let (temporary, mut file) = loop {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_file_name(format!(
            ".module-ledger-{}-{sequence}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let written = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| replace_run_file(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn id(record: &Value) -> &str {
    record["id"].as_str().expect("validated module ID")
}

fn entries<'a>(record: &'a Value, field: &str) -> impl Iterator<Item = &'a str> {
    record[field]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn text(value: &Value, limit: usize) -> bool {
    value
        .as_str()
        .is_some_and(|text| !text.trim().is_empty() && text.chars().count() <= limit)
}

fn relative_pattern(path: &str) -> bool {
    let mut parts = path.split(['/', '\\']);
    parts
        .next()
        .is_some_and(|first| !first.is_empty() && !first.contains(':') && first != "..")
        && !path.contains('\0')
        && !parts.any(|part| part == "..")
}

fn separator_bytes(entries: usize) -> usize {
    entries.saturating_sub(1)
}

fn invalid(problem: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, problem.to_string())
}
