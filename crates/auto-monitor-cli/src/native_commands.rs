use auto_monitor_core::console_session::Session;
use serde_json::{json, Value};
use std::{collections::BTreeMap, ffi::OsString, fs, path::PathBuf};

pub fn run(args: &[OsString]) -> Result<i32, String> {
    let action = args[0].to_str().ok_or("命令编码无效")?;
    let mut values = BTreeMap::new();
    let mut plan_only = false;
    let mut evidence_roots = Vec::new();
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].to_str().ok_or("参数编码无效")?;
        if flag == "--plan-only" {
            if action != "evolve" || plan_only {
                return Err("--plan-only 仅能在 evolve 中使用一次".into());
            }
            plan_only = true;
            index += 1;
            continue;
        }
        if flag == "--evidence-root" {
            if action != "evolve" || evidence_roots.len() >= 16 {
                return Err("--evidence-root 仅用于 evolve，最多提供 16 个目录".into());
            }
            evidence_roots.push(
                args.get(index + 1)
                    .and_then(|v| v.to_str())
                    .ok_or("缺少历史故障目录")?,
            );
            index += 2;
            continue;
        }
        if ![
            "--data-dir",
            "--task",
            "--file",
            "--iterations",
            "--interval-ms",
            "--cycles",
        ]
        .contains(&flag)
        {
            return Err(format!("未知参数：{flag}"));
        }
        let value = args
            .get(index + 1)
            .and_then(|v| v.to_str())
            .ok_or("缺少参数值")?;
        if values.insert(flag, value).is_some() {
            return Err("参数重复".into());
        }
        index += 2;
    }
    if action != "watch"
        && (values.contains_key("--iterations") || values.contains_key("--interval-ms"))
    {
        return Err("观察参数只能用于 watch".into());
    }
    if action != "evolve" && values.contains_key("--cycles") {
        return Err("演进轮数只能用于 evolve".into());
    }
    let directory = values
        .get("--data-dir")
        .map(PathBuf::from)
        .map(Ok)
        .unwrap_or_else(|| auto_monitor_core::paths::data_dir().map(|p| p.join("native")))?;
    let task = || {
        values
            .get("--task")
            .copied()
            .ok_or("缺少 --task".to_string())
    };
    let payload = || -> Result<Value, String> {
        if let Some(file) = values.get("--file") {
            serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())
        } else {
            Ok(json!({}))
        }
    };
    let snapshot = || -> Result<Value, String> {
        let mut tasks = Session::inspect(&directory)?;
        if let Some(task) = values.get("--task") {
            let rows = tasks.as_array_mut().ok_or("任务清单格式无效")?;
            rows.retain(|row| row["id"] == *task);
            if rows.is_empty() {
                return Err(format!("任务不存在：{task}"));
            }
        }
        Ok(tasks)
    };
    let result = match action {
        "history-evaluate" => {
            let id = task()?;
            if id.is_empty() || id.len() > 64 || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte)) {
                return Err("任务编号无效".into());
            }
            auto_monitor_core::history_evaluation::evaluate(&directory.join("native-runs").join(id))?
        }
        "agents-installations" => {
            auto_monitor_core::agent_installation::inspect(&directory, &payload()?)?
        }
        "agents-install" => {
            let session = Session::open(&directory, &[], vec![])?;
            let initial = session.service_operation("agents-install", payload()?)?;
            let id = initial["id"].as_str().ok_or("安装编号缺失")?;
            let mut previous = String::new();
            loop {
                let result = session.service_operation("agents-installations", json!({}))?;
                let job = result["jobs"]
                    .as_array()
                    .and_then(|rows| rows.iter().find(|row| row["id"] == id))
                    .ok_or("安装记录缺失")?;
                let text = job.to_string();
                if text != previous {
                    println!("{text}");
                    previous = text;
                }
                if !matches!(job["status"].as_str(), Some("queued" | "running")) {
                    return Ok(if job["status"] == "succeeded" { 0 } else { 1 });
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
        "mcp" => {
            let input = payload()?;
            let action = input["action"].as_str().unwrap_or("mcp-settings");
            fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
            auto_monitor_core::mcp::service(&directory, action, &input)?
        }
        "watch" => {
            let interval = values
                .get("--interval-ms")
                .unwrap_or(&"1000")
                .parse::<u64>()
                .ok()
                .filter(|n| *n >= 100 && *n <= 60000)
                .ok_or("刷新间隔须为 100–60000 毫秒")?;
            let iterations = values
                .get("--iterations")
                .map(|n| n.parse::<u64>())
                .transpose()
                .map_err(|_| "观察次数须为正整数")?;
            if iterations == Some(0) {
                return Err("观察次数须大于零".into());
            }
            let mut previous = String::new();
            let mut count = 0u64;
            loop {
                let snapshot = serde_json::to_string(&snapshot()?).map_err(|e| e.to_string())?;
                if snapshot != previous {
                    println!("{snapshot}");
                    previous = snapshot;
                }
                count += 1;
                if iterations.is_some_and(|limit| count >= limit) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(interval));
            }
            return Ok(0);
        }
        "resources" => auto_monitor_core::native_resources::snapshot(&directory)?,
        "retention-settings" | "retention-preview" | "retention-apply" => {
            let mut input = payload()?;
            if let Some(task) = values.get("--task") {
                input
                    .as_object_mut()
                    .ok_or("保留策略请求须为对象")?
                    .insert("task_id".into(), json!(task));
            }
            if action == "retention-preview" {
                auto_monitor_core::native_retention::preview(&directory, &input)?
            } else if action == "retention-settings"
                && input.get("policy").is_none()
                && input.get("inherit").is_none()
            {
                if let Some(id) = values.get("--task") {
                    auto_monitor_core::native_retention::inspect_settings(&directory, id)?
                } else {
                    auto_monitor_core::native_retention::settings(&directory, &input)?
                }
            } else {
                let session = Session::open(&directory, &[], vec![])?;
                if let Some(id) = values.get("--task") {
                    session.task_operation(id, action, input)?
                } else {
                    session.service_operation(action, input)?
                }
            }
        }
        "status" | "runs" => snapshot()?,
        "pause" | "stop" | "continue" => {
            Session::request_control(&directory, task()?, action)?;
            if action == "continue" {
                match Session::open(&directory, &[], vec![]) {
                    Ok(session) => {
                        if session.tasks().iter().any(|row| {
                            row.id == task().unwrap()
                                && row.status == auto_monitor_core::RunStatus::Succeeded
                        }) {
                            println!("{}", json!(session.list_tasks()));
                            return Ok(0);
                        }
                        session
                            .start_task(task()?, |_| {})?
                            .join()
                            .map_err(|_| "原生任务恢复线程异常退出")?;
                        let succeeded = session.tasks().iter().any(|row| {
                            row.id == task().unwrap()
                                && row.status == auto_monitor_core::RunStatus::Succeeded
                        });
                        println!("{}", json!(session.list_tasks()));
                        return Ok(if succeeded { 0 } else { 1 });
                    }
                    Err(error) if error.starts_with("任务目录正由其他进程使用") => {}
                    Err(error) => return Err(error),
                }
            }
            json!({"requested":action,"task":task()?})
        }
        "history" | "cleanup" => {
            let input = payload()?;
            let operation = if action == "history" && input.get("operation").is_some() {
                "audit-history"
            } else {
                action
            };
            if operation == "audit-history" && input["apply"] != true {
                Session::inspect_history(&directory, task()?, operation, &input)?
            } else {
                let session = Session::open(&directory, &[], vec![])?;
                session.task_operation(task()?, operation, input)?
            }
        }
        "doctor" => auto_monitor_core::native_doctor::command(&args[1..])?,
        "experience" | "acceptance-scan" | "acceptance-preflight" | "supervision" => {
            let session = Session::open(&directory, &[], vec![])?;
            session.service_operation(action, {
                let mut value = payload()?;
                if action == "supervision" {
                    if let Some(task) = values.get("--task") {
                        value
                            .as_object_mut()
                            .ok_or("巡检操作须为对象")?
                            .insert("task_id".into(), json!(task));
                    }
                }
                value
            })?
        }
        "evolve" => {
            let cycles = values
                .get("--cycles")
                .unwrap_or(&"1")
                .parse::<u64>()
                .map_err(|_| "演进轮数无效")?;
            let mut input = payload()?;
            if !evidence_roots.is_empty() {
                let object = input.as_object_mut().ok_or("演进配置须为对象")?;
                let roots = object
                    .entry("evidence_roots")
                    .or_insert(json!([]))
                    .as_array_mut()
                    .ok_or("历史故障目录须为列表")?;
                roots.extend(evidence_roots.iter().map(|root| json!(root)));
            }
            let result = if plan_only {
                auto_monitor_core::native_evolution::plan(&directory, input, cycles)?
            } else {
                auto_monitor_core::native_evolution::run(&directory, input, cycles)?
            };
            let complete = plan_only || result["status"] == "completed";
            println!(
                "{}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
            return Ok(if complete { 0 } else { 1 });
        }
        "selftest" => {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "auto-monitor-selftest-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir(&root).map_err(|e| e.to_string())?;
            let tested = (|| -> Result<bool, String> {
                let session = Session::open(&root.join("state"), &[], vec![])?;
                let input=serde_json::from_value(json!({"name":"原生命令与持久化检查","modules":[{"name":"版本检查","program":std::env::current_exe().map_err(|e|e.to_string())?,"args":["--version"],"cwd":root}]})).map_err(|e|e.to_string())?;
                let created = session.create_task(input)?;
                let id = created["id"].as_str().unwrap();
                session
                    .start_task(id, |_| {})?
                    .join()
                    .map_err(|_| "检查线程失败")?;
                let passed = session.tasks()[0].status == auto_monitor_core::RunStatus::Succeeded;
                drop(session);
                let reopened = Session::open(&root.join("state"), &[], vec![])?;
                Ok(passed && reopened.tasks()[0].status == auto_monitor_core::RunStatus::Succeeded)
            })();
            fs::remove_dir_all(&root).map_err(|e| e.to_string())?;
            let passed = tested?;
            println!(
                "{}",
                json!({"passed":passed,"scope":"native command, persistence and reopen","remote_model_calls":0})
            );
            return Ok(if passed { 0 } else { 1 });
        }
        _ => return Err("未知原生命令".into()),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
    );
    Ok(0)
}
