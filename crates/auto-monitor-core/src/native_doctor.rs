//! Offline observations only: no model, version command, install or project script is executed.
use crate::{
    agent_workflow,
    providers::{self, DiscoveryOptions},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
fn executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}
fn locate(name: &str, paths: &[PathBuf]) -> Option<PathBuf> {
    for root in paths {
        for suffix in if cfg!(windows) {
            vec![".exe", ".cmd", ".bat", ""]
        } else {
            vec![""]
        } {
            let candidate = root.join(format!("{name}{suffix}"));
            if executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}
fn observe_role(directory: &Path, name: &str, role: &agent_workflow::RoleConfig) -> Value {
    if role.provider == "mcp" {
        let binding = role.mcp.as_ref();
        let server = binding.and_then(|binding| crate::mcp::load(directory, &binding.server).ok());
        let available = server
            .as_ref()
            .is_some_and(|server| server.transport == "http" || executable(&server.program));
        let scope = match server.as_ref().map(|server| server.transport.as_str()) {
            Some("stdio") => "stdio MCP 服务；仅检查本机程序与配置，未启动服务或调用工具",
            Some("http") => {
                "HTTP MCP 服务不继承本机进程硬上限；仅检查地址与认证配置，未连接服务或调用工具"
            }
            _ => "MCP 服务配置缺失或无效；请在执行器设置中检查所选服务",
        };
        return json!({"role":name,"provider":"mcp","available":available,"status":if available{"configured"}else{"missing"},
            "server":binding.map(|value|&value.server),"tool":binding.map(|value|&value.tool),
            "program":server.as_ref().filter(|server|server.transport=="stdio").map(|server|&server.program),
            "local_process_limits":server.as_ref().map(|server|server.transport=="stdio"),
            "execution_scope":scope});
    }
    let available = executable(&role.program);
    json!({"role":name,"provider":role.provider,"available":available,"status":if available{"found"}else{"missing"},"program":role.program,
        "execution_scope":if role.provider=="paseo"{"daemon：总时限由监督进程计时，空闲、网络和输出限制仅作用于前台 CLI；daemon 内部未验证"}else{"直接角色进程"}})
}
pub fn inspect(directory: &Path, payload: &Value) -> Result<Value, String> {
    let mut command = crate::execution::background_command("unused");
    crate::execution::restore_desktop_environment(&mut command);
    let path = command
        .get_envs()
        .find(|(key, _)| *key == "PATH")
        .and_then(|(_, v)| v.map(|v| v.to_os_string()))
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    let mut options = DiscoveryOptions::from_environment();
    options.path_entries = std::env::split_paths(&path).collect();
    options.settings_path = Some(directory.join("agent-settings.json"));
    let mut checks = Vec::new();
    let mut add = |id: &str, title: &str, status: &str, detail: String| {
        checks.push(json!({"id":id,"title":title,"status":status,"detail":detail}))
    };
    let git = crate::execution::private_git().or_else(|| locate("git", &options.path_entries));
    add(
        "git",
        "Git",
        if git.is_some() { "ok" } else { "missing" },
        git.map(|p| p.display().to_string())
            .unwrap_or_else(|| "未发现 Git，请准备后重试".into()),
    );
    for (name, title) in [
        (if cfg!(windows) { "cmd" } else { "sh" }, "命令行"),
        ("node", "Node.js"),
        ("npm", "npm"),
        ("cargo", "Cargo"),
        ("go", "Go"),
        ("swift", "Swift"),
        ("python3", "Python 兼容工具"),
    ] {
        let found = locate(name, &options.path_entries);
        add(
            name,
            title,
            if found.is_some() {
                "ok"
            } else {
                "optional_missing"
            },
            found
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "未发现；按项目实际需求准备".into()),
        );
    }
    let mut project = payload
        .get("cwd")
        .map(|v| v.as_str().map(PathBuf::from).ok_or("项目路径须为文本"))
        .transpose()?;
    let mut roles = Vec::new();
    if let Some(id) = payload.get("task_id") {
        let id = id
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 200
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
            .ok_or("任务编号无效")?;
        let state = agent_workflow::read(&directory.join("native-runs").join(id))?;
        project = Some(state.config.cwd);
        for (name, role) in [
            ("Worker", Some(&state.config.worker)),
            ("Reviewer", Some(&state.config.reviewer)),
            ("Referee", state.config.referee.as_ref()),
        ] {
            if let Some(role) = role {
                roles.push(observe_role(directory, name, role));
            }
        }
    }
    if let Some(root) = &project {
        if !root.is_absolute() {
            return Err("项目路径须为绝对路径".into());
        }
        add(
            "project",
            "项目目录",
            if root.is_dir() { "ok" } else { "missing" },
            root.display().to_string(),
        );
        add(
            "project_git",
            "项目 Git 元数据",
            if root.join(".git").exists() {
                "ok"
            } else {
                "missing"
            },
            "仅检查 .git 入口是否存在，未运行 Git 或项目脚本".into(),
        );
        add(
            "project_write",
            "项目写权限",
            "not_checked",
            format!(
                "权限元数据只读标记：{}；未实际写入项目",
                fs::metadata(root)
                    .map(|m| m.permissions().readonly())
                    .map(|v| v.to_string())
                    .unwrap_or_else(|_| "未知".into())
            ),
        );
    }
    add(
        "data_directory",
        "任务数据目录",
        if directory.is_dir() { "ok" } else { "missing" },
        directory.display().to_string(),
    );
    #[cfg(target_os = "linux")]
    {
        let bubblewrap = crate::native_isolation::bubblewrap();
        add(
            "isolation",
            "角色文件隔离",
            if bubblewrap.is_some() { "not_checked" } else { "missing" },
            bubblewrap.map_or_else(
                || "未发现 Bubblewrap，请准备后恢复".into(),
                |path| format!("{}；存在性不代表内核允许命名空间，实际只读边界须由角色运行验证", path.display()),
            ),
        );
    }
    #[cfg(target_os = "macos")]
    add(
        "isolation",
        "角色文件隔离",
        if executable(Path::new("/usr/bin/sandbox-exec")) {
            "not_checked"
        } else {
            "missing"
        },
        "仅观察 Seatbelt 工具，实际文件边界仍需现场验证".into(),
    );
    #[cfg(windows)]
    add(
        "isolation",
        "角色文件保护",
        "limited",
        "Windows 角色执行期间保护已有源码、配置保护路径和私有 Git 元数据；新增文件、工作区外写入及共享 Git 元数据仍无等效隔离；本次离线诊断未建立保护句柄".into(),
    );
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    add(
        "isolation",
        "角色文件隔离",
        "limited",
        "当前平台未交付等效文件隔离，不能将只读提示当作系统隔离".into(),
    );
    let (providers, settings_error) = match providers::discover_providers(&options) {
        Ok(found) => (
            json!(found
                .into_iter()
                .map(|(id, state)| match state {
                    providers::ProviderAvailability::Available(path) =>
                        json!({"id":id,"available":true,"executable":path}),
                    providers::ProviderAvailability::Missing => json!({"id":id,"available":false}),
                })
                .collect::<Vec<_>>()),
            Value::Null,
        ),
        Err(_) => (
            json!([]),
            json!("无法读取执行器设置，请检查 agent-settings.json 的格式和读取权限"),
        ),
    };
    Ok(
        json!({"version":env!("CARGO_PKG_VERSION"),"platform":{"os":std::env::consts::OS,"arch":std::env::consts::ARCH},"observed_at":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),"project":project,"checks":checks,"providers":providers,"roles":roles,"settings_error":settings_error,"processes_started":0,"model_calls":0,"unverified":["执行器登录、模型服务和网络连接","命令版本、参数兼容性及项目验收","实际写入权限、系统隔离和其他平台图形运行库"]}),
    )
}

/// Shared headless entry point for the CLI and portable desktop executable.
pub fn command(args: &[std::ffi::OsString]) -> Result<Value, String> {
    let mut options = std::collections::BTreeMap::new();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let flag = flag.to_str().ok_or("诊断参数编码无效")?;
        if !["--data-dir", "--task", "--file"].contains(&flag) {
            return Err(format!("未知诊断参数：{flag}"));
        }
        let value = args
            .next()
            .filter(|v| !v.to_string_lossy().starts_with("--"))
            .ok_or("诊断参数缺少值")?;
        if options.insert(flag, value).is_some() {
            return Err("诊断参数重复".into());
        }
    }
    let directory = options
        .get("--data-dir")
        .map(PathBuf::from)
        .map(Ok)
        .unwrap_or_else(|| crate::paths::data_dir().map(|p| p.join("native")))?;
    let mut payload: Value = if let Some(path) = options.get("--file") {
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
    } else {
        json!({})
    };
    let object = payload.as_object_mut().ok_or("诊断参数须为对象")?;
    if let Some(id) = options.get("--task") {
        object.insert(
            "task_id".into(),
            json!(id.to_str().ok_or("任务编号编码无效")?),
        );
    }
    inspect(&directory, &payload)
}
