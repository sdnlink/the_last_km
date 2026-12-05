//! Native resource observations. Missing platform measurements remain null.
use serde_json::{json, Value};
use std::{fs, path::Path};

pub fn snapshot(directory: &Path) -> Result<Value, String> {
    let value = json!({"pid":std::process::id(),"platform":std::env::consts::OS,"data_bytes":bytes(directory)?,"process_rss_bytes":null,"system_memory":null,"load_average":null});
    #[cfg(target_os = "linux")]
    let mut value = value;
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    value["process_rss_bytes"] = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                        .map(|n| json!(n * 1024))
                        .unwrap_or(Value::Null);
                }
            }
        }
        if let Ok(info) = fs::read_to_string("/proc/meminfo") {
            let mut memory = serde_json::Map::new();
            for line in info.lines() {
                let Some((key, rest)) = line.split_once(':') else {
                    continue;
                };
                if ["MemTotal", "MemAvailable", "SwapTotal", "SwapFree"].contains(&key) {
                    if let Some(n) = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        memory.insert(key.into(), json!(n * 1024));
                    }
                }
            }
            value["system_memory"] = json!(memory);
        }
        if let Ok(load) = fs::read_to_string("/proc/loadavg") {
            value["load_average"] = json!(load
                .split_whitespace()
                .take(3)
                .filter_map(|s| s.parse::<f64>().ok())
                .collect::<Vec<_>>());
        }
    }
    Ok(value)
}
fn bytes(path: &Path) -> Result<u64, String> {
    let mut total = 0u64;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            continue;
        }
        total = total.saturating_add(if kind.is_dir() {
            bytes(&entry.path())?
        } else {
            entry.metadata().map_err(|e| e.to_string())?.len()
        });
    }
    Ok(total)
}
