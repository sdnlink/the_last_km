use super::*;
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

fn timeout() -> u64 {
    120
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub transport: String,
    #[serde(default)]
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: PathBuf,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default = "timeout")]
    pub timeout_seconds: u64,
}
impl Server {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=1800).contains(&self.timeout_seconds) {
            return Err("MCP 超时须为 1–1800 秒".into());
        }
        if self.args.len() > 100
            || self.args.iter().any(|a| a.len() > 8192 || a.contains('\0'))
            || self.environment.len() > 100
            || self.environment.iter().any(|(k, v)| {
                k.is_empty() || k.contains(['\0', '=']) || v.contains('\0') || v.len() > 65536
            })
        {
            return Err("MCP 启动参数或环境变量无效".into());
        }
        if self
            .token
            .as_ref()
            .is_some_and(|v| v.len() > 8192 || v.chars().any(char::is_control))
        {
            return Err("MCP 令牌无效".into());
        }
        if self.headers.len() > 50 {
            return Err("MCP 请求头不能超过 50 个".into());
        }
        for (name, value) in &self.headers {
            if [
                "host",
                "content-length",
                "connection",
                "accept",
                "content-type",
                "mcp-session-id",
                "mcp-protocol-version",
            ]
            .contains(&name.to_ascii_lowercase().as_str())
                || reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err()
                || reqwest::header::HeaderValue::from_str(value).is_err()
                || value.len() > 8192
            {
                return Err("MCP 自定义请求头无效或占用了协议字段".into());
            }
            if name.eq_ignore_ascii_case("authorization") && self.token.is_some() {
                return Err("MCP Authorization 与 Bearer Token 只能配置一项".into());
            }
        }
        match self.transport.as_str() {
            "stdio"
                if self.program.is_absolute()
                    && self.program.is_file()
                    && self.cwd.is_absolute()
                    && self.cwd.is_dir() =>
            {
                Ok(())
            }
            "http" => {
                let url = url::Url::parse(&self.endpoint).map_err(|_| "MCP 服务地址无效")?;
                if !url.username().is_empty()
                    || url.password().is_some()
                    || url.fragment().is_some()
                    || url.query().is_some()
                {
                    return Err("MCP 地址不能包含凭据、查询参数或片段；令牌请单独配置".into());
                }
                let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
                if url.scheme() != "https" && !(url.scheme() == "http" && local) {
                    return Err("MCP 远程服务须使用 HTTPS，本机服务可使用 HTTP".into());
                }
                Ok(())
            }
            _ => {
                Err("MCP stdio 需要现有程序和工作目录的绝对路径；传输类型仅支持 stdio/http".into())
            }
        }
    }
    pub fn header_map(&self) -> Result<reqwest::header::HeaderMap, String> {
        let mut headers = reqwest::header::HeaderMap::new();
        for (name, value) in &self.headers {
            headers.insert(
                reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| "MCP 请求头名称无效")?,
                reqwest::header::HeaderValue::from_str(value).map_err(|_| "MCP 请求头值无效")?,
            );
        }
        Ok(headers)
    }
    pub fn redact(&self, text: &str) -> String {
        if let Ok(mut json) = serde_json::from_str::<Value>(text) {
            self.redact_value(&mut json);
            return json.to_string();
        }
        self.redact_text(text)
    }
    fn redact_text(&self, text: &str) -> String {
        let mut output = text.to_owned();
        for secret in self
            .token
            .iter()
            .chain(self.environment.values())
            .chain(self.headers.values())
            .filter(|v| !v.is_empty())
        {
            output = output.replace(secret, "[REDACTED]");
        }
        crate::diagnostic_redaction::redact(&output)
    }
    pub fn redact_value(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.redact_text(text),
            Value::Array(items) => {
                for item in items {
                    self.redact_value(item);
                }
            }
            Value::Object(object) => {
                for (_, value) in object {
                    self.redact_value(value);
                }
            }
            _ => {}
        }
    }
}
fn file(directory: &Path) -> PathBuf {
    directory.join("mcp-settings.json")
}
fn read(directory: &Path) -> Result<Value, String> {
    let path = file(directory);
    if path.ancestors().any(Path::is_symlink) {
        return Err("MCP 设置目录包含符号链接".into());
    }
    match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && m.len() <= 1024 * 1024 => {
            let value: Value =
                serde_json::from_slice(&fs::read(path).map_err(error)?).map_err(error)?;
            if !value["servers"].is_object() {
                return Err("MCP 设置格式无效".into());
            }
            Ok(value)
        }
        Ok(_) => Err("MCP 设置须为不超过 1 MiB 的普通文件".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({"version":1,"servers":{}})),
        Err(e) => Err(error(e)),
    }
}
fn revision(value: &Value) -> String {
    crate::execution_evidence::digest(value.to_string().as_bytes())
}
pub(super) fn public(id: &str, value: &Value) -> Value {
    let mut profile = value.clone();
    let token_set = profile
        .as_object_mut()
        .and_then(|v| v.remove("token"))
        .and_then(|v| v.as_str().map(|s| !s.is_empty()))
        .unwrap_or(false);
    let env = profile
        .as_object_mut()
        .and_then(|v| v.remove("environment"))
        .unwrap_or(json!({}));
    let headers = profile
        .as_object_mut()
        .and_then(|v| v.remove("headers"))
        .unwrap_or(json!({}));
    let args_count = profile
        .as_object_mut()
        .and_then(|v| v.remove("args"))
        .and_then(|v| v.as_array().map(Vec::len))
        .unwrap_or(0);
    if let Some(fields) = profile.as_object_mut() {
        fields.retain(|key, _| {
            ["transport", "program", "cwd", "endpoint", "timeout_seconds"].contains(&key.as_str())
        });
    }
    json!({"id":id,"profile":profile,"revision":revision(value),"token_set":token_set,"args_count":args_count,"header_names":headers.as_object().map(|v|v.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),"environment_keys":env.as_object().map(|v|v.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()})
}
pub fn load(directory: &Path, id: &str) -> Result<Server, String> {
    valid_id(id)?;
    let document = read(directory)?;
    let server: Server = serde_json::from_value(
        document["servers"]
            .get(id)
            .ok_or("MCP 服务不存在，请先保存服务设置")?
            .clone(),
    )
    .map_err(error)?;
    server.validate()?;
    Ok(server)
}
pub fn settings(directory: &Path, update: Option<&Value>, delete: bool) -> Result<Value, String> {
    if let Some(update) = update {
        let id = update["id"].as_str().ok_or("缺少 MCP 服务编号")?;
        valid_id(id)?;
        if directory.ancestors().any(Path::is_symlink)
            || directory.join("mcp-settings.lock").is_symlink()
        {
            return Err("MCP 设置锁不能包含符号链接".into());
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(directory.join("mcp-settings.lock"))
            .map_err(error)?;
        lock.lock().map_err(error)?;
        let mut document = read(directory)?;
        let previous = &document["servers"][id];
        if update["revision"].as_str() != Some(revision(previous).as_str()) {
            return Err("MCP 设置已变化，请重新读取后保存".into());
        }
        if delete {
            document["servers"].as_object_mut().unwrap().remove(id);
        } else {
            let mut profile = update["profile"].clone();
            let object = profile.as_object_mut().ok_or("MCP 服务配置须为对象")?;
            if update["clear_token"] == true {
                object.remove("token");
            } else if !object.contains_key("token") && previous.get("token").is_some() {
                object.insert("token".into(), previous["token"].clone());
            }
            for private in ["environment", "headers", "args"] {
                if !object.contains_key(private) && previous.get(private).is_some() {
                    object.insert(private.into(), previous[private].clone());
                }
            }
            let server: Server = serde_json::from_value(profile)
                .map_err(|_| "MCP 服务配置字段或类型无效".to_owned())?;
            server.validate()?;
            if document["servers"].as_object().unwrap().len() >= 64 && previous.is_null() {
                return Err("最多保存 64 个 MCP 服务".into());
            }
            document["servers"][id] = serde_json::to_value(server).map_err(error)?;
        }
        let bytes = serde_json::to_vec_pretty(&document).map_err(error)?;
        if bytes.len() > 1024 * 1024 {
            return Err("MCP 设置超过 1 MiB".into());
        }
        crate::providers::write_private_settings(&file(directory), &bytes).map_err(error)?;
    }
    let document = read(directory)?;
    Ok(
        json!({"servers":document["servers"].as_object().unwrap().iter().map(|(id,v)|public(id,v)).collect::<Vec<_>>(),"new_revision":revision(&Value::Null)}),
    )
}
fn valid_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
    {
        return Err("MCP 服务编号须为 1–64 位字母、数字、下划线或连字符".into());
    }
    Ok(())
}

#[cfg(test)]
mod diagnostic_tests {
    #[test]
    fn diagnostic_copies_mask_unregistered_credentials_without_changing_numeric_fields() {
        let server: super::Server = serde_json::from_value(
            serde_json::json!({"transport":"http","endpoint":"https://not-contacted.invalid"}),
        )
        .unwrap();
        let input = serde_json::json!({"message":"Bearer synthetic-mcp-bearer https://user:synthetic-mcp-proxy@proxy.example/path","count":7});
        let output: serde_json::Value =
            serde_json::from_str(&server.redact(&input.to_string())).unwrap();
        assert!(!output.to_string().contains("synthetic-mcp"));
        assert_eq!(output["count"], 7);
        assert!(input.to_string().contains("synthetic-mcp"));
    }
}
