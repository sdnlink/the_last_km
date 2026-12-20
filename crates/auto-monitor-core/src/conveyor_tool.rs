// AM-CONTRACT STRICT3: 用可信本机配置执行隔离检查，记录候选、退出码和日志，再交投递入口消费结果。
use super::{Role, Stage};
use crate::execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolInput {
    task_id: String,
    parent_id: String,
    workspace: PathBuf,
    timeout_seconds: u64,
    commands: Vec<Check>,
    #[serde(default)]
    affected_tasks: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    id: String,
    program: PathBuf,
    args: Vec<String>,
}

pub(super) fn execute(directory: &Path, input: &Value) -> Result<Value, String> {
    if super::watchdog::held(directory) {
        return Err("Watchdog 已挂起工具执行，请核对 watchdog/hold.json".into());
    }
    let input: ToolInput =
        serde_json::from_value(input.clone()).map_err(|error| error.to_string())?;
    let state = super::journal::read(directory)?;
    let delivery = super::ready(&state)
        .into_iter()
        .find(|delivery| delivery.task_id == input.task_id)
        .filter(|delivery| {
            delivery.reply_to == Some(input.parent_id.as_str())
                && matches!(
                    delivery.stage,
                    Stage::Checks | Stage::Tests | Stage::Regression
                )
        })
        .ok_or("当前投递不是待核对的工具检查，或 parent_id 已过期")?;
    if state.schema_version != Some(1)
        || !(1..=3600).contains(&input.timeout_seconds)
        || input.commands.is_empty()
        || input.commands.len() > 40
    {
        return Err("需要新版流程、1–3600 秒时限、1–40 个固定检查命令".into());
    }
    if delivery.stage == Stage::Regression {
        super::affected(&state, &json!({"affected_tasks":input.affected_tasks}))?;
    }
    let mut ids = BTreeSet::new();
    if input.commands.iter().any(|check| {
        check.id.trim().is_empty() || !ids.insert(&check.id) || !check.program.is_absolute()
    }) {
        return Err("检查须使用不同的非空编号和已配置的绝对程序路径".into());
    }
    let workspace = input
        .workspace
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let root = directory
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if root.starts_with(&workspace) {
        return Err("检查日志目录须独立于候选工作树".into());
    }
    let clock = jiff::Timestamp::now();
    let msg_id = format!(
        "tool-{}-{}-{}",
        clock.as_nanosecond(),
        std::process::id(),
        state.messages
    );
    let run = root.join("tool-results").join(&msg_id);
    let scratch = run.join("scratch");
    fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;
    let index = run.join("candidate.index");
    let tree = crate::agent_workflow::candidate_tree(&workspace, &index)?;
    let position = state
        .position(&input.task_id)
        .expect("待投递工具阶段具有状态");
    if delivery.stage != Stage::Regression && position.candidate.as_deref() != Some(&tree) {
        return Err("当前候选树与 Worker 提交的 candidate 不一致".into());
    }
    let git = |args: &[&str]| -> Result<Vec<u8>, String> {
        let output = crate::execution::background_command("git")
            .args(args)
            .current_dir(&workspace)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(crate::diagnostic_redaction::redact(
                &String::from_utf8_lossy(&output.stderr),
            ));
        }
        Ok(output.stdout)
    };
    if delivery.stage == Stage::Regression
        && (git(&["branch", "--show-current"])? != b"main\n"
            || git(&["rev-parse", "HEAD^{tree}"])? != format!("{tree}\n").as_bytes())
    {
        return Err("集成回归须在干净的 main 工作树执行".into());
    }
    let mut failures = Vec::new();
    let mut results = Vec::new();
    if delivery.stage == Stage::Checks {
        let changed = git(&[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-z",
            "-r",
            "HEAD",
            &tree,
        ])?;
        let names = std::str::from_utf8(&changed).map_err(|error| error.to_string())?;
        let outside: Vec<_> = names
            .split_terminator('\0')
            .filter(|path| !position.files_touched.contains(*path))
            .collect();
        let log = run.join("scope.log");
        fs::write(
            &log,
            crate::diagnostic_redaction::redact(&names.replace('\0', "\n")),
        )
        .map_err(|error| error.to_string())?;
        if !outside.is_empty() {
            failures.push(json!({"id":"files_touched","severity":"BLOCKER","status":"OPEN","location":log,"desc":"候选 diff 超出详细设计文件范围","suggestion":"恢复当前派单范围外修改"}));
        }
        results.push(json!({"id":"files_touched","exit_code":if outside.is_empty() {0} else {1},"stdout":log,"stderr":log}));
    }
    let count = if failures.is_empty() {
        input.commands.len()
    } else {
        0
    };
    for (number, check) in input.commands.iter().take(count).enumerate() {
        let started = std::time::Instant::now();
        let mut args = vec![
            "-i".into(),
            "PATH=/usr/bin:/bin".into(),
            format!("TMPDIR={}", scratch.display()).into(),
        ];
        args.push(check.program.as_os_str().into());
        args.extend(check.args.iter().map(Into::into));
        let mut request = ExecutionRequest {
            program: "/usr/bin/env".into(),
            args,
            cwd: workspace.clone(),
            environment: vec![],
        };
        let _guard = crate::native_isolation::isolate_conveyor_check(&mut request, &scratch)?;
        let stop = || super::watchdog::held(&root);
        let options = ExecutionTimeouts {
            turn_timeout: Duration::from_secs(input.timeout_seconds),
            idle_timeout: Duration::ZERO,
        }
        .with_stop_request(&stop)
        .with_output_limit(2 * 1024 * 1024);
        let result =
            run_with_limits(&request, options, |_| {}).map_err(|error| error.to_string())?;
        let stdout = run.join(format!("{number:03}.stdout"));
        let stderr = run.join(format!("{number:03}.stderr"));
        for (path, output) in [(&stdout, &result.stdout), (&stderr, &result.stderr)] {
            fs::write(
                path,
                crate::diagnostic_redaction::redact(&String::from_utf8_lossy(output)),
            )
            .map_err(|error| error.to_string())?;
        }
        if !result.status.success() || result.interruption.is_some() {
            failures.push(json!({"id":check.id,"severity":"BLOCKER","status":"OPEN","location":stderr,"desc":"独立命令检查未通过","suggestion":"核对该命令保存的 stdout 和 stderr"}));
        }
        results.push(
            json!({"id":check.id,"exit_code":result.status.code(),"stdout":stdout,"stderr":stderr,
            "elapsed_ms":started.elapsed().as_millis(),"interruption":result.interruption}),
        );
    }
    if super::watchdog::held(&root) {
        return Err("Watchdog 已挂起工具执行，保留已经采集的日志".into());
    }
    if crate::agent_workflow::candidate_tree(&workspace, &index)? != tree {
        return Err("检查期间候选树发生变化，保留原始检查日志".into());
    }
    let verdict = if failures.is_empty() {
        "PASS"
    } else {
        "REJECT"
    };
    let to = match (delivery.stage, verdict) {
        (Stage::Checks, "PASS") => Some("tool"),
        (Stage::Tests | Stage::Regression, "PASS") => Some("reviewer"),
        (Stage::Regression, _) => None,
        _ => Some("worker"),
    };
    let raw = json!({"schema_version":1,"msg_id":msg_id,"task_id":input.task_id,"parent_id":input.parent_id,
        "stage":delivery.stage,"from":"tool","to":to,"round":position.round.saturating_add(1),"verdict":verdict,
        "issues":failures,"payload":{"candidate":tree,"results":results,"affected_tasks":input.affected_tasks},"ts":clock.to_string()}).to_string();
    let report = super::message(&raw)?;
    super::journal::append(&root, Role::Tool, &raw, &report).map(|state| super::snapshot(&state))
}
