//! Preview-bound, reversible maintenance of this run's audit refs. Code branches stay intact.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct VerifyDirectory(PathBuf);
impl Drop for VerifyDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn bundle(directory: &Path, name: &str, head: &str) -> PathBuf {
    directory
        .join("git-audit-archives")
        .join(name)
        .join(format!("{head}.bundle"))
}
pub(super) fn verify(directory: &Path, root: &Path, path: &Path) -> Result<(), String> {
    safe_path(path)?;
    let info = fs::metadata(path).map_err(err)?;
    if !info.is_file() {
        return Err("审计归档不是普通文件".into());
    }
    output(
        root,
        &["bundle", "verify", path.to_str().ok_or("归档路径编码无效")?],
        None,
    )?;
    let temporary = directory.join(format!(
        "audit-verify-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    safe_path(&temporary)?;
    fs::create_dir(&temporary).map_err(err)?;
    let guard = VerifyDirectory(temporary);
    output(
        &guard.0,
        &["init", "--bare", "--template=", "--quiet"],
        None,
    )?;
    output(
        &guard.0,
        &[
            "bundle",
            "unbundle",
            path.to_str().ok_or("归档路径编码无效")?,
        ],
        None,
    )?;
    Ok(())
}
fn archived(directory: &Path, name: &str, repo: &AuditRepository) -> Result<PathBuf, String> {
    let archive = repo.archive.as_ref().ok_or("没有已保存的审计归档")?;
    let path = bundle(directory, name, &archive.head);
    safe_path(&path)?;
    if file_hash(&path)? != archive.sha256 {
        return Err("审计归档摘要不匹配，保留现有引用".into());
    }
    Ok(path)
}
fn checked_out(root: &Path, reference: &str) -> Result<bool, String> {
    Ok(output(root, &["worktree", "list", "--porcelain"], None)?
        .lines()
        .any(|line| line == format!("branch {reference}")))
}
fn archive(
    directory: &Path,
    state: &WorkflowState,
    name: &str,
    saved: &mut AuditIndex,
) -> Result<(), String> {
    let repo = saved.repositories.get(name).ok_or("缺少审计索引")?.clone();
    let root = state.repository(name)?.source_root;
    let current = ref_head(&root, &repo.reference)?;
    if current.as_deref() != Some(&repo.head) && !(current.is_none() && repo.archive.is_some()) {
        return Err("审计引用已变化，不能归档".into());
    }
    if checked_out(&root, &repo.reference)? {
        return Err("审计引用仍被工作副本使用，请先切换该工作副本".into());
    }
    if repo.reference != references(directory, name).0 {
        return Err("请先迁移旧审计分支，再归档".into());
    }
    let path = bundle(directory, name, &repo.head);
    safe_path(&path)?;
    if repo.archive.is_none() {
        fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
        if path.exists() {
            verify(directory, &root, &path)?;
        } else {
            let temp = path.with_extension("bundle.tmp");
            safe_path(&temp)?;
            if temp.exists() {
                return Err("上次归档暂存文件仍在，请核对后再继续".into());
            }
            let created = output(
                &root,
                &[
                    "bundle",
                    "create",
                    temp.to_str().ok_or("归档路径编码无效")?,
                    &repo.reference,
                ],
                None,
            );
            if let Err(error) = created {
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
            if let Err(error) = verify(directory, &root, &temp) {
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&temp)
                .map_err(err)?
                .sync_all()
                .map_err(err)?;
            fs::rename(&temp, &path).map_err(err)?;
        }
        let heads = output(
            &root,
            &[
                "bundle",
                "list-heads",
                path.to_str().ok_or("归档路径编码无效")?,
            ],
            None,
        )?;
        if !heads
            .lines()
            .any(|s| s == format!("{} {}", repo.head, repo.reference))
        {
            return Err("归档不属于当前审计引用".into());
        }
        saved.repositories.get_mut(name).unwrap().archive = Some(Archive {
            head: repo.head.clone(),
            sha256: file_hash(&path)?,
            at: now(),
        });
        save_json(&directory.join(INDEX), saved).map_err(err)?;
    } else {
        archived(directory, name, &repo)?;
        verify(directory, &root, &path)?;
    }
    // The durable archive/index precede compare-and-delete. Retry can finish an interrupted deletion.
    if current.is_some() {
        output(
            &root,
            &["update-ref", "-d", &repo.reference, &repo.head],
            None,
        )?;
    }
    Ok(())
}
fn restore(
    directory: &Path,
    state: &WorkflowState,
    name: &str,
    saved: &mut AuditIndex,
) -> Result<(), String> {
    let repo = saved.repositories.get(name).ok_or("缺少审计索引")?.clone();
    let root = state.repository(name)?.source_root;
    let path = archived(directory, name, &repo)?;
    verify(directory, &root, &path)?;
    let heads = output(
        &root,
        &[
            "bundle",
            "list-heads",
            path.to_str().ok_or("归档路径编码无效")?,
        ],
        None,
    )?;
    if !heads
        .lines()
        .any(|s| s == format!("{} {}", repo.head, repo.reference))
    {
        return Err("归档不属于当前审计引用".into());
    }
    let actual = ref_head(&root, &repo.reference)?;
    if actual.as_ref().is_some_and(|head| *head != repo.head) {
        return Err("审计引用已被外部修改，不覆盖现有引用".into());
    }
    output(
        &root,
        &[
            "bundle",
            "unbundle",
            path.to_str().ok_or("归档路径编码无效")?,
        ],
        None,
    )?;
    if actual.is_none() {
        output(
            &root,
            &[
                "update-ref",
                &repo.reference,
                &repo.head,
                &"0".repeat(repo.head.len()),
            ],
            None,
        )?;
    }
    saved.repositories.get_mut(name).unwrap().archive = None;
    save_json(&directory.join(INDEX), saved).map_err(err)
}
fn migrate(
    directory: &Path,
    state: &WorkflowState,
    name: &str,
    saved: &mut AuditIndex,
) -> Result<(), String> {
    let repo = saved.repositories.get(name).ok_or("缺少审计索引")?.clone();
    let root = state.repository(name)?.source_root;
    let (current, old) = references(directory, name);
    if checked_out(&root, &old)? {
        return Err("旧审计分支仍被工作副本使用，请先切换该工作副本".into());
    }
    let source = ref_head(&root, &old)?;
    let target = ref_head(&root, &current)?;
    if source.as_ref().is_some_and(|s| *s != repo.head)
        || target.as_ref().is_some_and(|s| *s != repo.head)
        || source.is_none() && target.is_none()
    {
        return Err("审计引用已变化或缺失，不能迁移".into());
    }
    // New pin and metadata are durable before deleting the old branch. Each step is repeatable.
    if target.is_none() {
        output(
            &root,
            &[
                "update-ref",
                &current,
                &repo.head,
                &"0".repeat(repo.head.len()),
            ],
            None,
        )?;
    }
    saved.repositories.get_mut(name).unwrap().reference = current;
    save_json(&directory.join(INDEX), saved).map_err(err)?;
    if source.is_some() {
        output(&root, &["update-ref", "-d", &old, &repo.head], None)?;
    }
    Ok(())
}
pub(super) fn operate(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    request: &Value,
) -> Result<Value, String> {
    let operation = request["operation"].as_str().unwrap_or("list");
    if !["list", "migrate", "cleanup", "restore"].contains(&operation) {
        return Err("审计操作须为 list、migrate、cleanup 或 restore".into());
    }
    let apply = request["apply"].as_bool().unwrap_or(false);
    if apply && operation == "list" {
        return Err("审计列表为只读操作".into());
    }
    if apply {
        recover(directory, state)?;
    }
    let mut saved = index(directory, state)?;
    let mut rows = Vec::new();
    let pending = directory.join("merge-transaction.json").exists()
        || directory.join("source-publication.json").exists()
        || directory.join("conflict-transaction.json").exists()
        || directory.join(TRANSACTION).exists()
        || state.pending.is_some()
        || state.merge_verification.is_some()
        || directory.join("input-update.json").exists()
        || directory.join("report-update.json").exists();
    for (name, repo) in &saved.repositories {
        let root = state.repository(name)?.source_root;
        let (current, old) = references(directory, name);
        let actual = ref_head(&root, &repo.reference)?;
        let old_head = ref_head(&root, &old)?;
        let new_head = ref_head(&root, &current)?;
        let changed = [&actual, &old_head, &new_head]
            .iter()
            .any(|s| s.as_ref().is_some_and(|s| s != &repo.head));
        let in_use = checked_out(&root, &old)?;
        let eligible = !changed
            && !pending
            && !in_use
            && match operation {
                "cleanup" => {
                    checkpoint.phase == RunPhase::Done
                        && repo.reference == current
                        && actual.is_some()
                }
                "restore" => repo.archive.is_some(),
                "migrate" => repo.reference == old || old_head.is_some(),
                _ => false,
            };
        rows.push(json!({"repository":name,"reference":repo.reference,"head":repo.head,"actual_head":actual,"old_head":old_head,"hidden_head":new_head,"records":repo.records.len(),"archive":repo.archive,"status":if changed{"changed"}else if actual.is_some(){"live"}else if repo.archive.is_some(){"archived"}else{"missing"},"selected":eligible,"reason":if changed{"审计引用已变化"}else if pending{"当前仍有待接收报告或恢复事务"}else if in_use{"旧审计分支被工作副本使用"}else if operation=="cleanup"&&checkpoint.phase!=RunPhase::Done{"任务尚未完成，保留审计引用"}else if eligible{"可执行"}else{"无需处理"}}));
    }
    let revision = digest(
        json!([
            operation,
            saved,
            state.binding,
            state.calls,
            checkpoint.phase,
            state.pending,
            rows
        ])
        .to_string()
        .as_bytes(),
    );
    if apply && request["revision"] != revision {
        return Err("审计记录或任务状态已变化，请重新预览后执行".into());
    }
    let mut errors = Vec::new();
    let mut applied = Vec::new();
    if apply {
        safe_path(&directory.join(INDEX))?;
        for row in &rows {
            if row["selected"] != true {
                continue;
            }
            let name = row["repository"].as_str().unwrap();
            let result = match operation {
                "migrate" => migrate(directory, state, name, &mut saved),
                "cleanup" => archive(directory, state, name, &mut saved),
                "restore" => restore(directory, state, name, &mut saved),
                _ => unreachable!(),
            };
            match result {
                Ok(()) => applied.push(name.to_owned()),
                Err(error) => errors.push(json!({"repository":name,"error":error})),
            }
        }
    }
    Ok(
        json!({"at":now(),"operation":operation,"applied":apply,"revision":revision,"repositories":rows,"changed_repositories":applied,"errors":errors,"business_branches_changed":false,"evidence_retained":true}),
    )
}
