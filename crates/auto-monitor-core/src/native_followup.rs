use crate::{
    agent_workflow::{self, git, WorkflowState},
    run_checkpoint::RunBinding,
    storage::save_json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};

const FILE: &str = "recovery-followup.json";
const MAX_TEMPLATE_BYTES: usize = 1024 * 1024;

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Followup {
    enabled: bool,
    rule: Option<Rule>,
    last_intervention: Option<Intervention>,
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Rule {
    source_root: PathBuf,
    template: String,
    target: String,
    blob: String,
    saved_at: String,
}

#[derive(Deserialize, Serialize)]
struct Intervention {
    binding: RunBinding,
    wait_key: String,
    call: u64,
    condition: String,
    template: String,
    target: String,
    blob: String,
    rule_saved_at: String,
    at: String,
    status: InterventionStatus,
    error: Option<String>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum InterventionStatus {
    Applying,
    Restored,
    Failed,
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn read(directory: &Path) -> Result<Followup, String> {
    let path = directory.join(FILE);
    match fs::symlink_metadata(&path) {
        Ok(info) if info.is_file() && info.len() <= 64 * 1024 => {
            serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)
        }
        Ok(_) => Err("持续跟踪记录须为不超过 64 KiB 的普通文件".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Followup::default()),
        Err(error) => Err(err(error)),
    }
}

pub(crate) fn status(directory: &Path) -> Value {
    match read(directory) {
        Ok(followup) => json!(followup),
        Err(error) => json!({"error": error}),
    }
}

fn filename(name: Option<&str>) -> Result<&str, String> {
    let name = name.unwrap_or_default();
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if name.is_empty()
        || name.len() > 128
        || name.ends_with('.')
        || name.eq_ignore_ascii_case(".git")
        || name.eq_ignore_ascii_case(".gitignore")
        || name.eq_ignore_ascii_case(".gitattributes")
        || ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
    {
        return Err(
            "模板和目标须为主项目根目录下的文件名，可用字母、数字、点、横线和下划线".into(),
        );
    }
    Ok(name)
}

fn repo_root(state: &WorkflowState) -> Result<PathBuf, String> {
    if state.directory_project.is_some() {
        return Err("配置恢复需要 Git 项目".into());
    }
    let root = state.repository("main")?.source_root;
    let canonical = root.canonicalize().map_err(err)?;
    let top = git(&root, &["rev-parse", "--show-toplevel"])?;
    if root.ancestors().any(Path::is_symlink)
        || Path::new(&top).canonicalize().map_err(err)? != canonical
    {
        return Err("主项目须为实际 Git 根目录".into());
    }
    Ok(canonical)
}

fn template_blob(root: &Path, template: &str) -> Result<String, String> {
    let entry = git(root, &["ls-tree", "HEAD", "--", template])?;
    let mut fields = entry.split_ascii_whitespace();
    if !matches!(fields.next(), Some("100644" | "100755")) || fields.next() != Some("blob") {
        return Err("模板须为当前提交中的普通文件".into());
    }
    let blob = fields.next().ok_or("无法读取模板版本")?;
    let size = git(root, &["cat-file", "-s", blob])?
        .parse::<usize>()
        .map_err(err)?;
    if size > MAX_TEMPLATE_BYTES {
        return Err("模板文件不得超过 1 MiB".into());
    }
    Ok(blob.to_owned())
}

fn git_raw(root: &Path, args: &[&str]) -> Result<Output, String> {
    let mut command = crate::execution::background_command("git");
    crate::execution::restore_desktop_environment(&mut command);
    command
        .arg("-C")
        .arg(crate::paths::external_path(root))
        .args(args)
        .output()
        .map_err(err)
}

fn check_target(root: &Path, target: &str) -> Result<(), String> {
    let pathspec = format!(":(icase,literal){target}");
    if !git(root, &["ls-files", "--", &pathspec])?.is_empty()
        || !git(root, &["ls-tree", "HEAD", "--", target])?.is_empty()
        || !git_raw(root, &["check-ignore", "--quiet", "--", target])?
            .status
            .success()
    {
        return Err("目标须为 Git 已忽略且未跟踪的本地配置".into());
    }
    Ok(())
}

pub(crate) fn operate(directory: &Path, payload: &Value) -> Result<Value, String> {
    let mut followup = read(directory)?;
    match payload["action"].as_str() {
        None if payload.as_object().is_some_and(|object| object.is_empty()) => {
            return Ok(json!(followup))
        }
        Some("disable") if payload.as_object().is_some_and(|object| object.len() == 1) => {
            followup.enabled = false;
        }
        Some("save") if payload.as_object().is_some_and(|object| object.len() == 3) => {
            let template = filename(payload["template"].as_str())?;
            let target = filename(payload["target"].as_str())?;
            if template.eq_ignore_ascii_case(target) {
                return Err("模板和目标须为不同文件".into());
            }
            let root = repo_root(&agent_workflow::read(directory)?)?;
            let blob = template_blob(&root, template)?;
            check_target(&root, target)?;
            followup.rule = Some(Rule {
                source_root: root,
                template: template.into(),
                target: target.into(),
                blob,
                saved_at: jiff::Timestamp::now().to_string(),
            });
            followup.enabled = true;
        }
        _ => return Err("持续跟踪操作须为查看、保存配置规则或关闭".into()),
    }
    save_json(&directory.join(FILE), &followup).map_err(err)?;
    Ok(json!(followup))
}

// Publish a complete file atomically and leave an existing destination untouched.
fn install(root: &Path, target: &str, bytes: &[u8]) -> Result<(), String> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let staging = root.join(format!(
        ".auto-monitor-recovery-{}-{sequence}.tmp",
        std::process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&staging).map_err(err)?;
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| fs::hard_link(&staging, root.join(target)));
    let cleanup = fs::remove_file(&staging);
    result.and(cleanup).map_err(err)
}

fn restore(state: &WorkflowState, rule: &Rule, missing: bool) -> Result<(), String> {
    let root = repo_root(state)?;
    let template = filename(Some(&rule.template))?;
    let target = filename(Some(&rule.target))?;
    if root != rule.source_root || template_blob(&root, template)? != rule.blob {
        return Err("主项目或已登记的模板版本已变化，请重新保存恢复规则".into());
    }
    check_target(&root, target)?;
    let output = git_raw(&root, &["cat-file", "blob", &rule.blob])?;
    if !output.status.success() || output.stdout.len() > MAX_TEMPLATE_BYTES {
        return Err("无法读取已登记的模板内容".into());
    }
    if missing {
        install(&root, target, &output.stdout)?;
    } else if !fs::symlink_metadata(root.join(target))
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() == output.stdout.len() as u64)
        || fs::read(root.join(target)).map_err(err)? != output.stdout
    {
        return Err("恢复中断后，现有目标与登记模板不一致".into());
    }
    Ok(())
}

pub(crate) fn on_path_wait(
    directory: &Path,
    state: &WorkflowState,
    path: &str,
    wait_key: &str,
    condition: &str,
    missing: bool,
) -> Result<bool, String> {
    // A damaged optional rule must not prevent the ordinary readiness probe.
    let Ok(mut followup) = read(directory) else {
        return Ok(false);
    };
    let Some(rule) = followup
        .rule
        .as_ref()
        .filter(|rule| followup.enabled && rule.target == path)
    else {
        return Ok(false);
    };
    let previous = followup
        .last_intervention
        .as_ref()
        .filter(|event| event.wait_key == wait_key && event.rule_saved_at == rule.saved_at);
    if previous.is_some_and(|event| event.status != InterventionStatus::Applying)
        || (!missing && previous.is_none())
    {
        return Ok(false);
    }
    followup.last_intervention = Some(Intervention {
        binding: state.binding.clone(),
        wait_key: wait_key.into(),
        call: state.calls,
        condition: condition.into(),
        template: rule.template.clone(),
        target: path.into(),
        blob: rule.blob.clone(),
        rule_saved_at: rule.saved_at.clone(),
        at: jiff::Timestamp::now().to_string(),
        status: InterventionStatus::Applying,
        error: None,
    });
    let file = directory.join(FILE);
    save_json(&file, &followup).map_err(err)?;
    let result = restore(state, rule, missing);
    let restored = result.is_ok();
    let event = followup
        .last_intervention
        .as_mut()
        .expect("intervention saved");
    event.status = if restored {
        InterventionStatus::Restored
    } else {
        InterventionStatus::Failed
    };
    event.error = result.err();
    save_json(&file, &followup).map_err(err)?;
    Ok(restored)
}
