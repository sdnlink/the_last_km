//! Assignment checks and retained cumulative delivery diagnostics share exact Git trees.
use super::*;

// Legacy checkpoints may recover only the controller's first saved Worker input, never today's tree.
pub(in crate::agent_workflow) fn restore_baseline(directory: &Path, state: &WorkflowState, checkpoint: &mut RunCheckpoint) -> Result<(), String> {
    let Some(task) = checkpoint.next_pending() else { return Ok(()); };
    if !crate::development_sequence::preparing(task) { return Ok(()); }
    let Some(baseline) = checkpoint.receipts.get("/development/baseline") else { return Ok(()); };
    if baseline["task_id"] != task.id { return Ok(()); }
    if baseline["input_tree"].is_string() { return Ok(()); }
    if baseline["input_revision"] != checkpoint.binding.input_revision
        || &baseline["spec_version"] != crate::workflow_contract::version(checkpoint) {
        return Err("旧开发基线与当前派单版本不一致".into());
    }
    let mut turns = fs::read_dir(directory.join("turns")).map_err(err)?
        .map(|entry| entry.map(|entry| entry.path()).map_err(err)).collect::<Result<Vec<_>, _>>()?;
    turns.sort();
    for turn in turns {
        let file = turn.join("context.json");
        if !file.exists() { continue; }
        let metadata = fs::symlink_metadata(&file).map_err(err)?;
        if !metadata.is_file() || metadata.len() > 32 * 1024 * 1024 || file.ancestors().any(Path::is_symlink) {
            return Err("历史角色上下文不是有效普通文件或超过 32 MiB，不能恢复派单基线".into());
        }
        let bytes = fs::read(&file).map_err(err)?;
        let context: Value = serde_json::from_slice(&bytes).map_err(err)?;
        if context["stage"] != "execute" || context["task"]["id"] != task.id
            || context["binding"]["input_revision"] != checkpoint.binding.input_revision
            || context["repository_id"].as_str().unwrap_or("main") != state.active_repository { continue; }
        if context["report_template"]["spec_version"] != baseline["spec_version"] {
            return Err("首次派单上下文与开发基线的冻结版本不一致".into());
        }
        let input = context["input_tree"].as_str().filter(|tree| matches!(tree.len(), 40 | 64)
            && tree.bytes().all(|byte| byte.is_ascii_hexdigit())).ok_or("首次派单上下文缺少有效输入树")?;
        if git(&state.workspace, &["cat-file", "-t", input])? != "tree" {
            return Err("首次派单输入不是现有源码树".into());
        }
        let baseline = checkpoint.receipts.get_mut("/development/baseline").unwrap();
        baseline["input_tree"] = json!(input);
        baseline["recovered_from"] = json!({"context":file,"sha256":crate::execution_evidence::digest(&bytes)});
        return Ok(());
    }
    Err("缺少首次 Worker 历史上下文，保留候选并恢复重规划，不能重采基线".into())
}

// AM-CONTRACT PG1: 准备阶段只检查首次派单增量并保留累计问题；实施及验证仍检查累计交付。
pub(super) fn checks(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    task: &crate::run_checkpoint::RunTask,
    base: &str,
    candidate: &str,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    if !crate::development_sequence::preparing(task) {
        return Ok((evaluate(state, checkpoint, base, candidate, "cumulative")?, Vec::new()));
    }
    let baseline = &checkpoint.receipts.get("/development/baseline").cloned().unwrap_or(Value::Null);
    if baseline["task_id"] != task.id || baseline["input_revision"] != checkpoint.binding.input_revision
        || &baseline["spec_version"] != crate::workflow_contract::version(checkpoint)
        || baseline["repository"].as_str().unwrap_or("main") != state.active_repository
    {
        return Err("准备阶段检查缺少当前派单的原始基线，请保留候选并恢复重规划".into());
    }
    let input = baseline["input_tree"].as_str()
        .ok_or("准备阶段检查缺少首次 Worker 输入树，不能用当前候选重采基线")?;
    // Reuse the same authorization gate as Worker submit; diagnostics never grant writes.
    validate_scope(&state.workspace, input, candidate, task)?;
    Ok((evaluate(state, checkpoint, input, candidate, "assignment")?,
        evaluate(state, checkpoint, base, candidate, "cumulative")?))
}

fn evaluate(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    base: &str,
    candidate: &str,
    scope: &str,
) -> Result<Vec<Value>, String> {
    let diff = crate::execution::background_command("git")
        .current_dir(&state.workspace)
        .args(["diff", "--no-ext-diff", "--check", base, candidate, "--"])
        .output().map_err(err)?;
    if !matches!(diff.status.code(), Some(0 | 2)) {
        return Err(format!("无法检查候选差异：{}", String::from_utf8_lossy(&diff.stderr)));
    }
    let mut results = vec![json!({"check_id":"git-diff-check","base":base,"tree":candidate,"scope":scope,
        "exit_code":diff.status.code(),"passed":diff.status.success(),
        "detail":String::from_utf8_lossy(if diff.stdout.is_empty() {&diff.stderr} else {&diff.stdout}).chars().take(4000).collect::<String>()})];
    let approved = crate::workflow_contract::configuration::change_size(checkpoint)?;
    let limits = approved.map(|policy| (policy.max_files, policy.max_lines)).or(match state.config.development_kind {
        Some(DevelopmentKind::Bugfix) => Some((12, 400)),
        Some(DevelopmentKind::Refactor) => Some((24, 800)),
        _ => None,
    });
    if let Some((max_files, max_lines)) = limits {
        let output = git(&state.workspace, &["diff", "--no-ext-diff", "--numstat", base, candidate, "--"])?;
        let (mut files, mut lines) = (0u64, 0u64);
        for row in output.lines() {
            files = files.saturating_add(1);
            for count in row.splitn(3, '\t').take(2) {
                lines = lines.saturating_add(count.parse::<u64>().unwrap_or(u64::MAX));
            }
        }
        results.push(json!({"check_id":"change-size","base":base,"tree":candidate,"scope":scope,
            "files":files,"lines":lines,"max_files":max_files,"max_lines":max_lines,
            "passed":files<=max_files&&lines<=max_lines,
            "detail":format!("候选修改 {files} 个文件、{lines} 行，当前上限为 {max_files} 个文件、{max_lines} 行")}));
    }
    Ok(results)
}

#[cfg(test)]
#[path = "candidate_gates_tests.rs"]
mod tests;
