use auto_monitor_core::mcp::{self, discovery::operate_at};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture {
    root: PathBuf,
    home: PathBuf,
    data: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "mcp-discovery-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let home = root.join("home");
        let data = root.join("data");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&data).unwrap();
        Self { root, home, data }
    }
    fn scan(&self, payload: Value) -> Value {
        operate_at(&self.data, &self.home, "mcp-discover", &payload).unwrap()
    }
    fn import(&self, row: &Value, source: Value) -> Result<Value, String> {
        let mut payload = source;
        payload["key"] = row["key"].clone();
        payload["source_revision"] = row["source_revision"].clone();
        operate_at(&self.data, &self.home, "mcp-import", &payload)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
#[test]
fn cc_switch_sqlite_discovery_is_read_only_and_imports_private_fields_without_echoing_them() {
    let f = Fixture::new();
    fs::create_dir(f.home.join(".cc-switch")).unwrap();
    let path = f.home.join(".cc-switch/cc-switch.db");
    let definition = json!({"command":std::env::current_exe().unwrap(),"args":["--api-key","synthetic-argument-secret"],"env":{"MODEL_KEY":"synthetic-env-secret"}});
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE mcp_servers(id TEXT PRIMARY KEY, name TEXT, server_config TEXT);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO mcp_servers VALUES(?1,?2,?3)",
            rusqlite::params!["cc-model", "模型工具", definition.to_string()],
        )
        .unwrap();
    }
    let original = fs::read(&path).unwrap();
    let preview = f.scan(json!({}));
    assert!(preview["errors"].as_array().unwrap().is_empty());
    let row = &preview["candidates"][0];
    assert_eq!(row["id"], "cc-model");
    assert_eq!(row["ready"], true);
    assert_eq!(fs::read(&path).unwrap(), original);
    let text = preview.to_string();
    for secret in ["synthetic-argument-secret", "synthetic-env-secret"] {
        assert!(!text.contains(secret));
    }
    let saved = f.import(row, json!({})).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    let public = saved.to_string();
    for secret in ["synthetic-argument-secret", "synthetic-env-secret"] {
        assert!(!public.contains(secret));
    }
    let server = mcp::load(&f.data, "cc-model").unwrap();
    assert_eq!(server.args[1], "synthetic-argument-secret");
    assert_eq!(server.environment["MODEL_KEY"], "synthetic-env-secret");
    assert_eq!(saved["servers"][0]["args_count"], 2);
    assert!(saved["servers"][0]["profile"].get("args").is_none());
    assert!(f.import(row, json!({})).unwrap_err().contains("已存在"));
    let editing = saved["servers"][0].clone();
    let mut profile = editing["profile"].clone();
    profile["timeout_seconds"] = json!(60);
    mcp::settings(
        &f.data,
        Some(&json!({"id":"cc-model","revision":editing["revision"],"profile":profile})),
        false,
    )
    .unwrap();
    assert_eq!(mcp::load(&f.data, "cc-model").unwrap().args, server.args);
}
#[test]
fn pasted_json_toml_and_opencode_formats_normalize_and_keep_remote_headers_private() {
    let f = Fixture::new();
    let pasted=json!({"mcpServers":{"remote":{"type":"http","url":"https://model.example/mcp","headers":{"X-API-Key":"synthetic-header-secret"}}}}).to_string();
    let preview = f.scan(json!({"text":pasted}));
    let row = &preview["candidates"][0];
    assert_eq!(row["transport"], "http");
    assert!(!preview.to_string().contains("synthetic-header-secret"));
    f.import(row, json!({"text":pasted})).unwrap();
    let server = mcp::load(&f.data, "remote").unwrap();
    assert_eq!(server.headers["X-API-Key"], "synthetic-header-secret");
    let public = mcp::settings(&f.data, None, false).unwrap();
    assert!(!public.to_string().contains("synthetic-header-secret"));
    assert_eq!(public["servers"][0]["header_names"], json!(["X-API-Key"]));
    let toml="[mcp_servers.codex-model]\nurl = 'https://model.example/other'\n[mcp_servers.codex-model.http_headers]\nX-Model-Key = 'private-toml-key'";
    let preview = f.scan(json!({"text":toml}));
    assert_eq!(preview["candidates"][0]["ready"], true);
    f.import(&preview["candidates"][0], json!({"text":toml}))
        .unwrap();
    assert_eq!(
        mcp::load(&f.data, "codex-model").unwrap().headers["X-Model-Key"],
        "private-toml-key"
    );
    let command = std::env::current_exe().unwrap();
    let opencode=json!({"mcp":{"local-model":{"type":"local","command":[command,"literal argument"],"environment":{"FLAG":"1"},"enabled":false}}}).to_string();
    let preview = f.scan(json!({"text":opencode}));
    assert_eq!(preview["candidates"][0]["ready"], true);
    assert_eq!(preview["candidates"][0]["disabled"], true);
    f.import(&preview["candidates"][0], json!({"text":opencode}))
        .unwrap();
    let server = mcp::load(&f.data, "local-model").unwrap();
    assert_eq!(server.args, vec!["literal argument"]);
    assert_eq!(server.environment["FLAG"], "1");
    let mut result = json!({"content":[{"type":"text","text":"flag=1"}],"isError":false,"count":1});
    server.redact_value(&mut result);
    assert_eq!(result["count"], 1);
    assert_eq!(result["content"][0]["text"], "flag=[REDACTED]");
}
#[test]
fn changed_sources_missing_commands_and_unsupported_transports_are_explicit_and_never_started() {
    let f = Fixture::new();
    let source = f.home.join("mcp.json");
    let config = json!({"mcpServers":{"model":{"command":std::env::current_exe().unwrap(),"args":["--do-not-start"]}}});
    fs::write(&source, config.to_string()).unwrap();
    let input = json!({"path":source});
    let preview = f.scan(input.clone());
    let row = &preview["candidates"][0];
    let mut changed = config;
    changed["mcpServers"]["model"]["args"] = json!(["changed"]);
    fs::write(&source, changed.to_string()).unwrap();
    assert!(f.import(row, input).unwrap_err().contains("已变化"));
    assert!(!f.data.join("mcp-settings.json").exists());
    let bad=json!({"mcpServers":{"missing":{"command":"auto-monitor-nonexistent-mcp-test-1927"},"old":{"type":"sse","url":"https://model.example/sse"},"env":{"url":"https://model.example/mcp","bearer_token_env_var":"AUTO_MONITOR_TEST_MCP_MISSING_SECRET_1927"}}}).to_string();
    let preview = f.scan(json!({"text":bad}));
    assert!(preview["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .all(|v| v["ready"] == false));
    assert!(preview["candidates"].to_string().contains("未找到程序"));
    assert!(preview["candidates"].to_string().contains("旧 SSE"));
    assert!(operate_at(
        &f.data,
        &f.home,
        "mcp-discover",
        &json!({"text":"private-unparseable-config"})
    )
    .unwrap_err()
    .contains("不是有效"));
}
