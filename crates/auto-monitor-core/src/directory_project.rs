//! Ordinary project folders use private version snapshots, never a .git in the user's folder.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub struct DirectoryProject {
    pub path: PathBuf,
    pub baseline: BTreeMap<PathBuf, String>,
}
fn excluded(path: &Path) -> bool {
    path.components().any(|part| {
        matches!(
            part.as_os_str().to_str(),
            Some(
                ".git"
                    | "target"
                    | "node_modules"
                    | ".auto-monitor"
                    | ".worker-execution"
                    | ".worker-cache"
                    | "__pycache__"
            )
        )
    })
}
fn inventory(
    root: &Path,
    relative: &Path,
    files: &mut BTreeMap<PathBuf, String>,
    limit: &mut u64,
) -> Result<(), String> {
    for entry in fs::read_dir(root.join(relative)).map_err(err)? {
        let entry = entry.map_err(err)?;
        let path = relative.join(entry.file_name());
        if excluded(&path) {
            continue;
        }
        let meta = fs::symlink_metadata(entry.path()).map_err(err)?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "普通目录快照暂不支持符号链接，请移除或改用 Git 仓库：{}",
                entry.path().display()
            ));
        }
        if meta.is_dir() {
            inventory(root, &path, files, limit)?;
        } else if meta.is_file() {
            *limit = limit
                .checked_sub(meta.len())
                .ok_or("项目文件超过任务存储上限，请清理产物后重试")?;
            files.insert(path, crate::execution_evidence::file_hash(&entry.path())?);
        } else {
            return Err(format!(
                "项目目录中有不支持的特殊文件：{}",
                entry.path().display()
            ));
        }
    }
    Ok(())
}
pub(super) fn prepare(
    directory: &Path,
    config: &mut AgentTask,
) -> Result<DirectoryProject, String> {
    let original = config.cwd.canonicalize().map_err(err)?;
    if original.join(".skills-marketplace-update-state").is_file()
        && (original.join("file-history").is_dir() || original.join("ide-acp").is_dir())
    {
        return Err(format!(
            "选中的目录是 CodeBuddy 数据目录，包含会话历史和插件缓存。请重新选择要开发的项目目录。当前目录：{}",
            crate::paths::external_path(&original).display()
        ));
    }
    // Do not recursively snapshot the task's own journals.
    if directory.starts_with(&original) {
        return Err("普通目录任务的数据目录须放在所选项目目录之外".into());
    }
    let mut baseline = BTreeMap::new();
    let mut limit = config.max_storage_mb.saturating_mul(1024 * 1024) / 3;
    inventory(&original, Path::new(""), &mut baseline, &mut limit)?;
    fs::create_dir_all(directory.parent().ok_or("任务数据目录无效")?).map_err(err)?;
    fs::create_dir(directory).map_err(err)?;
    config.cwd = match create_snapshot(directory, &original, &baseline) {
        Ok(source) => source,
        Err(error) => {
            if let Err(cleanup) = fs::remove_dir_all(directory) {
                return Err(format!(
                    "{error}\n无法清理未完成的任务快照 {}：{cleanup}",
                    crate::paths::external_path(directory).display()
                ));
            }
            return Err(error);
        }
    };
    config.auto_merge = true;
    Ok(DirectoryProject {
        path: original,
        baseline,
    })
}

fn create_snapshot(
    directory: &Path,
    original: &Path,
    baseline: &BTreeMap<PathBuf, String>,
) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    let source = directory.join("directory-source");
    fs::create_dir(&source).map_err(err)?;
    for path in baseline.keys() {
        let target = source.join(path);
        fs::create_dir_all(target.parent().unwrap()).map_err(err)?;
        fs::copy(original.join(path), target).map_err(err)?;
    }
    git(&source, &["init", "-b", "main"])?;
    git(&source, &["config", "--local", "core.autocrlf", "false"])?;
    #[cfg(windows)]
    git(&source, &["config", "--local", "core.longpaths", "true"])?;
    git(&source, &["config", "user.name", "Auto Monitor"])?;
    git(&source, &["config", "user.email", "auto-monitor@localhost"])?;
    let data = directory.parent().and_then(Path::parent).ok_or("任务数据目录无效")?;
    let seeded = crate::native_project_history::seed(data, original, &source)?;
    // Include ignored source files in the private snapshot as well.
    git(&source, &["add", "--all", "--force"])?;
    if seeded && git(&source, &["diff", "--cached", "--name-only"])?.is_empty() {
        return Ok(source);
    }
    git(
        &source,
        &[
            "-c",
            "commit.gpgSign=false",
            "commit",
            "--allow-empty",
            "-m",
            "保存普通目录任务的初始快照",
        ],
    )?;
    Ok(source)
}
fn checked_path(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative.is_absolute()
        || relative
            .components()
            .any(|p| !matches!(p, std::path::Component::Normal(_)))
        || excluded(relative)
    {
        return Err("目录交付路径无效".into());
    }
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "目录交付路径已变为符号链接，保留候选：{}",
                    current.display()
                ))
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(err(e)),
        }
    }
    Ok(current)
}
/// Check all changes before touching the user's files. Replaying after a crash is idempotent.
pub(super) fn publish(directory: &Path, state: &mut WorkflowState) -> Result<(), String> {
    if state.active_repository != "main" {
        return Ok(());
    }
    let Some(project) = state.directory_project.as_ref() else {
        return Ok(());
    };
    if project.path.canonicalize().map_err(err)? != project.path {
        return Err("项目目录位置已变化，保留候选等待恢复".into());
    }
    let data = directory.parent().and_then(Path::parent).ok_or("任务数据目录无效")?;
    let history = crate::native_project_history::publication(data, &project.path)?;
    let mut next = BTreeMap::new();
    let mut limit = state.config.max_storage_mb.saturating_mul(1024 * 1024);
    inventory(state.source_root(), Path::new(""), &mut next, &mut limit)?;
    let paths: std::collections::BTreeSet<_> = project
        .baseline
        .keys()
        .chain(next.keys())
        .cloned()
        .collect();
    let mut changes = Vec::new();
    for relative in paths {
        let old = project.baseline.get(&relative);
        let new = next.get(&relative);
        if old == new {
            continue;
        }
        let target = checked_path(&project.path, &relative)?;
        let actual = match fs::symlink_metadata(&target) {
            Ok(meta) if meta.is_file() => Some(crate::execution_evidence::file_hash(&target)?),
            Ok(_) => return Err(format!("项目路径类型已变化：{}", target.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(err(e)),
        };
        if actual.as_ref() != old && actual.as_ref() != new {
            return Err(format!(
                "文件已被外部修改，未覆盖你的改动。请核对后恢复任务：{}",
                target.display()
            ));
        }
        if actual.as_ref() != new {
            changes.push((relative, target, new.is_some()));
        }
    }
    for (relative, target, exists) in changes {
        if exists {
            fs::create_dir_all(target.parent().unwrap()).map_err(err)?;
            fs::copy(state.source_root().join(relative), &target).map_err(err)?;
        } else {
            fs::remove_file(target).map_err(err)?;
        }
    }
    history.record(state.source_root())?;
    state.directory_project.as_mut().unwrap().baseline = next;
    persist(directory, state)
}
