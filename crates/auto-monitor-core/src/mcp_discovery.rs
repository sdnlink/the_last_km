//! Read existing CC Switch/client definitions without modifying or starting their servers.
use super::*;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
struct Candidate {
    key: String,
    source: String,
    original_id: String,
    id: String,
    revision: String,
    server: Result<Server, String>,
    disabled: bool,
}
fn expand(value: &str) -> Result<String, String> {
    let mut output = String::new();
    let mut rest = value;
    loop {
        let start = match (rest.find("${"), rest.find("{env:")) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => break,
        };
        output.push_str(&rest[..start]);
        let prefix = if rest[start..].starts_with("${") {
            2
        } else {
            5
        };
        let tail = &rest[start + prefix..];
        let end = tail.find('}').ok_or("配置中的环境变量缺少右括号")?;
        let key = tail[..end].strip_prefix("env:").unwrap_or(&tail[..end]);
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("配置中的环境变量名称无效".into());
        }
        output.push_str(&std::env::var(key).map_err(|_| format!("环境变量 {key} 尚未设置"))?);
        rest = &tail[end + 1..];
    }
    output.push_str(rest);
    Ok(output)
}
fn strings(value: &Value) -> Result<BTreeMap<String, String>, String> {
    if value.is_null() {
        return Ok(BTreeMap::new());
    }
    value
        .as_object()
        .ok_or("环境变量和请求头须为 JSON 对象")?
        .iter()
        .map(|(k, v)| {
            Ok((
                k.clone(),
                expand(v.as_str().ok_or("环境变量和请求头的值须为字符串")?)?,
            ))
        })
        .collect()
}
fn program(value: &str, base: &Path, home: &Path) -> Result<PathBuf, String> {
    let text = expand(value)?;
    let path = if let Some(tail) = text.strip_prefix("~/") {
        home.join(tail)
    } else {
        PathBuf::from(&text)
    };
    if path.is_absolute() {
        return Ok(path);
    }
    if text.contains(['/', '\\']) {
        return Ok(base.join(path));
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    #[cfg(windows)]
    let suffixes = ["", ".exe", ".cmd", ".bat", ".com"];
    #[cfg(not(windows))]
    let suffixes = [""];
    for root in std::env::split_paths(&paths) {
        for suffix in suffixes {
            let executable = root.join(format!("{text}{suffix}"));
            if executable.is_file() {
                return Ok(executable);
            }
        }
    }
    Err(format!(
        "未找到程序 {text}；请安装后重新识别，或填写绝对路径"
    ))
}
fn normalize(value: &Value, base: &Path, home: &Path) -> Result<Server, String> {
    let kind = value["type"].as_str().unwrap_or("");
    if kind == "sse" {
        return Err("旧 SSE 双地址传输尚不支持；请改用 Streamable HTTP 地址".into());
    }
    let remote = value["url"].as_str().or_else(|| value["httpUrl"].as_str());
    let timeout = value["timeout_seconds"]
        .as_u64()
        .or_else(|| value["timeout_sec"].as_u64())
        .unwrap_or(120)
        .clamp(1, 1800);
    let mut server = if let Some(url) = remote {
        let token = value["bearer_token_env_var"]
            .as_str()
            .map(|key| std::env::var(key).map_err(|_| format!("环境变量 {key} 尚未设置")))
            .transpose()?;
        Server {
            transport: "http".into(),
            program: PathBuf::new(),
            args: vec![],
            cwd: PathBuf::new(),
            endpoint: expand(url)?,
            token,
            environment: BTreeMap::new(),
            headers: strings(
                value
                    .get("headers")
                    .or_else(|| value.get("http_headers"))
                    .unwrap_or(&Value::Null),
            )?,
            timeout_seconds: timeout,
        }
    } else {
        let command = value.get("command").ok_or("MCP 配置缺少 command 或 url")?;
        let mut args: Vec<String> = if command.is_array() {
            command
                .as_array()
                .unwrap()
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .ok_or("OpenCode command 数组须为字符串")
                })
                .collect::<Result<_, _>>()?
        } else {
            vec![command.as_str().ok_or("command 须为字符串或数组")?.into()]
        };
        if args.is_empty() {
            return Err("command 不能为空".into());
        }
        let executable = program(&args.remove(0), base, home)?;
        for argument in value["args"].as_array().into_iter().flatten() {
            args.push(argument.as_str().ok_or("args 须为字符串数组")?.into());
        }
        if value.get("args").is_some_and(|v| !v.is_array()) {
            return Err("args 须为字符串数组".into());
        }
        let args = args
            .iter()
            .map(|arg| expand(arg))
            .collect::<Result<Vec<_>, _>>()?;
        let cwd = value["cwd"]
            .as_str()
            .map(expand)
            .transpose()?
            .map(PathBuf::from)
            .map(|p| if p.is_absolute() { p } else { base.join(p) })
            .unwrap_or_else(|| home.into());
        Server {
            transport: "stdio".into(),
            program: executable,
            args,
            cwd,
            endpoint: String::new(),
            token: None,
            environment: strings(
                value
                    .get("env")
                    .or_else(|| value.get("environment"))
                    .unwrap_or(&Value::Null),
            )?,
            headers: BTreeMap::new(),
            timeout_seconds: timeout,
        }
    };
    if let Some(env_headers) = value["env_http_headers"].as_object() {
        for (name, key) in env_headers {
            let key = key.as_str().ok_or("env_http_headers 的值须为环境变量名")?;
            server.headers.insert(
                name.clone(),
                std::env::var(key).map_err(|_| format!("环境变量 {key} 尚未设置"))?,
            );
        }
    }
    server.validate()?;
    Ok(server)
}
fn definitions(document: Value) -> Result<Vec<(String, Value)>, String> {
    let known_section = ["mcpServers", "mcp_servers", "mcp"]
        .iter()
        .any(|key| document.get(key).is_some());
    let value = document
        .get("mcpServers")
        .or_else(|| document.get("mcp_servers"))
        .or_else(|| document.get("mcp"))
        .unwrap_or(&document);
    let value = value
        .get("servers")
        .filter(|v| v.is_object())
        .unwrap_or(value);
    if value.get("command").is_some()
        || value.get("url").is_some()
        || value.get("httpUrl").is_some()
    {
        return Ok(vec![(
            value["name"].as_str().unwrap_or("imported-model").into(),
            value.clone(),
        )]);
    }
    let object = value
        .as_object()
        .ok_or("未找到 mcpServers、mcp_servers 或 mcp 配置对象")?;
    if object.len() > 200 {
        return Err("一次最多识别 200 个 MCP 服务".into());
    }
    Ok(object
        .iter()
        .filter(|(_, v)| {
            v.is_object()
                && (known_section
                    || v.get("command").is_some()
                    || v.get("url").is_some()
                    || v.get("httpUrl").is_some()
                    || v.get("server").is_some())
        })
        .map(|(id, value)| (id.clone(), value.get("server").unwrap_or(value).clone()))
        .collect())
}
fn text(text: &str) -> Result<Vec<(String, Value)>, String> {
    if text.len() > 2 * 1024 * 1024 {
        return Err("MCP 配置不能超过 2 MiB".into());
    }
    let json = match serde_json::from_str::<Value>(text) {
        Ok(value) => value,
        Err(_) => serde_json::to_value(
            toml::from_str::<toml::Value>(text).map_err(|_| "MCP 配置不是有效 JSON 或 TOML")?,
        )
        .map_err(|_| "MCP TOML 配置无法转换")?,
    };
    definitions(json)
}
fn read(path: &Path) -> Result<Vec<(String, Value)>, String> {
    let metadata = fs::symlink_metadata(path).map_err(|_| "配置文件无法读取".to_owned())?;
    if !metadata.is_file() || path.is_symlink() {
        return Err("配置来源须为普通文件".into());
    }
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| ["db", "sqlite", "sqlite3"].contains(&s))
    {
        let connection = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|_| "CC Switch 数据库无法只读打开")?;
        connection
            .busy_timeout(Duration::from_millis(250))
            .map_err(error)?;
        connection
            .set_limit(
                rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
                2 * 1024 * 1024,
            )
            .map_err(|_| "CC Switch 数据库无法设置读取上限")?;
        connection
            .execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")
            .map_err(|_| "CC Switch 数据库无法只读查询")?;
        let mut statement = connection
            .prepare("SELECT id, server_config FROM mcp_servers ORDER BY id LIMIT 201")
            .map_err(|_| "CC Switch 数据库没有兼容的 mcp_servers 表")?;
        let values = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|_| "CC Switch MCP 配置读取失败")?;
        let mut output = vec![];
        let mut bytes = 0;
        for row in values {
            let (id, raw) = row.map_err(|_| "CC Switch MCP 条目无法读取")?;
            bytes += raw.len();
            if bytes > 2 * 1024 * 1024 || output.len() >= 200 {
                return Err("CC Switch MCP 配置超过识别上限".into());
            }
            let value = serde_json::from_str(&raw).map_err(|_| "CC Switch MCP 配置含无效 JSON")?;
            output.push((id, value));
        }
        Ok(output)
    } else {
        if metadata.len() > 2 * 1024 * 1024 {
            return Err("配置文件超过 2 MiB".into());
        }
        text(&fs::read_to_string(path).map_err(|_| "配置文件不是 UTF-8 文本")?)
    }
}
fn id(name: &str) -> String {
    let mut id = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "_-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .take(48)
        .collect::<String>();
    if id.is_empty() {
        id = "mcp".into();
    }
    if id != name {
        id.push('-');
        id.push_str(&crate::execution_evidence::digest(name.as_bytes())[..8]);
    }
    id
}
fn collect(home: &Path, payload: &Value) -> Result<(Vec<Candidate>, Vec<Value>), String> {
    let mut sources = vec![];
    if let Some(path) = payload["path"].as_str() {
        let path = PathBuf::from(path);
        if !path.is_absolute() {
            return Err("配置路径须为绝对路径".into());
        }
        sources.push(path);
    } else if payload.get("text").is_none() {
        for path in [
            ".cc-switch/cc-switch.db",
            ".cc-switch/config.json",
            ".claude.json",
            ".codex/config.toml",
            ".gemini/settings.json",
            ".cursor/mcp.json",
            ".config/opencode/opencode.json",
            ".opencode/config.json",
        ] {
            let path = home.join(path);
            if path.is_file() {
                sources.push(path);
            }
        }
        #[cfg(target_os = "macos")]
        {
            let path = home.join("Library/Application Support/Claude/claude_desktop_config.json");
            if path.is_file() {
                sources.push(path);
            }
        }
        #[cfg(windows)]
        if let Some(app) = std::env::var_os("APPDATA") {
            let path = PathBuf::from(app).join("Claude/claude_desktop_config.json");
            if path.is_file() {
                sources.push(path);
            }
        }
    }
    let mut inputs = vec![];
    let mut errors = vec![];
    if let Some(pasted) = payload["text"].as_str() {
        inputs.push(("粘贴配置".into(), home.to_path_buf(), text(pasted)?));
    }
    for source in sources {
        match read(&source) {
            Ok(values) => inputs.push((
                source.to_string_lossy().into_owned(),
                source.parent().unwrap_or(home).to_path_buf(),
                values,
            )),
            Err(reason) => errors.push(json!({"source":source,"error":reason})),
        }
    }
    let mut candidates = vec![];
    for (source, base, values) in inputs {
        for (original_id, value) in values {
            let key = crate::execution_evidence::digest(
                json!([source, original_id]).to_string().as_bytes(),
            );
            let revision = crate::execution_evidence::digest(value.to_string().as_bytes());
            candidates.push(Candidate {
                key,
                source: source.clone(),
                id: id(&original_id),
                original_id,
                revision,
                disabled: value["disabled"] == true || value["enabled"] == false,
                server: normalize(&value, &base, home),
            });
        }
    }
    Ok((candidates, errors))
}
pub fn operate(directory: &Path, action: &str, payload: &Value) -> Result<Value, String> {
    let home = std::env::home_dir().ok_or("无法确定用户目录")?;
    operate_at(directory, &home, action, payload)
}
pub fn operate_at(
    directory: &Path,
    home: &Path,
    action: &str,
    payload: &Value,
) -> Result<Value, String> {
    let (candidates, errors) = collect(home, payload)?;
    let saved = settings(directory, None, false)?;
    let existing = saved["servers"].as_array().ok_or("MCP 设置无效")?;
    if action == "mcp-discover" {
        return Ok(
            json!({"errors":errors,"candidates":candidates.iter().map(|c|json!({"key":c.key,"source":c.source,"source_id":c.original_id,"id":c.id,"source_revision":c.revision,"disabled":c.disabled,"ready":c.server.is_ok(),"error":c.server.as_ref().err(),"transport":c.server.as_ref().ok().map(|s|&s.transport),"program":c.server.as_ref().ok().filter(|s|s.transport=="stdio").map(|s|&s.program),"exists":existing.iter().any(|row|row["id"]==c.id)})).collect::<Vec<_>>() }),
        );
    }
    let key = payload["key"].as_str().ok_or("请选择要导入的服务")?;
    let candidate = candidates
        .into_iter()
        .find(|c| c.key == key)
        .ok_or("配置来源中已没有此服务，请重新识别")?;
    if payload["source_revision"] != candidate.revision {
        return Err("来源配置已变化，请重新识别后导入".into());
    }
    let target = payload["id"].as_str().unwrap_or(&candidate.id);
    if existing.iter().any(|row| row["id"] == target) {
        return Err("同名 MCP 服务已存在；请改用新编号，或在已有服务中编辑".into());
    }
    let server = candidate.server?;
    settings(
        directory,
        Some(&json!({"id":target,"revision":saved["new_revision"],"profile":server})),
        false,
    )
}
