//! Repository-wide FIFO, independent of the lock held during checkout publication.
use super::*;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    run: PathBuf,
    branch: String,
    candidate: String,
}

fn common(root: &Path) -> Result<PathBuf, String> {
    let path = PathBuf::from(git(root, &["rev-parse", "--git-common-dir"])?);
    Ok(if path.is_absolute() {
        path
    } else {
        root.join(path)
    })
}

fn read(path: &Path) -> Result<Vec<Entry>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(err),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(err(error)),
    }
}

fn cancelled(entry: &Entry) -> Result<bool, String> {
    if !entry.run.is_dir() {
        return Ok(true);
    }
    if entry
        .run
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "native-runs")
    {
        let data = entry
            .run
            .parent()
            .and_then(Path::parent)
            .ok_or("发布排队目录无效")?;
        let id = entry.run.file_name().ok_or("发布排队编号无效")?;
        let control = crate::control::read_control(
            data.join("native-control")
                .join(format!("{}.json", id.to_string_lossy())),
        )
        .map_err(err)?;
        return Ok(matches!(
            control,
            Some(crate::control::ControlAction::Pause | crate::control::ControlAction::Stop)
        ));
    }
    Ok(false)
}

fn update<T>(
    root: &Path,
    apply: impl FnOnce(&mut Vec<Entry>) -> Result<T, String>,
) -> Result<T, String> {
    let common = common(root)?;
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(common.join("auto-monitor-publication-queue.lock"))
        .map_err(err)?;
    lock.lock().map_err(err)?;
    let path = common.join("auto-monitor-publication-queue.json");
    let mut entries = read(&path)?;
    let mut retained = Vec::new();
    for entry in entries.drain(..) {
        // A checkout intent must recover before its queue reservation is released.
        let published = git(
            root,
            &[
                "merge-base",
                "--is-ancestor",
                &entry.candidate,
                &format!("refs/heads/{}", entry.branch),
            ],
        )
        .is_ok();
        if entry.run.join(JOURNAL).exists() || (!cancelled(&entry)? && !published) {
            retained.push(entry);
        }
    }
    let result = apply(&mut retained)?;
    save_json(&path, &retained).map_err(err)?;
    Ok(result)
}

pub(super) fn enter(
    root: &Path,
    run: &Path,
    branch: &str,
    candidate: &str,
) -> Result<bool, String> {
    let run = run.canonicalize().map_err(err)?;
    update(root, |entries| {
        if let Some(entry) = entries.iter_mut().find(|entry| entry.run == run) {
            entry.branch = branch.into();
            entry.candidate = candidate.into();
        } else {
            if entries.len() >= 256 {
                return Err("同仓库发布队列已满，原审核仍保留".into());
            }
            entries.push(Entry {
                run: run.clone(),
                branch: branch.into(),
                candidate: candidate.into(),
            });
        }
        Ok(entries.first().is_some_and(|entry| entry.run == run))
    })
}

pub(super) fn ready(root: &Path, run: &Path) -> Result<bool, String> {
    let run = run.canonicalize().map_err(err)?;
    update(root, |entries| {
        Ok(entries.first().is_none_or(|entry| entry.run == run))
    })
}

pub(super) fn leave(root: &Path, run: &Path) -> Result<(), String> {
    let run = run.canonicalize().map_err(err)?;
    update(root, |entries| {
        entries.retain(|entry| entry.run != run);
        Ok(())
    })
}

pub(super) fn status(root: &Path, run: &Path) -> Result<Value, String> {
    let run = run.canonicalize().map_err(err)?;
    let entries = read(&common(root)?.join("auto-monitor-publication-queue.json"))?;
    Ok(
        json!({"entries":entries,"position":entries.iter().position(|entry| entry.run == run).map(|index| index+1)}),
    )
}
