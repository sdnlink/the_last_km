#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
// AM-CONTRACT WINDOW_RUN: 窗口尺寸持久化。输入沿签名，保留普通逻辑尺寸与最大化状态，关闭和退出原子保存，损坏回默认并报告错误，不影响任务生命周期。验收WINDOW1、WINDOW2

#[cfg(feature = "desktop-acceptance")]
mod acceptance;
mod session;
mod updater;
mod window_state;

use std::{ffi::OsStr, fs::File, path::PathBuf, process::ExitCode};

use auto_monitor_core::{
    console_session::CreateTask,
    native_lifecycle::{DesktopReadiness, ExitIntent, Lifecycle},
};
use serde_json::Value;
use session::Session;
use tauri::{Emitter, Manager, State, WebviewWindow};

const USAGE: &str = "Usage: auto-monitor-desktop [--task-file <path>]... [--module-config <path>] [--data-dir <path>] [--health-bind <loopback-ip:port>]\n\
    Headless: auto-monitor-desktop doctor [--data-dir <path>] [--task <id>] [--file <path>]\n\
    The optional trusted JSON configuration is an array of {task_id, module_id, program, args, cwd}.\n\
    Use absolute program and cwd paths and separate args as an array of strings.";

#[tauri::command]
fn desktop_ready(
    readiness: State<'_, DesktopReadiness>,
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<(), String> {
    if window.label() != "main" || !window.is_visible().map_err(|e| e.to_string())? {
        return Err("主窗口尚未显示，不能确认桌面就绪".into());
    }
    if session.is_shutting_down() {
        return Err("桌面正在退出，不能确认就绪".into());
    }
    readiness.set(true);
    Ok(())
}

#[tauri::command]
fn list_tasks(session: State<'_, Session>) -> Vec<Value> {
    session.list_tasks()
}

#[tauri::command]
async fn clipboard_image(window: WebviewWindow) -> Result<tauri::ipc::Response, String> {
    #[cfg(target_os = "linux")]
    {
        let (sender, mut receiver) = tauri::async_runtime::channel::<Result<Vec<u8>, String>>(1);
        let clipboard_window = window.clone();
        window
            .run_on_main_thread(move || {
                if clipboard_window.label() != "main"
                    || !clipboard_window.is_focused().unwrap_or(false)
                {
                    return;
                }
                gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).request_image(
                    move |_, image| {
                        let result = image.map_or_else(
                            || Ok(Vec::new()),
                            |image| {
                                let bytes = image
                                    .save_to_bufferv("png", &[])
                                    .map_err(|error| format!("无法读取剪贴板图片：{error}"))?;
                                if bytes.len() > 10 * 1024 * 1024 {
                                    return Err("剪贴板图片不得超过 10 MiB".into());
                                }
                                Ok(bytes)
                            },
                        );
                        let _ = sender.try_send(result);
                    },
                );
            })
            .map_err(|error| error.to_string())?;
        let bytes = receiver.recv().await.transpose()?.unwrap_or_default();
        Ok(tauri::ipc::Response::new(bytes))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = window;
        Ok(tauri::ipc::Response::new(Vec::<u8>::new()))
    }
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
    let mut health_address = None;
    while let Some(flag) = args.next() {
        let mut path = || {
            args.next()
                .filter(|value| !value.to_string_lossy().starts_with("--"))
                .map(PathBuf::from)
                .ok_or_else(|| format!("missing path for {}", flag.to_string_lossy()))
        };
        if flag == "--resume-interrupted" {
            resume_interrupted = true;
        } else if flag == "--health-bind" && health_address.is_none() {
            health_address = Some(
                path()?
                    .to_string_lossy()
                    .parse::<std::net::SocketAddr>()
                    .map_err(|e| e.to_string())?,
            );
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
    let lifecycle = Lifecycle::from_environment()?;
    if health_address.is_some() && lifecycle.is_none() {
        return Err("桌面健康监听仅用于 Guardian 管理的实例".into());
    }
    let readiness = DesktopReadiness::default();
    let _health = match (health_address, &lifecycle) {
        (Some(address), Some(lifecycle)) => Some(readiness.listen(address, lifecycle)?),
        _ => None,
    };
    let modules = match config {
        Some(path) => {
            let file = File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            serde_json::from_reader(file).map_err(|error| format!("{}: {error}", path.display()))?
        }
        None => Vec::new(),
    };
    let directory = match data_dir {
        Some(directory) => directory,
        None => auto_monitor_core::paths::data_dir()?.join("native"),
    };
    let session = Session::open(&directory, &tasks, modules)?;
    let window_path = directory.join("window-state.json");
    let window_state = std::sync::Arc::new(std::sync::Mutex::new(window_state::WindowState::load(
        &window_path,
    )));
    let setup_state = window_state.clone();
    let event_state = window_state.clone();
    let event_path = window_path.clone();
    let shutdown_session = session.clone();
    let resume_session = session.clone();
    let builder = tauri::Builder::default()
        .setup(move |app| {
            #[cfg(feature = "desktop-acceptance")]
            {
                use tauri::Manager;
                app.add_capability(r#"{"identifier":"ci-acceptance","local":true,"webviews":["main"],"permissions":["allow-acceptance-report"]}"#)?;
            }
            let saved = setup_state.lock().unwrap().clone();
            let monitor = app.primary_monitor()?;
            let (width, height) = monitor.map(|monitor| {
                let area = monitor.work_area().size.to_logical::<f64>(monitor.scale_factor());
                (saved.width.min(area.width), saved.height.min(area.height))
            }).unwrap_or((saved.width, saved.height));
            tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                .inner_size(width, height)
                .maximized(saved.maximized)
                // WebView2 runs document initialization scripts in subframes as well.
                // Keep the public app API out of project pages. Tauri's origin ACL
                // independently restricts all native commands to the app origin.
                .initialization_script_for_all_frames(
                    "if (window !== window.top) { delete window.__TAURI__; }",
                )
                .build()?;
            Ok(())
        })
        .on_window_event(move |window, event| {
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Resized(_) | tauri::WindowEvent::CloseRequested { .. }) {
                if let Some(window) = window.get_webview_window("main") {
                    let mut state = event_state.lock().unwrap();
                    if let Err(error) = state.capture(&window) { eprintln!("无法读取窗口尺寸：{error}"); }
                    if matches!(event, tauri::WindowEvent::CloseRequested { .. }) { state.save(&event_path); }
                }
            }
        })
        .manage(session)
        .manage(readiness.clone())
        .on_page_load({
            let readiness = readiness.clone();
            move |webview, payload| {
                if webview.label() == "main"
                    && payload.event() == tauri::webview::PageLoadEvent::Started
                {
                    readiness.set(false);
                }
                #[cfg(feature = "desktop-acceptance")]
                acceptance::loaded(webview, payload);
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_tasks,
            desktop_ready,
            clipboard_image,
            start_module,
            create_task,
            task_action,
            module_logs,
            task_operation,
            service_operation,
            updater::check_update,
            updater::install_update
        ]);
    #[cfg(feature = "desktop-acceptance")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        list_tasks,
        desktop_ready,
        clipboard_image,
        start_module,
        create_task,
        task_action,
        module_logs,
        task_operation,
        service_operation,
        updater::check_update,
        updater::install_update,
        acceptance::acceptance_report
    ]);
    let app = builder
        .build(tauri::generate_context!())
        .map_err(|error| error.to_string())?;
    let resume_handle = app.handle().clone();
    let emit = move |event| {
        let _ = resume_handle.emit("module-update", event);
    };
    let resumed = if resume_interrupted {
        resume_session.resume_interrupted(emit)
    } else {
        resume_session.resume_managed_interrupted(emit)
    };
    if let Err(error) = resumed {
        eprintln!("部分中断任务未能恢复：{error}");
    }
    let app_handle = app.handle().clone();
    let _controls = resume_session.control_listener(move |event| {
        let _ = app_handle.emit("module-update", event);
    });
    let exiting = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let intent = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let listener = lifecycle
        .as_ref()
        .map(|lifecycle| {
            let lifecycle = lifecycle.clone();
            let app = app.handle().clone();
            let exiting = exiting.clone();
            let intent = intent.clone();
            lifecycle.register("desktop")?;
            Ok::<_, String>(std::thread::spawn(move || {
                while !exiting.load(std::sync::atomic::Ordering::Acquire) {
                    match lifecycle.request() {
                        Ok(Some(action)) => {
                            intent.store(
                                action == ExitIntent::Restart,
                                std::sync::atomic::Ordering::Release,
                            );
                            app.exit(0);
                            break;
                        }
                        Ok(None) => {}
                        Err(error) => {
                            eprintln!("{error}");
                            break;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }))
        })
        .transpose()?;
    app.run(move |handle, event| {
        if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
            let mut state = window_state.lock().unwrap();
            if let Some(window) = handle.get_webview_window("main") {
                if let Err(error) = state.capture(&window) {
                    eprintln!("无法读取窗口尺寸：{error}");
                }
            }
            state.save(&window_path);
            readiness.set(false);
            let action = if intent.load(std::sync::atomic::Ordering::Acquire) {
                ExitIntent::Restart
            } else {
                ExitIntent::Stop
            };
            let result = if action == ExitIntent::Restart {
                shutdown_session.prepare_restart()
            } else {
                shutdown_session.shutdown()
            };
            if let Some(lifecycle) = &lifecycle {
                if let Err(error) = lifecycle.acknowledge(action, &result) {
                    eprintln!("{error}");
                }
            }
            if let Err(error) = result {
                eprintln!("{error}");
            }
        }
    });
    exiting.store(true, std::sync::atomic::Ordering::Release);
    if let Some(listener) = listener {
        listener.join().map_err(|_| "桌面退出交接监听异常结束")?;
    }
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
