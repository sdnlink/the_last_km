//! Preserve declared deliverables before removing disposable worktrees.
use crate::{
    execution_evidence::{file_hash, Receipt},
    storage::save_json,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub original: PathBuf,
    pub sha256: String,
    pub path: PathBuf,
    pub repository: String,
}

pub(crate) fn read(directory: &Path) -> Result<Vec<Entry>, String> {
    let path = directory.join("artifact-archive.json");
    if !path.exists() {
        return Ok(vec![]);
    }
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
pub(crate) fn resolve(
    directory: &Path,
    entries: &[Entry],
    original: &Path,
    hash: &str,
) -> Option<PathBuf> {
    entries
        .iter()
        .find(|entry| {
            entry.original == original
                && entry.sha256 == hash
                && valid_entry(directory, entry)
                && file_hash(&entry.path).ok().as_deref() == Some(hash)
        })
        .map(|entry| entry.path.clone())
}
pub(crate) fn valid_entry(directory: &Path, entry: &Entry) -> bool {
    entry.sha256.len() == 64
        && entry.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        && entry.path == directory.join("artifacts").join(&entry.sha256)
        && !entry.path.ancestors().any(Path::is_symlink)
}

pub(crate) fn preserve(
    directory: &Path,
    receipts: &[Receipt],
    workspaces: &[PathBuf],
) -> Result<Vec<Entry>, String> {
    let mut entries = read(directory)?;
    let root = directory.join("artifacts");
    if root.ancestors().any(Path::is_symlink) {
        return Err("产物归档目录包含符号链接，保留原始产物".into());
    }
    for receipt in receipts {
        for (name, hash) in &receipt.artifacts {
            let original = Path::new(name);
            if original.starts_with(directory)
                && !workspaces
                    .iter()
                    .any(|workspace| original.starts_with(workspace))
            {
                continue;
            }
            if entries.iter().any(|entry| {
                entry.original == original
                    && entry.sha256 == *hash
                    && valid_entry(directory, entry)
                    && file_hash(&entry.path).ok().as_ref() == Some(hash)
            }) {
                continue;
            }
            // Historical outputs may already have been superseded by another build.
            // Retain their original hash; do not invent a copy of missing bytes.
            if file_hash(original).ok().as_ref() != Some(hash) {
                continue;
            }
            fs::create_dir_all(&root).map_err(|e| e.to_string())?;
            let destination = root.join(hash);
            if destination.exists() {
                if file_hash(&destination)? != *hash {
                    return Err("交付产物归档摘要不匹配，保留现场".into());
                }
            } else {
                let temporary = root.join(format!(".{hash}-{}.tmp", std::process::id()));
                let result = (|| -> Result<(), String> {
                    let mut input = fs::File::open(original).map_err(|e| e.to_string())?;
                    let mut output = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&temporary)
                        .map_err(|e| e.to_string())?;
                    let mut buffer = [0; 65536];
                    loop {
                        let count = input.read(&mut buffer).map_err(|e| e.to_string())?;
                        if count == 0 {
                            break;
                        }
                        output
                            .write_all(&buffer[..count])
                            .map_err(|e| e.to_string())?;
                    }
                    output.sync_all().map_err(|e| e.to_string())?;
                    fs::set_permissions(
                        &temporary,
                        input.metadata().map_err(|e| e.to_string())?.permissions(),
                    )
                    .map_err(|e| e.to_string())?;
                    drop(output);
                    if file_hash(&temporary)? != *hash {
                        return Err("归档过程中原始产物发生变化，保留工作副本".into());
                    }
                    fs::rename(&temporary, &destination).map_err(|e| e.to_string())?;
                    Ok(())
                })();
                if result.is_err() {
                    let _ = fs::remove_file(&temporary);
                }
                result?;
            }
            entries.push(Entry {
                original: original.into(),
                sha256: hash.clone(),
                path: destination,
                repository: receipt.repository_id.clone(),
            });
        }
    }
    #[cfg(unix)]
    if root.is_dir() {
        fs::File::open(&root)
            .and_then(|file| file.sync_all())
            .map_err(|e| e.to_string())?;
    }
    save_json(&directory.join("artifact-archive.json"), &entries).map_err(|e| e.to_string())?;
    Ok(entries)
}
