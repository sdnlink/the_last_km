// AM-CONTRACT COMP-09: 让已安装 Python 调用任务服务的兼容创建协议。 验收 COMPAT1。
#[path = "native_commands.rs"]
mod native_commands;
#[path = "conveyor_commands.rs"]
mod conveyor_commands;
use auto_monitor_core::events::run_task_streaming;
use auto_monitor_core::execution::{ExecutionRequest, OutputStream};
use std::{ffi::OsString, io::Write};

const HELP: &str = "auto-monitor-cli\nUsage: auto-monitor-cli [--help] [--version]\n       auto-monitor-cli tasks <list|create|run|logs|detail|progress|history|pause|stop|directions|queue|queue-move|queue-remove|budget|roles|checks|resource-usage|cleanup|workspace-cleanup|cache-cleanup|archive|delete|delete-preview|delete-archive|archives|archive-detail|restore-task|report-draft|retry-report|replan-recovery|recovery-followup|plan-approval|approve-plan|approve-module|execution-settings|retention-settings|retention-preview|retention-apply|business-progress|git-record|audit-history|activate|rollback|publication-queue|history-evaluate|deployment-status|deployment-request|deployment-decide|deployment-apply|deployment-rollback> --data-dir <path> [--file <path>] [--task <id>] [--module <id>]\n       auto-monitor-cli mcp [--data-dir <path>] --file <operation.json>\n       auto-monitor-cli agents-install [--data-dir <path>] --file <operation.json>\n       auto-monitor-cli agents-installations [--data-dir <path>] [--file <filter.json>]\n       auto-monitor-cli providers [--settings <path>]\n       auto-monitor-cli <resources|retention-settings|retention-preview|retention-apply|status|runs|watch|pause|stop|continue|history|history-evaluate|cleanup|doctor|supervision|acceptance-scan|acceptance-preflight|experience|evolve|selftest> [--data-dir <path>] [--task <id>] [--file <path>]\n       auto-monitor-cli watch [--data-dir <path>] [--iterations <count>] [--interval-ms <100-60000>]\n       auto-monitor-cli evolve --file <task.json> [--data-dir <path>] [--cycles <1-100>] [--plan-only] [--evidence-root <path>]\n       auto-monitor-cli guard --state-dir <path> [--max-restarts <count>] [--restart-delay-ms <0-60000>] [--stop-timeout-ms <0-600000>] -- <program> [args...]\n       auto-monitor-cli run --task <id> --module <id> --cwd <path> -- <program> [args...]";

pub fn cli_run_command(args: Vec<OsString>) -> i32 {
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        println!("       auto-monitor-cli conveyor --help");
        return 0;
    }
    if args == ["--version"] {
        println!("auto-monitor-cli {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    let result = if args[0] == "guard" {
        auto_monitor_core::native_guardian::cli(&args[1..])
    } else if args[0] == "conveyor" {
        conveyor_commands::run(&args[1..])
    } else if args[0] == "tasks" {
        tasks_command(&args[1..])
    } else if args[0] == "providers" {
        providers_command(&args[1..])
    } else if args[0].to_str().is_some_and(|name| {
        [
            "mcp",
            "agents-install",
            "agents-installations",
            "resources",
            "retention-settings",
            "retention-preview",
            "retention-apply",
            "status",
            "runs",
            "watch",
            "pause",
            "stop",
            "continue",
            "history",
            "history-evaluate",
            "cleanup",
            "doctor",
            "supervision",
            "acceptance-scan",
            "acceptance-preflight",
            "experience",
            "evolve",
            "selftest",
        ]
        .contains(&name)
    }) {
        native_commands::run(&args)
    } else {
        run(args)
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}\n{HELP}");
            2
        }
    }
}

fn run(args: Vec<OsString>) -> Result<i32, String> {
    if args[0] != "run" {
        return Err("Unknown command".into());
    }
    let mut task = None;
    let mut module = None;
    let mut cwd = None;
    let mut i = 1;
    while i < args.len() && args[i] != "--" {
        let slot = match args[i].to_str() {
            Some("--task") => &mut task,
            Some("--module") => &mut module,
            Some("--cwd") => &mut cwd,
            _ => return Err("Unknown option".into()),
        };
        if slot.is_some() {
            return Err("Duplicate option".into());
        }
        i += 1;
        let value = args
            .get(i)
            .filter(|v| !v.is_empty() && *v != "--")
            .ok_or("Missing option value")?;
        *slot = Some(value.clone());
        i += 1;
    }
    let task = task
        .ok_or("Missing --task")?
        .into_string()
        .map_err(|_| "Invalid task ID")?;
    let module = module
        .ok_or("Missing --module")?
        .into_string()
        .map_err(|_| "Invalid module ID")?;
    let cwd = cwd.ok_or("Missing --cwd")?.into();
    if args.get(i).is_none() {
        return Err("Missing -- program separator".into());
    }
    i += 1;
    let program = args
        .get(i)
        .filter(|v| !v.is_empty())
        .ok_or("Missing program")?
        .into();
    let request = ExecutionRequest {
        program,
        args: args[i + 1..].to_vec(),
        cwd,
        environment: vec![],
    };
    let mut write_error = None;
    let result = run_task_streaming(&task, &module, &request, |event| {
        let result = match event.stream {
            OutputStream::Stdout => std::io::stdout()
                .write_all(&event.bytes)
                .and_then(|_| std::io::stdout().flush()),
            OutputStream::Stderr => std::io::stderr()
                .write_all(&event.bytes)
                .and_then(|_| std::io::stderr().flush()),
        };
        if let Err(error) = result {
            write_error = Some(error);
        }
    })
    .map_err(|e| e.to_string())?;
    if let Some(error) = write_error {
        return Err(format!("Output forwarding failed: {error}"));
    }
    // Signal termination has no portable normal exit code.
    Ok(result.status.code().unwrap_or(1))
}

fn providers_command(args: &[OsString]) -> Result<i32, String> {
    use auto_monitor_core::providers::{
        discover_providers, DiscoveryOptions, ProviderAvailability,
    };
    let mut options = DiscoveryOptions::from_environment();
    if !args.is_empty() {
        if args.len() != 2 || args[0] != "--settings" {
            return Err("Usage: providers [--settings <path>]".into());
        }
        options.settings_path = Some((&args[1]).into());
    }
    let providers = discover_providers(&options).map_err(|error| error.to_string())?;
    let view: serde_json::Map<_, _> = providers
        .into_iter()
        .map(|(id, availability)| {
            (
                id.into(),
                match availability {
                    ProviderAvailability::Available(path) => {
                        serde_json::json!({"available": true, "executable": path})
                    }
                    ProviderAvailability::Missing => serde_json::json!({"available": false}),
                },
            )
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&view).map_err(|error| error.to_string())?
    );
    Ok(0)
}

fn tasks_command(args: &[OsString]) -> Result<i32, String> {
    use auto_monitor_core::console_session::Session;
    use std::{collections::BTreeMap, path::PathBuf};
    let action = args
        .first()
        .and_then(|arg| arg.to_str())
        .ok_or("Missing tasks action")?;
    let mut options = BTreeMap::new();
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].to_str().ok_or("Invalid option")?;
        if !["--data-dir", "--file", "--task", "--module"].contains(&flag) {
            return Err(format!("Unknown option: {flag}"));
        }
        let value = args
            .get(i + 1)
            .filter(|value| !value.is_empty() && !value.to_string_lossy().starts_with("--"))
            .ok_or("Missing option value")?;
        if options.insert(flag, value).is_some() {
            return Err(format!("Duplicate option: {flag}"));
        }
        i += 2;
    }
    let allowed: &[&str] = match action {
        "list" | "archives" => &["--data-dir"],
        "create" | "compatibility-create" => &["--data-dir", "--file"],
        "run" => &["--data-dir", "--task"],
        "logs" => &["--data-dir", "--task", "--module"],
        "pause" | "stop" | "continue" | "detail" | "progress" | "history" | "delivery-manifest"
        | "resource-usage" | "cleanup" | "workspace-cleanup" | "archive" | "delete"
        | "resume-wait" | "rollback" | "archive-detail" | "restore-task" | "delete-archive"
        | "delete-preview" | "report-draft" | "business-progress" | "plan-approval"
        | "publication-queue" | "history-evaluate" | "deployment-status" => &["--data-dir", "--task"],
        "directions" | "queue" | "budget" | "roles" | "retry-report" | "replan-recovery" | "checks"
        | "recovery-followup" | "execution-settings" | "git-record" | "audit-history" | "queue-remove" | "queue-move"
        | "cache-cleanup" | "activate" | "log-history" | "read-log" | "export-log"
        | "retention-settings" | "retention-preview" | "retention-apply" | "approve-plan" | "approve-module"
        | "deployment-request" | "deployment-decide" | "deployment-apply" | "deployment-rollback" => {
            &["--data-dir", "--task", "--file"]
        }
        _ => return Err("Unknown tasks action".into()),
    };
    if options.keys().any(|flag| !allowed.contains(flag)) {
        return Err("Option is not valid for this tasks action".into());
    }
    let data_dir = match options.get("--data-dir") {
        Some(path) => PathBuf::from(path),
        None => auto_monitor_core::paths::data_dir()?.join("native"),
    };
    let value = |flag| {
        options
            .get(flag)
            .and_then(|value| value.to_str())
            .ok_or_else(|| format!("Missing or invalid {flag}"))
    };
    // Validate required options before opening or creating storage.
    match action {
        "create" | "compatibility-create" => {
            value("--file")?;
        }
        "run" => {
            value("--task")?;
        }
        "logs" => {
            value("--task")?;
            value("--module")?;
        }
        _ => {}
    }
    if ["pause", "stop", "continue"].contains(&action) {
        if action == "continue" {
            return native_commands::run(&[
                "continue".into(),
                "--data-dir".into(),
                data_dir.as_os_str().to_owned(),
                "--task".into(),
                value("--task")?.into(),
            ]);
        }
        Session::request_control(&data_dir, value("--task")?, action)?;
        println!("{}", serde_json::json!({"requested":action}));
        return Ok(0);
    }
    if ["retention-settings", "retention-preview", "retention-apply"].contains(&action) {
        let mut args = vec![
            action.into(),
            "--data-dir".into(),
            data_dir.as_os_str().to_owned(),
            "--task".into(),
            value("--task")?.into(),
        ];
        if let Some(file) = options.get("--file") {
            args.extend(["--file".into(), (*file).to_owned()]);
        }
        return native_commands::run(&args);
    }
    if action == "resource-usage" {
        println!(
            "{}",
            auto_monitor_core::native_quota::task_usage(&data_dir, value("--task")?)?
        );
        return Ok(0);
    }
    if ["business-progress", "git-record", "audit-history"].contains(&action) {
        let payload: serde_json::Value = if action == "business-progress" {
            serde_json::json!({})
        } else {
            serde_json::from_reader(
                std::fs::File::open(value("--file")?).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?
        };
        if payload["apply"] != true {
            println!(
                "{}",
                Session::inspect_history(&data_dir, value("--task")?, action, &payload)?
            );
            return Ok(0);
        }
    }
    if action == "recovery-followup" && !options.contains_key("--file") {
        let id = value("--task")?;
        let tasks = Session::inspect(&data_dir)?;
        let task = tasks
            .as_array()
            .and_then(|tasks| tasks.iter().find(|task| task["id"] == id))
            .ok_or("任务不存在")?;
        let followup = task
            .pointer("/workflow/recovery_followup")
            .ok_or("持续跟踪适用于原生 AI 任务")?;
        println!(
            "{}",
            serde_json::to_string_pretty(followup).map_err(|error| error.to_string())?
        );
        return Ok(0);
    }
    let session = match Session::open(&data_dir, &[], Vec::new()) {
        Ok(session) => session,
        Err(error)
            if ["directions", "queue"].contains(&action)
                && error.starts_with("任务目录正由其他进程使用：") =>
        {
            let payload = serde_json::from_reader(
                std::fs::File::open(value("--file")?).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            println!(
                "{}",
                Session::request_input(&data_dir, value("--task")?, action, payload)?
            );
            return Ok(0);
        }
        Err(error) => return Err(error),
    };
    let output = match action {
        "list" => serde_json::json!(session.list_tasks()),
        "create" => {
            let path = options["--file"];
            let input = serde_json::from_reader(
                std::fs::File::open(path).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            session.create_task(input)?
        }
        "compatibility-create" => {
            let input = serde_json::from_reader(
                std::fs::File::open(options["--file"]).map_err(|error| error.to_string())?,
            ).map_err(|error| error.to_string())?;
            session.service_operation(action, input)?
        }
        "run" => {
            let id = value("--task")?;
            session
                .start_task(id, |update| {
                    if let auto_monitor_core::console_session::ModuleEvent::Output {
                        stream,
                        bytes,
                    } = update.event
                    {
                        let result = if stream == "stdout" {
                            std::io::stdout()
                                .write_all(&bytes)
                                .and_then(|_| std::io::stdout().flush())
                        } else {
                            std::io::stderr()
                                .write_all(&bytes)
                                .and_then(|_| std::io::stderr().flush())
                        };
                        if let Err(error) = result {
                            eprintln!("Output forwarding failed: {error}");
                        }
                    }
                })?
                .join()
                .map_err(|_| "Task worker panicked")?;
            let success = session.tasks().iter().any(|task| {
                task.id == id && task.status == auto_monitor_core::RunStatus::Succeeded
            });
            return Ok(if success { 0 } else { 1 });
        }
        "archives" => session.service_operation("archives", serde_json::json!({}))?,
        "archive-detail" | "restore-task" | "delete-archive" | "delete-preview" => {
            session.service_operation(action, serde_json::json!({"task_id":value("--task")?}))?
        }
        "report-draft" | "plan-approval" | "publication-queue" | "history-evaluate" | "deployment-status" => {
            session.task_operation(value("--task")?, action, serde_json::json!({}))?
        }
        "logs" => session.module_logs(value("--task")?, value("--module")?)?,
        "detail" | "progress" | "business-progress" | "history" | "delivery-manifest"
        | "cleanup" | "workspace-cleanup" | "archive" | "delete" | "resume-wait" | "rollback" => {
            session.task_operation(value("--task")?, action, serde_json::json!({}))?
        }
        "directions" | "queue" | "budget" | "roles" | "retry-report" | "replan-recovery" | "checks"
        | "recovery-followup" | "execution-settings" | "git-record" | "audit-history" | "queue-remove" | "queue-move"
        | "cache-cleanup" | "activate" | "log-history" | "read-log" | "export-log"
        | "approve-plan" | "approve-module" | "deployment-request" | "deployment-decide" | "deployment-apply" | "deployment-rollback" => {
            let file = std::fs::File::open(value("--file")?).map_err(|e| e.to_string())?;
            let payload = serde_json::from_reader(file).map_err(|e| e.to_string())?;
            session.task_operation(value("--task")?, action, payload)?
        }
        _ => unreachable!(),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&output).map_err(|error| error.to_string())?
    );
    Ok(0)
}
