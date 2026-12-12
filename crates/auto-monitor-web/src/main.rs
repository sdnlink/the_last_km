mod http;

use std::{ffi::OsStr, fs::File, net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc};

use auto_monitor_core::{
    console_session::{ModuleConfig, Session},
    native_lifecycle::{ExitIntent, Lifecycle},
};
use tokio::net::TcpListener;
use tokio::sync::broadcast;

const USAGE: &str = "Usage: auto-monitor-web [--bind <loopback-ip:port>] [--task-file <path>]... [--module-config <path>] [--data-dir <path>]";

async fn run() -> Result<(), String> {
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
    if args
        .peek()
        .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        println!("{USAGE}");
        return Ok(());
    }

    let mut bind = None;
    let mut paths = Vec::new();
    let mut module_config = None;
    let mut data_dir = None;
    let mut resume_interrupted = false;
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .filter(|arg| !arg.to_string_lossy().starts_with("--"))
                .ok_or_else(|| format!("missing value for {}", flag.to_string_lossy()))
        };
        if flag == "--resume-interrupted" {
            resume_interrupted = true;
        } else if flag == "--bind" && bind.is_none() {
            bind = Some(
                value()?
                    .to_string_lossy()
                    .parse::<SocketAddr>()
                    .map_err(|error| format!("invalid --bind: {error}"))?,
            );
        } else if flag == OsStr::new("--task-file") {
            paths.push(PathBuf::from(value()?));
        } else if flag == OsStr::new("--data-dir") && data_dir.is_none() {
            data_dir = Some(PathBuf::from(value()?));
        } else if flag == OsStr::new("--module-config") && module_config.is_none() {
            module_config = Some(PathBuf::from(value()?));
        } else {
            return Err(format!("unexpected argument: {}", flag.to_string_lossy()));
        }
    }

    let bind = bind.unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 8080)));
    if !bind.ip().is_loopback() {
        return Err("--bind must use a loopback IP address".into());
    }
    let modules = match module_config {
        Some(path) => {
            let file = File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            serde_json::from_reader::<_, Vec<ModuleConfig>>(file)
                .map_err(|error| format!("{}: {error}", path.display()))?
        }
        None => Vec::new(),
    };
    let session = Arc::new(match data_dir {
        Some(directory) => Session::open(&directory, &paths, modules)?,
        None => Session::load(&paths, modules)?,
    });
    let listener = TcpListener::bind(bind)
        .await
        .map_err(|error| format!("cannot bind {bind}: {error}"))?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    println!("Listening on http://{address}");
    let (updates, _) = broadcast::channel(2048);
    let resume_sender = updates.clone();
    let emit = move |event| {
        let _ = resume_sender.send(event);
    };
    let resumed = if resume_interrupted {
        session.resume_interrupted(emit)
    } else {
        session.resume_managed_interrupted(emit)
    };
    if let Err(error) = resumed {
        eprintln!("部分中断任务未能恢复：{error}");
    }
    let sender = updates.clone();
    let _controls = session.control_listener(move |event| {
        let _ = sender.send(event);
    });
    let lifecycle = Lifecycle::from_environment()?;
    if let Some(lifecycle) = &lifecycle {
        lifecycle.register("web")?;
    }
    let shutdown_session = session.clone();
    axum::serve(listener, http::router(address, session, updates))
        .with_graceful_shutdown(async move {
            let cooperative=async {
                loop {
                    if let Some(lifecycle)=&lifecycle {
                        match lifecycle.request(){Ok(Some(intent))=>break intent,Ok(None)=>{},Err(error)=>{eprintln!("{error}");break ExitIntent::Stop;}}
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            };
            #[cfg(unix)]
            let intent={
                let mut terminate =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                        .expect("register termination handler");
                tokio::select! {_=tokio::signal::ctrl_c()=>ExitIntent::Stop,_=terminate.recv()=>ExitIntent::Stop,intent=cooperative=>intent}
            };
            #[cfg(not(unix))]
            let intent=tokio::select! {_=tokio::signal::ctrl_c()=>ExitIntent::Stop,intent=cooperative=>intent};
            let result=tokio::task::spawn_blocking(move || if intent==ExitIntent::Restart {shutdown_session.prepare_restart()}else{shutdown_session.shutdown()}).await.unwrap_or_else(|error|Err(error.to_string()));
            if let Some(lifecycle)=&lifecycle {if let Err(error)=lifecycle.acknowledge(intent,&result){eprintln!("{error}");}}
            if let Err(error)=result{eprintln!("{error}");}
        })
        .await
        .map_err(|error| error.to_string())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    if let Err(error) = run().await {
        eprintln!("{error}\n{USAGE}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
