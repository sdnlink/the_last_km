#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(feature = "desktop-acceptance")]
mod acceptance;
mod session;

use std::{ffi::OsStr, fs::File, path::PathBuf, process::ExitCode};

use auto_monitor_core::console_session::CreateTask;
use serde_json::Value;
use session::Session;
use tauri::{Emitter, State, WebviewWindow};

const USAGE: &str = "Usage: auto-monitor-desktop [--task-file <path>]... [--module-config <path>] [--data-dir <path>]\n\
    Headless: auto-monitor-desktop doctor [--data-dir <path>] [--task <id>] [--file <path>]\n\
    The optional trusted JSON configuration is an array of {task_id, module_id, program, args, cwd}.\n\
    Use absolute program and cwd paths and separate args as an array of strings.";

#[tauri::command]
fn list_tasks(session: State<'_, Session>) -> Vec<Value> {
    session.list_tasks()
}

#[tauri::command]
async fn create_task(session: State<'_, Session>, input: CreateTask) -> Result<Value, String> {
    let session = session.inner().clone();
    tauri::async_runtime::spawn_blocking(move || session.create_task(input))
        .await
        .map_err(|error| format!("任务创建线程异常退出：{error}"))?
}

#[tauri::command]
fn task_action(
    session: State<'_, Session>,
    window: WebviewWindow,
    task_id: String,
    action: String,
) -> Result<(), String> {
    match action.as_str() {
        "start" | "resume" => {
            session.start_task(&task_id, move |update| {
                if let Err(error) = window.emit_to(window.label(), "module-update", update) {
                    eprintln!("module-update: {error}");
                }
            })?;
            Ok(())
        }
        "pause" | "stop" => session.control_task(&task_id, &action),
        _ => Err("未知任务操作".into()),
    }
}

#[tauri::command]
async fn task_operation(
    session: State<'_, Session>,
    task_id: String,
    action: String,
    payload: Value,
) -> Result<Value, String> {
    let session = session.inner().clone();
    tauri::async_runtime::spawn_blocking(move || session.task_operation(&task_id, &action, payload))
        .await
        .map_err(|error| format!("任务操作线程异常退出：{error}"))?
}

#[tauri::command]
async fn service_operation(
    session: State<'_, Session>,
    action: String,
    payload: Value,
) -> Result<Value, String> {
    let session = session.inner().clone();
    tauri::async_runtime::spawn_blocking(move || session.service_operation(&action, payload))
        .await
        .map_err(|error| format!("服务操作线程异常退出：{error}"))?
}

#[tauri::command]
fn module_logs(
    session: State<'_, Session>,
    task_id: String,
    module_id: String,
) -> Result<Value, String> {
    session.module_logs(&task_id, &module_id)
}

#[tauri::command]
fn start_module(
    session: State<'_, Session>,
    window: WebviewWindow,
    task_id: String,
    module_id: String,
) -> Result<(), String> {
    session.start_module(&task_id, &module_id, move |update| {
        if let Err(error) = window.emit_to(window.label(), "module-update", update) {
            eprintln!("module-update: {error}");
        }
    })?;
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|arg| arg == "watch") {
        args.next();
        let snapshot =
            auto_monitor_core::native_supervision::watch_once(&args.collect::<Vec<_>>())?;
        println!(
            "{}",
            serde_json::to_string(&snapshot).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if args.peek().is_some_and(|arg| arg == "doctor") {
        args.next();
        let result = auto_monitor_core::native_doctor::command(&args.collect::<Vec<_>>())?;
        println!(
            "{}",
            serde_json::to_string(&result).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if args
        .peek()
        .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        println!("{USAGE}");
        return Ok(());
    }
    let mut tasks = Vec::new();
    let mut config = None;
    let mut data_dir = None;
    let mut resume_interrupted = false;
    while let Some(flag) = args.next() {
        let mut path = || {
            args.next()
                .filter(|value| !value.to_string_lossy().starts_with("--"))
                .map(PathBuf::from)
                .ok_or_else(|| format!("missing path for {}", flag.to_string_lossy()))
        };
        if flag == "--resume-interrupted" {
            resume_interrupted = true;
        } else if flag == OsStr::new("--task-file") {
            tasks.push(path()?);
        } else if flag == OsStr::new("--data-dir") && data_dir.is_none() {
            data_dir = Some(path()?);
        } else if flag == OsStr::new("--module-config") && config.is_none() {
            config = Some(path()?);
        } else {
            return Err(format!("unexpected argument: {}", flag.to_string_lossy()));
        }
    }
    let modules = match config {
        Some(path) => {
            let file = File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            serde_json::from_reader(file).map_err(|error| format!("{}: {error}", path.display()))?
        }
        None => Vec::new(),
    };
    let session = match data_dir {
        Some(directory) => Session::open(&directory, &tasks, modules)?,
        None => {
            let directory = auto_monitor_core::paths::data_dir()?.join("native");
            Session::open(&directory, &tasks, modules)?
        }
    };
    let shutdown_session = session.clone();
    let resume_session = session.clone();
    let builder =
        tauri::Builder::default()
            .manage(session)
            .invoke_handler(tauri::generate_handler![
                list_tasks,
                start_module,
                create_task,
                task_action,
                module_logs,
                task_operation,
                service_operation
            ]);
    #[cfg(feature = "desktop-acceptance")]
    let builder = builder
        .invoke_handler(tauri::generate_handler![
            list_tasks,
            start_module,
            create_task,
            task_action,
            module_logs,
            task_operation,
            service_operation,
            acceptance::acceptance_report
        ])
        .on_page_load(acceptance::loaded).setup(|app|{use tauri::Manager;app.add_capability(r#"{"identifier":"ci-acceptance","local":true,"webviews":["main"],"permissions":["allow-acceptance-report"]}"#)?;Ok(())});
    let app = builder
        .build(tauri::generate_context!())
        .map_err(|error| error.to_string())?;
    if resume_interrupted {
        let app_handle = app.handle().clone();
        resume_session.resume_interrupted(move |event| {
            let _ = app_handle.emit("module-update", event);
        })?;
    }
    let app_handle = app.handle().clone();
    let _controls = resume_session.control_listener(move |event| {
        let _ = app_handle.emit("module-update", event);
    });
    app.run(move |_, event| {
        if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
            if let Err(error) = shutdown_session.shutdown() {
                eprintln!("{error}");
            }
        }
    });
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}\n{USAGE}");
        #[cfg(windows)]
        {
            if std::env::args_os().len() == 1 {
                // GUI-subsystem programs have no terminal on double-click; keep startup
                // failures visible without creating a console or requiring a CLI.
                #[link(name = "user32")]
                extern "system" {
                    fn MessageBoxW(
                        window: *mut std::ffi::c_void,
                        text: *const u16,
                        title: *const u16,
                        kind: u32,
                    ) -> i32;
                }
                let text: Vec<u16> = format!("Auto Monitor 启动失败：\n{error}")
                    .encode_utf16()
                    .chain(Some(0))
                    .collect();
                let title: Vec<u16> = "Auto Monitor".encode_utf16().chain(Some(0)).collect();
                unsafe {
                    MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
                }
            }
        }

        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
