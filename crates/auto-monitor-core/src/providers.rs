// AM-CONTRACT CAT1: 目录附带无密钥连接状态及独立CLI目录；API目录不得作为CLI可用性证据。验收UI2
//! Local provider discovery, private settings, permissions, and version probing.

use crate::execution::{ExecutionError, ScopedEnvironment};
use icu_normalizer::uts46::Uts46Mapper;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::Ipv6Addr;
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const ADAPTERS: &[(&str, &[&str])] = &[
    ("paseo", &["paseo"]),
    ("claude", &["claude"]),
    ("codex", &["codex"]),
    ("grok", &["grok"]),
    ("antigravity", &["agy", "antigravity"]),
    ("cursor", &["cursor-agent"]),
    ("gemini", &["gemini"]),
    ("copilot", &["copilot"]),
    ("hermes", &["hermes"]),
    ("kimi", &["kimi"]),
    ("codebuddy", &["codebuddy"]),
    ("glm", &["claude"]),
    ("deepseek", &["claude"]),
];

#[cfg(any(windows, test))]
#[path = "providers_windows_codex.rs"]
mod windows_codex;

#[path = "providers_codex_models.rs"]
mod codex_models;
#[path = "providers_gateway_models.rs"]
mod gateway_models;

pub(crate) fn role_program(provider: &str, program: &Path) -> Result<PathBuf, String> {
    #[cfg(windows)]
    if provider == "codex" {
        return windows_codex::resolve_explicit(program).ok_or_else(|| {
            "未找到可用的 Codex CLI；请重新识别商店版执行器，或安装独立 Codex CLI 后重试".into()
        });
    }
    let _ = provider;
    Ok(program.to_path_buf())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewRole {
    Reviewer,
    DiagnosticReferee,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewTurn {
    Start,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnlyMode {
    Plan,
    ReadOnly,
}

impl ReadOnlyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::ReadOnly => "read-only",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewPermissionProblem {
    UnsupportedProvider,
    FreshSessionRequired,
    IncompatibleMode { required: ReadOnlyMode },
    UnapprovedArgument { index: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewPermissionError {
    pub role: ReviewRole,
    pub problem: ReviewPermissionProblem,
}

impl fmt::Display for ReviewPermissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let role = match self.role {
            ReviewRole::Reviewer => "Reviewer",
            ReviewRole::DiagnosticReferee => "Diagnostic Referee",
        };
        write!(f, "{role} read-only permissions: ")?;
        match self.problem {
            ReviewPermissionProblem::UnsupportedProvider => {
                f.write_str("the selected provider interface cannot enforce read-only review")
            }
            ReviewPermissionProblem::FreshSessionRequired => {
                f.write_str("Paseo review requires a fresh session")
            }
            ReviewPermissionProblem::IncompatibleMode { required } => {
                write!(f, "the configured mode must be {}", required.as_str())
            }
            ReviewPermissionProblem::UnapprovedArgument { index } => {
                write!(
                    f,
                    "extra argument at index {index} is not permitted for review"
                )
            }
        }
    }
}

impl std::error::Error for ReviewPermissionError {}

/// Resolve the mode that the adapter must apply before dispatching either
/// review role. Use the selected provider ID and, for Paseo, its backend ID.
/// Pass only caller-supplied extras. The adapter supplies its own mode, session,
/// and workspace arguments separately.
pub fn validate_review(
    role: ReviewRole,
    provider: &str,
    paseo_backend: Option<&str>,
    turn: ReviewTurn,
    configured_mode: Option<&str>,
    extra_args: &[String],
) -> Result<ReadOnlyMode, ReviewPermissionError> {
    let reject = |problem| ReviewPermissionError { role, problem };
    let provider = provider.trim().to_ascii_lowercase();
    let required = match provider.as_str() {
        "codex" => ReadOnlyMode::ReadOnly,
        "claude" | "grok" | "gemini" | "cursor" | "antigravity" | "codebuddy" | "glm"
        | "deepseek" => ReadOnlyMode::Plan,
        "paseo"
            if paseo_backend
                .is_some_and(|backend| backend.trim().split('/').next() == Some("claude")) =>
        {
            if turn == ReviewTurn::Resume {
                return Err(reject(ReviewPermissionProblem::FreshSessionRequired));
            }
            ReadOnlyMode::Plan
        }
        _ => return Err(reject(ReviewPermissionProblem::UnsupportedProvider)),
    };

    let mode = configured_mode
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .replace('_', "-");
    if !matches!(mode.as_str(), "" | "plan" | "read-only" | "readonly") {
        return Err(reject(ReviewPermissionProblem::IncompatibleMode {
            required,
        }));
    }

    // Raw extras are accepted only for known, standalone output flags.
    // Unknown options, positional arguments, and alternative spellings can
    // otherwise select a different mode, workspace, or inherited session.
    for (index, arg) in extra_args.iter().enumerate() {
        if !matches!(
            (provider.as_str(), arg.as_str()),
            ("codex", "--json") | ("claude" | "glm" | "deepseek", "--verbose")
        ) {
            return Err(reject(ReviewPermissionProblem::UnapprovedArgument {
                index,
            }));
        }
    }

    Ok(required)
}

#[derive(Debug, Default)]
pub struct DiscoveryOptions {
    /// Settings file and anchor for its sibling agent-tools directory.
    pub settings_path: Option<PathBuf>,
    pub path_entries: Vec<PathBuf>,
    pub home_directory: Option<PathBuf>,
}

impl DiscoveryOptions {
    pub fn from_environment() -> Self {
        let mut path_entries: Vec<PathBuf> = env::var_os("PATH")
            .map(|value| env::split_paths(&value).collect())
            .unwrap_or_default();
        #[cfg(unix)]
        for path in ["/usr/local/bin", "/opt/homebrew/bin"] {
            let path = PathBuf::from(path);
            if !path_entries.contains(&path) {
                path_entries.push(path);
            }
        }
        #[cfg(windows)]
        if let Some(root) = env::var_os("ProgramFiles") {
            let path = PathBuf::from(root).join("nodejs");
            if !path_entries.contains(&path) {
                path_entries.push(path);
            }
        }
        Self {
            settings_path: env::var_os("AUTO_MONITER_AGENT_SETTINGS")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
            path_entries,
            home_directory: env::home_dir(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProviderAvailability {
    Available(PathBuf),
    Missing,
}

/// Local settings can contain credentials, so they have no public Debug or
/// serialization implementation. Use `public_settings` for a shareable view.
#[derive(Default, Deserialize)]
pub struct ProviderSettings {
    #[serde(default)]
    pub initialized: bool,
    #[serde(default)]
    pub agents: BTreeMap<String, ProviderProfile>,
}

#[derive(Default, Deserialize)]
pub struct ProviderProfile {
    #[serde(default)]
    pub executable: PathBuf,
    pub enabled: Option<bool>,
    pub model: Option<String>,
    pub endpoint: Option<String>,
    pub auth_mode: Option<String>,
    pub provider_type: Option<String>,
    api_key: Option<String>,
}

impl ProviderProfile {
    /// Credential for local use by the provider.
    pub fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }
}

/// Build the child environment from the profile selected for a single role.
/// The optional turn model takes precedence over the saved model.
pub fn role_environment(
    provider: &str,
    profile: &ProviderProfile,
    turn_model: Option<&str>,
) -> io::Result<ScopedEnvironment> {
    const ANTHROPIC_MODELS: &[&str] = &[
        "ANTHROPIC_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    ];
    let (key_var, endpoint_var) = match provider {
        "codex" | "hermes" => (Some("OPENAI_API_KEY"), Some("OPENAI_BASE_URL")),
        "claude" | "glm" => (Some("ANTHROPIC_AUTH_TOKEN"), Some("ANTHROPIC_BASE_URL")),
        "deepseek" => (Some("ANTHROPIC_API_KEY"), Some("ANTHROPIC_BASE_URL")),
        "kimi" => (Some("KIMI_MODEL_API_KEY"), Some("KIMI_MODEL_BASE_URL")),
        "grok" => (Some("XAI_API_KEY"), None),
        "gemini" => (Some("GEMINI_API_KEY"), None),
        "copilot" => (Some("COPILOT_GITHUB_TOKEN"), None),
        "codebuddy" => (Some("CODEBUDDY_API_KEY"), None),
        "antigravity" | "cursor" | "paseo" | "command" => (None, None),
        _ => return Err(invalid_settings("unknown provider")),
    };

    let mut entries = Vec::new();
    let claude_backend = matches!(provider, "claude" | "glm" | "deepseek");
    let key_mode = match profile.auth_mode.as_deref().unwrap_or("existing") {
        "existing" if !matches!(provider, "glm" | "deepseek") => false,
        "api_key" => true,
        _ => return Err(invalid_settings("unsupported provider authentication mode")),
    };
    let credential = if key_mode {
        let key_var =
            key_var.ok_or_else(|| invalid_settings("unsupported provider authentication mode"))?;
        let key = profile
            .api_key()
            .filter(|key| !key.trim().is_empty() && !key.contains('\0'))
            .ok_or_else(|| invalid_settings("provider API key is missing or invalid"))?;
        match provider {
            "claude" | "glm" => entries.push(("ANTHROPIC_API_KEY", None)),
            "deepseek" => entries.push(("ANTHROPIC_AUTH_TOKEN", None)),
            "codebuddy" => entries.push(("CODEBUDDY_AUTH_TOKEN", None)),
            _ => {}
        }
        Some((key_var, key.to_owned()))
    } else {
        None
    };

    let endpoint = profile
        .endpoint
        .as_deref()
        .filter(|value| !value.is_empty());
    if let Some(endpoint) = endpoint {
        if endpoint_var.is_none() || !valid_endpoint(endpoint) {
            return Err(invalid_settings("invalid provider endpoint"));
        }
    }
    let default_endpoint = match provider {
        "glm" => Some("https://api.z.ai/api/anthropic"),
        "deepseek" => Some("https://api.deepseek.com/anthropic"),
        "hermes" if key_mode => Some("https://api.openai.com/v1"),
        _ => None,
    };
    if let Some(var) = endpoint_var {
        let endpoint = endpoint.or(default_endpoint);
        if endpoint.is_some() || key_mode {
            entries.push((var, endpoint.map(str::to_owned)));
        }
    }

    let model = turn_model
        .filter(|model| !model.is_empty())
        .or(profile.model.as_deref().filter(|model| !model.is_empty()));
    if model.is_some_and(|model| model.contains('\0')) {
        return Err(invalid_settings("invalid provider model"));
    }
    if claude_backend {
        for &var in ANTHROPIC_MODELS {
            if model.is_some() || key_mode {
                entries.push((var, model.map(str::to_owned)));
            }
        }
    }
    if provider == "kimi" && key_mode {
        let model = model.ok_or_else(|| invalid_settings("Kimi API key mode requires a model"))?;
        let interface = profile.provider_type.as_deref().unwrap_or("kimi");
        if !matches!(interface, "kimi" | "openai" | "anthropic") {
            return Err(invalid_settings("unsupported provider interface type"));
        }
        entries.push(("KIMI_MODEL_NAME", Some(model.to_owned())));
        entries.push(("KIMI_MODEL_PROVIDER_TYPE", Some(interface.to_owned())));
    }
    Ok(ScopedEnvironment::new(entries, credential))
}

/// Only explicit model capability metadata is trusted; never infer from an ID.
pub(super) fn model_capabilities(row: &serde_json::Value) -> serde_json::Map<String,serde_json::Value> {
    let mut fields=serde_json::Map::new();
    if let Some(values)=row.get("supported_reasoning_efforts").or_else(||row.get("supportedReasoningEfforts")).and_then(serde_json::Value::as_array) {
        let mut efforts=Vec::new();
        for value in values {
            if let Some(effort)=value.as_str().or_else(||value["reasoningEffort"].as_str()).or_else(||value["reasoning_effort"].as_str()) {
                if ["low","medium","high","xhigh","max"].contains(&effort) && !efforts.iter().any(|v|v==effort) { efforts.push(effort.to_owned()); }
            }
        }
        fields.insert("supported_reasoning_efforts".into(),serde_json::json!(efforts));
    }
    fields
}

pub(crate) fn custom_codex_gateway(profile: &ProviderProfile) -> bool {
    profile.auth_mode.as_deref()==Some("api_key") && profile.endpoint.as_deref().is_some_and(|s|!s.is_empty())
}

/// Resolve executable paths without starting a process. An explicit override
/// is authoritative even when missing. Otherwise search the private install,
/// PATH (primary name before aliases), then the known home install locations.
pub fn discover_providers(
    options: &DiscoveryOptions,
) -> io::Result<BTreeMap<&'static str, ProviderAvailability>> {
    let settings = match options.settings_path.as_deref() {
        Some(path) => load_settings(path)?,
        None => ProviderSettings::default(),
    };
    let private = options
        .settings_path
        .as_ref()
        .and_then(|path| path.parent());
    let cwd = env::current_dir()?;
    Ok(ADAPTERS
        .iter()
        .map(|&(id, names)| {
            let custom = settings
                .agents
                .get(id)
                .map(|profile| &profile.executable)
                .filter(|path| !path.as_os_str().is_empty());
            let found = if let Some(path) = custom {
                let path = match (path.strip_prefix("~"), &options.home_directory) {
                    (Ok(rest), Some(home)) => home.join(rest),
                    _ => path.to_path_buf(),
                };
                let path = cwd.join(path);
                #[cfg(windows)]
                let path = if id == "codex" {
                    windows_codex::resolve_explicit(&path)
                } else {
                    Some(path)
                };
                #[cfg(not(windows))]
                let path = Some(path);
                path.filter(|path| is_executable(path))
            } else {
                private
                    .and_then(|dir| {
                        let found =
                            find_binary(&cwd.join(dir).join("agent-tools/npm/bin"), names[0]);
                        #[cfg(windows)]
                        let found = found.or_else(|| {
                            find_binary(&cwd.join(dir).join("agent-tools/npm"), names[0])
                        });
                        found
                    })
                    .or_else(|| {
                        names.iter().find_map(|name| {
                            options
                                .path_entries
                                .iter()
                                .filter(|dir| !dir.as_os_str().is_empty())
                                .find_map(|dir| find_binary(&cwd.join(dir), name))
                        })
                    })
                    .or_else(|| {
                        let home = options.home_directory.as_ref()?;
                        let paths = home_install_paths(&cwd.join(home));
                        names
                            .iter()
                            .find_map(|name| paths.iter().find_map(|dir| find_binary(dir, name)))
                    })
                    .or_else(|| store_codex_fallback(id, options))
            };
            (
                id,
                found.map_or(
                    ProviderAvailability::Missing,
                    ProviderAvailability::Available,
                ),
            )
        })
        .collect())
}

fn store_codex_fallback(id: &str, options: &DiscoveryOptions) -> Option<PathBuf> {
    #[cfg(windows)]
    if id == "codex" {
        return windows_codex::discover(options);
    }
    let _ = (id, options);
    None
}

fn home_install_paths(home: &Path) -> Vec<PathBuf> {
    let mut paths = [
        ".local/bin",
        ".npm-global/bin",
        ".npm/bin",
        ".local/share/pnpm",
        ".volta/bin",
        ".fnm/aliases/default/bin",
        ".nvm/current/bin",
        ".claude/local",
        ".grok/bin",
        ".hermes/bin",
        ".hermes/hermes-agent/.hermes/bin",
        ".hermes/hermes-agent/venv/bin",
        "AppData/Roaming/npm",
        "AppData/Local/pnpm",
        "AppData/Local/agy/bin",
        "AppData/Local/codebuddy/bin",
        "AppData/Local/hermes/bin",
    ]
    .iter()
    .map(|name| home.join(name))
    .collect::<Vec<_>>();
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        paths.extend([
            local.join("agy/bin"),
            local.join("codebuddy/bin"),
            local.join("hermes/bin"),
        ]);
    }
    // Desktop launches do not source a shell profile. Read only bounded Node
    // installation directories; do not execute nvm, shell files or version probes.
    let versions = home.join(".nvm/versions/node");
    let mut nodes = std::fs::read_dir(versions)
        .ok()
        .into_iter()
        .flatten()
        .take(64)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = name.strip_prefix('v')?;
            let numbers = version
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            (numbers.len() == 3).then_some((numbers, entry.path().join("bin")))
        })
        .collect::<Vec<_>>();
    nodes.sort_by(|a, b| b.0.cmp(&a.0));
    paths.extend(nodes.into_iter().map(|row| row.1));
    paths
}
/// Supply interpreters and sibling tools to a GUI-launched role while leaving
/// explicitly configured PATH values to the caller.
pub(crate) fn runtime_path(program: &Path) -> Option<std::ffi::OsString> {
    let options = DiscoveryOptions::from_environment();
    let mut paths = Vec::new();
    for path in [
        program.parent().map(Path::to_path_buf),
        program
            .canonicalize()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf)),
    ]
    .into_iter()
    .flatten()
    .chain(options.path_entries)
    .chain(
        options
            .home_directory
            .as_ref()
            .into_iter()
            .flat_map(|home| home_install_paths(home)),
    ) {
        if !path.as_os_str().is_empty() && !paths.contains(&path) {
            paths.push(path);
        }
    }
    env::join_paths(paths).ok()
}

/// Return model identifiers from bounded local caches and provider settings.
/// These are suggestions only and never imply that an account can use a model.
pub fn local_model_catalog(options: &DiscoveryOptions) -> serde_json::Value {
    fn read_object(path: &Path) -> serde_json::Value {
        if path.is_symlink()
            || fs::metadata(path).map_or(true, |metadata| metadata.len() > 16 * 1024 * 1024)
        {
            return serde_json::Value::Null;
        }
        fs::read(path)
            .ok()
            .and_then(|bytes| {
                serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
            })
            .filter(serde_json::Value::is_object)
            .unwrap_or(serde_json::Value::Null)
    }

    fn collect_models(value: &serde_json::Value, source: &str) -> Vec<serde_json::Value> {
        let rows: Vec<(String, &serde_json::Value)> = match value {
            serde_json::Value::Array(rows) => rows
                .iter()
                .filter_map(|row| row.as_object().map(|_| (String::new(), row)))
                .collect(),
            serde_json::Value::Object(rows) => rows
                .iter()
                .filter_map(|(key, row)| {
                    let info = row.get("info").unwrap_or(row);
                    info.as_object().map(|_| (key.clone(), info))
                })
                .collect(),
            _ => vec![],
        };
        let mut output = BTreeMap::new();
        for (key, row) in rows.into_iter().take(5000) {
            if row["hidden"] == true || row["visibility"] == "hide" {
                continue;
            }
            let id = row["id"]
                .as_str()
                .or_else(|| row["slug"].as_str())
                .filter(|id| !id.is_empty())
                .unwrap_or(&key);
            if id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) {
                continue;
            }
            let label = row["display_name"]
                .as_str()
                .or_else(|| row["name"].as_str())
                .or_else(|| row["model"].as_str())
                .unwrap_or(id);
            output.insert(
                id.to_owned(),
                {
                    let mut output=serde_json::json!({"id":id,"label":label.chars().take(200).collect::<String>(),"source":source});
                    output.as_object_mut().unwrap().extend(model_capabilities(row));output
                },
            );
        }
        output.into_values().collect()
    }

    let mut models = serde_json::Map::new();
    // Saved IDs remain available even when the CLI has never populated a cache.
    if let Some(settings) = options
        .settings_path
        .as_deref()
        .and_then(|path| load_settings(path).ok())
    {
        if let Some(model) = settings
            .agents
            .get("codex")
            .and_then(|profile| profile.model.as_deref())
        {
            let rows = collect_models(&serde_json::json!([{"id":model}]), "local_config");
            if !rows.is_empty() {
                models.insert("codex".into(), serde_json::json!({"models":rows}));
            }
        }
    }
    let Some(home) = options.home_directory.as_deref() else {
        return serde_json::json!({"models":models,"paseo_backends":[],"live":false,"note":"未发现本机模型缓存，可使用默认模型或自定义 ID"});
    };
    let codex_home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    let providers = [
        ("codex", codex_home),
        ("claude", home.join(".claude")),
        ("grok", home.join(".grok")),
        ("gemini", home.join(".gemini")),
    ];
    for (provider, root) in providers {
        let cache = read_object(&root.join("models_cache.json"));
        let rows = collect_models(&cache["models"], "local_cache");
        if !rows.is_empty() {
            let entry = models
                .entry(provider)
                .or_insert_with(|| serde_json::json!({"models":[]}));
            let mut merged: BTreeMap<String, serde_json::Value> = entry["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| row["id"].as_str().map(|id| (id.to_owned(), row.clone())))
                .collect();
            for row in rows {
                merged
                    .entry(row["id"].as_str().unwrap_or_default().to_owned())
                    .or_insert(row);
            }
            entry["models"] = serde_json::Value::Array(merged.into_values().collect());
        }
    }

    let claude_settings = read_object(&home.join(".claude/settings.json"));
    if let Some(environment) = claude_settings["env"].as_object() {
        let mut rows = Vec::new();
        for key in [
            "ANTHROPIC_MODEL",
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        ] {
            if let Some(id) = environment.get(key).and_then(serde_json::Value::as_str) {
                rows.push(serde_json::json!({"id":id}));
            }
        }
        let rows = collect_models(&serde_json::Value::Array(rows), "local_config");
        if !rows.is_empty() {
            let entry = models
                .entry("claude")
                .or_insert_with(|| serde_json::json!({"models":[]}));
            let mut merged: BTreeMap<String, serde_json::Value> = entry["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| row["id"].as_str().map(|id| (id.to_owned(), row.clone())))
                .collect();
            for row in rows {
                merged.insert(row["id"].as_str().unwrap_or_default().to_owned(), row);
            }
            entry["models"] = serde_json::Value::Array(merged.into_values().collect());
        }
    }
    serde_json::json!({
        "models": models,
        "paseo_backends": [],
        "live": false,
        "note": "模型目录来自本机缓存或配置，不代表账户鉴权或实际调用能力"
    })
}

/// Refresh model suggestions from installed CLIs while retaining local cache
/// results when a CLI is unavailable or its catalog command fails.
pub fn model_catalog(
    options: &DiscoveryOptions,
    available: &BTreeMap<&'static str, ProviderAvailability>,
    cwd: &Path,
) -> serde_json::Value {
    use crate::execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts};
    use std::ffi::OsString;

    const OUTPUT_LIMIT: usize = 256 * 1024;
    const COMMAND_TIMEOUT: Duration = Duration::from_secs(4);

    fn command_output(program: &Path, args: &[&str], cwd: &Path) -> Option<String> {
        let no_stop_requested = || false;
        let result = run_with_limits(
            &ExecutionRequest {
                program: program.to_path_buf(),
                args: args.iter().map(OsString::from).collect(),
                cwd: cwd.to_path_buf(),
                environment: vec![(OsString::from("NO_COLOR"), OsString::from("1"))],
            },
            ExecutionTimeouts {
                turn_timeout: COMMAND_TIMEOUT,
                idle_timeout: COMMAND_TIMEOUT,
            }
            .with_stop_request(&no_stop_requested)
            .with_output_limit(OUTPUT_LIMIT),
            |_| {},
        )
        .ok()?;
        if !result.status.success() || result.timed_out || result.interruption.is_some() {
            return None;
        }
        String::from_utf8(result.stdout).ok()
    }

    fn rows(value: &serde_json::Value, source: &str) -> Vec<serde_json::Value> {
        let mut candidates = Vec::new();
        match value {
            serde_json::Value::Array(items) => candidates.extend(items.iter().cloned()),
            serde_json::Value::Object(items) => {
                if let Some(models) = items.get("models") {
                    return rows(models, source);
                }
                candidates.extend(items.iter().map(|(id, item)| {
                    let mut row = item.get("info").unwrap_or(item).clone();
                    if let Some(object) = row.as_object_mut() {
                        object.entry("_key").or_insert_with(|| id.clone().into());
                    }
                    row
                }));
            }
            _ => return vec![],
        }
        let mut unique = BTreeMap::new();
        for item in candidates.into_iter().take(5000) {
            if item["hidden"] == true || item["visibility"] == "hide" {
                continue;
            }
            let Some(id) = item["id"]
                .as_str()
                .or_else(|| item["slug"].as_str())
                .or_else(|| item["_key"].as_str())
                .filter(|id| {
                    !id.is_empty() && id.len() <= 200 && !id.chars().any(char::is_control)
                })
            else {
                continue;
            };
            let label = item["display_name"]
                .as_str()
                .or_else(|| item["name"].as_str())
                .or_else(|| item["model"].as_str())
                .unwrap_or(id);
            unique.insert(
                id.to_owned(),
                {
                    let mut output=serde_json::json!({"id":id,"label":label.chars().take(200).collect::<String>(),"source":source});
                    output.as_object_mut().unwrap().extend(model_capabilities(&item));output
                },
            );
        }
        unique.into_values().collect()
    }

    fn merge(
        catalog: &mut serde_json::Value,
        provider: &str,
        discovered: Vec<serde_json::Value>,
        note: &str,
    ) {
        if discovered.is_empty() {
            return;
        }
        let entry = catalog["models"]
            .as_object_mut()
            .expect("catalog models are an object")
            .entry(provider.to_owned())
            .or_insert_with(|| serde_json::json!({"models":[]}));
        let mut merged: BTreeMap<String, serde_json::Value> = entry["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["id"].as_str().map(|id| (id.to_owned(), row.clone())))
            .collect();
        for row in discovered {
            if let Some(id) = row["id"].as_str() {
                merged.insert(id.to_owned(), row);
            }
        }
        *entry = serde_json::json!({"models":merged.into_values().collect::<Vec<_>>(),"note":note});
    }

    let mut catalog = local_model_catalog(options);
    let cli_models = catalog["models"].clone();
    let mut codex_gateway = false;
    // CLI caches belong to the account/provider that produced them. A custom
    // gateway has its own available IDs; saved manual input is not availability evidence.
    if let Some(profile) = options.settings_path.as_deref().and_then(|p|load_settings(p).ok()).and_then(|mut s|s.agents.remove("codex")) {
        if custom_codex_gateway(&profile) {
            codex_gateway = true;
            catalog["models"]["codex"] = serde_json::json!({"models":[],"authoritative":true});
        }
    }
    let mut backends = Vec::new();
    let paseo = match available.get("paseo") {
        Some(ProviderAvailability::Available(path)) => Some(path.clone()),
        _ => None,
    };
    if let Some(paseo) = paseo.as_ref() {
        if let Some(output) = command_output(paseo, &["provider", "ls", "--json"], cwd) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&output) {
                if let Some(items) = value.as_array() {
                    for item in items.iter().take(100) {
                        let Some(id) = item["provider"].as_str().filter(|id| {
                            !id.is_empty()
                                && id.len() <= 100
                                && id
                                    .chars()
                                    .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
                        }) else {
                            continue;
                        };
                        backends.push(serde_json::json!({
                            "id":id,
                            "label":item["label"].as_str().unwrap_or(id).chars().take(100).collect::<String>(),
                            "available":item["status"] == "available",
                            "status":item["status"],
                            "models":[],
                            "source":"paseo_cli"
                        }));
                    }
                }
            }
        }
    }
    let mut queries = Vec::new();
    if let Some(ProviderAvailability::Available(program)) = available.get("codex") {
        queries.push(("codex".to_owned(), true, program.clone(), vec![]));
    }
    if let Some(program) = paseo.as_ref() {
        for backend in backends
            .iter()
            .filter(|backend| backend["available"] == true || backend["status"] == "loading")
            .take(8)
        {
            let id = backend["id"].as_str().unwrap_or_default();
            queries.push((
                id.to_owned(),
                false,
                program.clone(),
                vec![
                    "provider".to_owned(),
                    "models".into(),
                    id.into(),
                    "--json".into(),
                ],
            ));
        }
    }
    for provider in ["grok", "cursor"] {
        if let Some(ProviderAvailability::Available(program)) = available.get(provider) {
            queries.push((
                provider.to_owned(),
                true,
                program.clone(),
                vec!["models".to_owned()],
            ));
        }
    }
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = queries
            .iter()
            .map(|(id, native, program, args)| {
                scope.spawn(move || {
                    let arguments: Vec<&str> = args.iter().map(String::as_str).collect();
                    (
                        id.clone(),
                        *native,
                        if id == "codex" && *native {
                            codex_models::query(program, cwd, options.settings_path.as_deref())
                                .ok()
                                .map(|rows| serde_json::json!({"models":rows}).to_string())
                        } else {
                            command_output(program, &arguments, cwd)
                        },
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .collect::<Vec<_>>()
    });

    for (id, native, output) in results {
        let Some(output) = output else {
            if id == "codex" && native {
                let entry = catalog["models"]
                    .as_object_mut()
                    .unwrap()
                    .entry("codex")
                    .or_insert_with(|| serde_json::json!({"models":[]}));
                entry["note"] =
                    "Codex 模型目录查询未完成，保留本机缓存及已配置模型；可重试读取或填写模型 ID"
                        .into();
            }
            continue;
        };
        let parsed = serde_json::from_str::<serde_json::Value>(&output).ok();
        let discovered = if let Some(value) = parsed {
            rows(&value, if id=="codex" && codex_gateway { "gateway_api" } else if native { "native_cli" } else { "paseo_cli" })
        } else {
            let grok = id == "grok";
            let mut in_list = !grok;
            let mut parsed = Vec::new();
            for line in output.lines().map(str::trim) {
                if line == "Available models:" {
                    in_list = true;
                    continue;
                }
                if !in_list {
                    continue;
                }
                let line = line.trim_start_matches(['-', '*', ' ']);
                let candidate = line
                    .split_once(" - ")
                    .or_else(|| line.split_once(" – "))
                    .map_or(line, |(id, _)| id)
                    .trim_end_matches(" (default)")
                    .trim();
                if candidate.len() > 1
                    && candidate.len() <= 200
                    && candidate
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._:/[]-".contains(c))
                {
                    parsed.push(serde_json::json!({"id":candidate}));
                }
            }
            rows(&serde_json::Value::Array(parsed), "native_cli")
        };
        if native && id=="codex" && codex_gateway {
            catalog["models"]["codex"] = serde_json::json!({"models":discovered,"authoritative":true,"note":"当前网关和密钥返回的模型目录，未发起模型调用"});
        } else if native {
            merge(
                &mut catalog,
                &id,
                discovered,
                "本机缓存及 CLI 模型目录，未发起模型调用",
            );
        } else {
            if let Some(backend) = backends.iter_mut().find(|backend| backend["id"] == id) {
                backend["models"] = serde_json::Value::Array(discovered.clone());
            }
            // Paseo owns its own account. Keep those models under the daemon
            // backend; never merge them into a directly configured gateway.
            if !(id=="codex" && codex_gateway) {
                merge(&mut catalog, &id, discovered, "本机缓存及 Paseo provider 目录，未发起模型调用");
            }
        }
    }
    if let Some(settings)=options.settings_path.as_deref().and_then(|path|load_settings(path).ok()) {
        catalog["default_models"]=serde_json::json!(settings.agents.iter().filter_map(|(id,p)|p.model.as_deref().filter(|s|!s.is_empty()).map(|model|(id.clone(),model.to_owned()))).collect::<BTreeMap<_,_>>());
        catalog["connections"]=serde_json::json!(settings.agents.iter().map(|(id,profile)| {
            (id.clone(), serde_json::json!({"api_configured":profile.auth_mode.as_deref()==Some("api_key")
                && profile.api_key().is_some_and(|key|!key.trim().is_empty()),"cli_supported":!["glm","deepseek"].contains(&id.as_str())}))
        }).collect::<BTreeMap<_,_>>());
    }
    catalog["cli_models"] = cli_models;
    catalog["paseo_backends"] = serde_json::Value::Array(backends);
    catalog["live"] = serde_json::Value::Bool(true);
    catalog["note"] = serde_json::Value::String(
        "目录查询来自本机 CLI、缓存或配置，不代表账户鉴权或实际模型调用能力".into(),
    );
    catalog
}

const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const PROBE_OUTPUT_LIMIT: usize = 65_536;
const PROBE_POLL_INTERVAL: Duration = Duration::from_millis(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeCompletion {
    Exited,
    TimedOut,
    OutputLimit,
}

#[derive(Debug)]
pub struct VersionProbe {
    pub completion: ProbeCompletion,
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Start the resolved executable with only `--version` and closed stdin.
/// The probe has an eight-second deadline and retains at most 65,536 bytes
/// across both streams, preserving each stream's byte order.
pub fn probe_version(
    provider: &ProviderAvailability,
    cwd: &Path,
) -> Result<Option<VersionProbe>, ExecutionError> {
    let ProviderAvailability::Available(program) = provider else {
        return Ok(None);
    };
    let started = Instant::now();
    let mut command = crate::execution::background_command(program);
    crate::execution::restore_desktop_environment(&mut command);
    command
        .arg("--version")
        .current_dir(cwd)
        .stdin(Stdio::null());

    #[cfg(unix)]
    let (stdout, stderr) = (
        probe_socket(|stdio| {
            command.stdout(stdio);
        })
        .map_err(ExecutionError::Spawn)?,
        probe_socket(|stdio| {
            command.stderr(stdio);
        })
        .map_err(ExecutionError::Spawn)?,
    );
    #[cfg(windows)]
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(ExecutionError::Spawn)?;
    // Drop the parent's copies of the write ends before looking for EOF.
    drop(command);
    #[cfg(windows)]
    let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());

    let result = collect_version(&mut child, stdout, stderr, started);
    if result.is_err() {
        // Reap the child on collection errors whenever termination succeeds.
        let _ = stop_probe(&mut child);
    }
    result.map(Some).map_err(ExecutionError::Wait)
}

#[cfg(unix)]
fn probe_socket(attach: impl FnOnce(Stdio)) -> io::Result<std::os::unix::net::UnixStream> {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    let (reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    attach(OwnedFd::from(writer).into());
    Ok(reader)
}

#[cfg(unix)]
trait ProbePipe: Read {}
#[cfg(unix)]
impl ProbePipe for std::os::unix::net::UnixStream {}
#[cfg(windows)]
trait ProbePipe: Read + std::os::windows::io::AsRawHandle {}
#[cfg(windows)]
impl ProbePipe for std::process::ChildStdout {}
#[cfg(windows)]
impl ProbePipe for std::process::ChildStderr {}

#[cfg(windows)]
fn read_probe_pipe(pipe: &mut impl ProbePipe, buffer: &mut [u8]) -> io::Result<usize> {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn PeekNamedPipe(
            pipe: *mut c_void,
            buffer: *mut c_void,
            size: u32,
            read: *mut u32,
            available: *mut u32,
            remaining: *mut u32,
        ) -> i32;
    }
    let mut available = 0;
    // The pipe is owned for the duration of the call and only this reader drains it.
    let ok = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut available,
            null_mut(),
        )
    };
    if ok == 0 {
        let error = io::Error::last_os_error();
        return match error.kind() {
            io::ErrorKind::BrokenPipe => Ok(0),
            _ => Err(error),
        };
    }
    if available == 0 {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    let count = buffer.len().min(available as usize);
    pipe.read(&mut buffer[..count])
}

fn collect_version(
    child: &mut Child,
    stdout: impl ProbePipe,
    stderr: impl ProbePipe,
    started: Instant,
) -> io::Result<VersionProbe> {
    let mut stdout = Some(stdout);
    let mut stderr = Some(stderr);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut buffer = [0; 8192];
    let (completion, status) = loop {
        let remaining_time = PROBE_TIMEOUT.saturating_sub(started.elapsed());
        if remaining_time.is_zero() {
            break (ProbeCompletion::TimedOut, stop_probe(child)?);
        }
        let remaining_bytes = PROBE_OUTPUT_LIMIT - out.len() - err.len();
        let a = capture_probe_chunk(&mut stdout, &mut out, &mut buffer, remaining_bytes)?;
        let b = capture_probe_chunk(&mut stderr, &mut err, &mut buffer, remaining_bytes - a.0)?;
        if a.1 || b.1 {
            break (ProbeCompletion::OutputLimit, stop_probe(child)?);
        }
        if stdout.is_none() && stderr.is_none() {
            if let Some(status) = child.try_wait()? {
                break (ProbeCompletion::Exited, status);
            }
        }
        if a.0 == 0 && b.0 == 0 {
            std::thread::sleep(PROBE_POLL_INTERVAL.min(remaining_time));
        }
    };
    Ok(VersionProbe {
        completion,
        status,
        stdout: out,
        stderr: err,
    })
}

// The extra read byte distinguishes output exactly at the limit from overflow.
fn capture_probe_chunk(
    pipe: &mut Option<impl ProbePipe>,
    output: &mut Vec<u8>,
    buffer: &mut [u8],
    remaining: usize,
) -> io::Result<(usize, bool)> {
    let Some(reader) = pipe else {
        return Ok((0, false));
    };
    let size = buffer.len().min(remaining + 1);
    #[cfg(unix)]
    let read = reader.read(&mut buffer[..size]);
    #[cfg(windows)]
    let read = read_probe_pipe(reader, &mut buffer[..size]);
    match read {
        Ok(0) => {
            *pipe = None;
            Ok((0, false))
        }
        Ok(count) => {
            let captured = count.min(remaining);
            output.extend_from_slice(&buffer[..captured]);
            Ok((captured, count > remaining))
        }
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) =>
        {
            Ok((0, false))
        }
        Err(error) => Err(error),
    }
}

fn stop_probe(child: &mut Child) -> io::Result<ExitStatus> {
    if let Some(status) = child.try_wait()? {
        return Ok(status);
    }
    if let Err(error) = child.kill() {
        return child.try_wait()?.ok_or(error);
    }
    child.wait()
}

const SETTINGS_LIMIT: usize = 256 * 1024;
static SETTINGS_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Public status contains only known provider IDs and flags.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct PublicSettings {
    pub initialized: bool,
    pub agents: BTreeMap<&'static str, PublicProfile>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct PublicProfile {
    pub enabled: Option<bool>,
    pub api_key_set: bool,
}

/// Read local settings. A missing file represents empty settings.
pub fn load_settings(path: impl AsRef<Path>) -> io::Result<ProviderSettings> {
    let Some(bytes) = read_settings_bytes(path.as_ref())? else {
        return Ok(ProviderSettings::default());
    };
    let (_, settings) = decode_settings(&bytes)?;
    Ok(settings)
}

/// Read a shareable summary without exposing any configured strings.
pub fn public_settings(path: impl AsRef<Path>) -> io::Result<PublicSettings> {
    Ok(summarize_settings(&load_settings(path)?))
}

fn profile_revision(profile: Option<&Value>) -> String {
    crate::execution_evidence::digest(profile.unwrap_or(&Value::Null).to_string().as_bytes())
}

/// Read one credential profile and its revision from the same atomic file snapshot.
pub(crate) fn profile_snapshot(
    path: &Path,
    provider: &str,
) -> io::Result<(ProviderProfile, String)> {
    let (document, mut settings) = match read_settings_bytes(path)? {
        Some(bytes) => decode_settings(&bytes)?,
        None => (serde_json::json!({}), ProviderSettings::default()),
    };
    Ok((
        settings.agents.remove(provider).unwrap_or_default(),
        profile_revision(document.get("agents").and_then(|a| a.get(provider))),
    ))
}

/// Explicit local editing endpoint. Keep the ordinary discovery summary redacted.
/// Only known non-secret fields of the selected profile may leave private storage.
pub fn editable_profile(path: impl AsRef<Path>, provider: &str) -> io::Result<Value> {
    if !ADAPTERS.iter().any(|&(id, _)| id == provider) {
        return Err(invalid_settings("unknown provider"));
    }
    let document = match read_settings_bytes(path.as_ref())? {
        Some(bytes) => decode_settings(&bytes)?.0,
        None => serde_json::json!({}),
    };
    let stored = document.get("agents").and_then(|a| a.get(provider));
    let mut fields = serde_json::Map::new();
    for key in [
        "model",
        "endpoint",
        "executable",
        "auth_mode",
        "provider_type",
    ] {
        if let Some(value) = stored.and_then(|p| p.get(key)).filter(|v| !v.is_null()) {
            let text = value
                .as_str()
                .ok_or_else(|| invalid_settings("invalid provider editing field"))?;
            // A hand-edited settings file may predate URL validation. Do not expose
            // credentials embedded in an invalid endpoint through the editor.
            if key == "endpoint" && !text.is_empty() && !valid_endpoint(text) {
                return Err(invalid_settings(
                    "已保存的服务地址无效，请在本地配置中移除账号、查询参数或片段后重新读取",
                ));
            }
            fields.insert(key.into(), text.into());
        }
    }
    if let Some(enabled) = stored
        .and_then(|p| p.get("enabled"))
        .filter(|v| !v.is_null())
    {
        fields.insert(
            "enabled".into(),
            enabled
                .as_bool()
                .ok_or_else(|| invalid_settings("invalid provider enabled field"))?
                .into(),
        );
    }
    let key_set = stored
        .and_then(|p| p.get("api_key"))
        .and_then(Value::as_str)
        .is_some_and(|k| !k.is_empty());
    Ok(
        serde_json::json!({"id":provider,"profile":fields,"api_key_set":key_set,"revision":profile_revision(stored),
        "capabilities":{
            "auth_modes":if matches!(provider,"cursor"|"antigravity"|"paseo"){vec!["existing"]}else{vec!["existing","api_key"]},
            "endpoint":matches!(provider,"codex"|"claude"|"hermes"|"kimi"|"glm"|"deepseek"),
            "provider_types":if provider=="kimi"{vec!["kimi","openai","anthropic"]}else{vec![]},
            "install":crate::agent_installation::supported(provider)
        }}),
    )
}

fn summarize_settings(settings: &ProviderSettings) -> PublicSettings {
    PublicSettings {
        initialized: settings.initialized,
        agents: ADAPTERS
            .iter()
            .map(|&(id, _)| {
                let profile = settings.agents.get(id);
                (
                    id,
                    PublicProfile {
                        enabled: profile.and_then(|profile| profile.enabled),
                        api_key_set: profile
                            .and_then(ProviderProfile::api_key)
                            .is_some_and(|key| !key.is_empty()),
                    },
                )
            })
            .collect(),
    }
}

fn decode_settings(bytes: &[u8]) -> io::Result<(Value, ProviderSettings)> {
    let invalid_format = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid provider settings format",
        )
    };
    let document: Value = serde_json::from_slice(bytes).map_err(|_| invalid_format())?;
    let fields = document.as_object().ok_or_else(invalid_format)?;
    if let Some(agents) = fields.get("agents") {
        let agents = agents.as_object().ok_or_else(invalid_format)?;
        if agents.values().any(|profile| !profile.is_object()) {
            return Err(invalid_format());
        }
    }
    // Deserialize from the original bytes to retain duplicate-field checks.
    let settings = serde_json::from_slice(bytes).map_err(|_| invalid_format())?;
    Ok((document, settings))
}

fn read_settings_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid provider settings file",
            ))
        }
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(SETTINGS_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > SETTINGS_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "provider settings exceed size limit",
        ));
    }
    Ok(Some(bytes))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsUpdate {
    agents: Vec<ProfileUpdate>,
    #[serde(default)]
    complete: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileUpdate {
    id: String,
    #[serde(default, deserialize_with = "supplied")]
    revision: Option<String>,
    #[serde(default, deserialize_with = "supplied")]
    enabled: Option<bool>,
    #[serde(default)]
    clear_api_key: bool,
    #[serde(default, deserialize_with = "supplied")]
    model: Option<String>,
    #[serde(default, deserialize_with = "supplied")]
    endpoint: Option<String>,
    #[serde(default, deserialize_with = "supplied")]
    executable: Option<String>,
    #[serde(default, deserialize_with = "supplied")]
    api_key: Option<String>,
    #[serde(default, deserialize_with = "supplied")]
    auth_mode: Option<String>,
    #[serde(default, deserialize_with = "supplied")]
    provider_type: Option<String>,
}

fn supplied<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Apply a batch of agent profile updates in a caller-controlled local directory.
/// The JSON object contains an `agents` array and an optional `complete` flag.
/// Writers to the same settings file serialize via a sibling lock.
/// Internationalized endpoint text is preserved as entered after trimming.
pub fn save_settings(path: impl AsRef<Path>, update: &Value) -> io::Result<PublicSettings> {
    if update
        .get("agents")
        .and_then(Value::as_array)
        .is_none_or(|rows| rows.iter().any(|row| !row.is_object()))
    {
        return Err(invalid_settings(
            "provider settings require an array of profile objects",
        ));
    }
    let update: SettingsUpdate = SettingsUpdate::deserialize(update)
        .map_err(|_| invalid_settings("invalid provider settings update fields or types"))?;
    let mut seen = BTreeSet::new();
    for row in &update.agents {
        if !ADAPTERS.iter().any(|&(id, _)| id == row.id) || !seen.insert(&row.id) {
            return Err(invalid_settings("unknown or duplicate provider"));
        }
    }

    let path = path.as_ref();
    let mut lock_name = path
        .file_name()
        .ok_or_else(|| invalid_settings("settings path requires a filename"))?
        .to_os_string();
    lock_name.push(".lock");
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_file_name(lock_name))?;
    lock.lock()?;

    let mut document = if let Some(bytes) = read_settings_bytes(path)? {
        decode_settings(&bytes)?.0
    } else {
        serde_json::json!({})
    };
    let fields = document
        .as_object_mut()
        .ok_or_else(|| invalid_settings("invalid provider settings format"))?;
    let agents = fields
        .entry("agents")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| invalid_settings("invalid provider profiles"))?;
    for row in update.agents {
        if row
            .revision
            .as_ref()
            .is_some_and(|revision| *revision != profile_revision(agents.get(&row.id)))
        {
            return Err(invalid_settings(
                "执行器配置已变化，请重新读取后再保存；当前编辑内容仍保留",
            ));
        }
        let profile = agents
            .entry(&row.id)
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .ok_or_else(|| invalid_settings("invalid provider profile"))?;
        apply_profile(row, profile)?;
    }
    let initialized = fields
        .get("initialized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    fields.insert(
        "initialized".into(),
        (initialized || update.complete).into(),
    );
    fields.insert("version".into(), 1.into());

    let mut bytes = serde_json::to_vec(&document)
        .map_err(|_| invalid_settings("cannot encode provider settings"))?;
    bytes.push(b'\n');
    if bytes.len() > SETTINGS_LIMIT {
        return Err(invalid_settings("provider settings exceed size limit"));
    }
    let (_, settings) = decode_settings(&bytes)?;
    let summary = summarize_settings(&settings);
    write_private_settings(path, &bytes)?;
    Ok(summary)
}

fn apply_profile(
    row: ProfileUpdate,
    profile: &mut serde_json::Map<String, Value>,
) -> io::Result<()> {
    for (field, value, limit) in [
        ("model", row.model, 200),
        ("endpoint", row.endpoint, 2000),
        ("executable", row.executable, 4000),
        ("api_key", row.api_key, 8192),
        ("auth_mode", row.auth_mode, 20),
        ("provider_type", row.provider_type, 20),
    ] {
        if let Some(value) = value {
            if value.chars().count() > limit || value.chars().any(char::is_control) {
                return Err(invalid_settings("invalid provider settings text"));
            }
            let value = value.trim();
            if field != "api_key" || !value.is_empty() {
                profile.insert(field.into(), value.into());
            }
        }
    }
    if let Some(enabled) = row.enabled {
        profile.insert("enabled".into(), enabled.into());
    }
    if row.clear_api_key {
        profile.remove("api_key");
    }
    validate_profile(&row.id, profile)
}

fn validate_profile(id: &str, profile: &serde_json::Map<String, Value>) -> io::Result<()> {
    let get = |field: &str| profile.get(field).and_then(Value::as_str);
    let auth_mode = get("auth_mode").unwrap_or("existing");
    if !matches!(auth_mode, "existing" | "api_key")
        || (auth_mode == "api_key" && matches!(id, "antigravity" | "cursor" | "paseo"))
    {
        return Err(invalid_settings("unsupported provider authentication mode"));
    }
    if get("provider_type")
        .is_some_and(|value| id != "kimi" || !matches!(value, "kimi" | "openai" | "anthropic"))
    {
        return Err(invalid_settings("unsupported provider interface type"));
    }
    if let Some(endpoint) = get("endpoint").filter(|value| !value.is_empty()) {
        if !matches!(
            id,
            "codex" | "claude" | "hermes" | "kimi" | "glm" | "deepseek"
        ) || !valid_endpoint(endpoint)
        {
            return Err(invalid_settings("provider endpoint must be a valid HTTP(S) URL without credentials, query, or fragment"));
        }
    }
    if let Some(value) = get("executable").filter(|value| !value.is_empty()) {
        let path = Path::new(value);
        if !path.is_absolute()
            && !(path
                .strip_prefix("~")
                .is_ok_and(|rest| !rest.as_os_str().is_empty())
                && env::home_dir().is_some_and(|home| home.is_absolute()))
        {
            return Err(invalid_settings(
                "provider executable requires an absolute path",
            ));
        }
    }
    if id == "kimi"
        && auth_mode == "api_key"
        && get("api_key").is_some_and(|key| !key.is_empty())
        && get("model").unwrap_or_default().is_empty()
    {
        return Err(invalid_settings("Kimi API key mode requires a model"));
    }
    Ok(())
}

fn invalid_settings(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn valid_endpoint(endpoint: &str) -> bool {
    let Some((scheme, rest)) = endpoint.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let port = if let Some(ipv6) = authority.strip_prefix('[') {
        let Some((host, suffix)) = ipv6.split_once(']') else {
            return false;
        };
        if host.parse::<Ipv6Addr>().is_err() {
            return false;
        }
        suffix
    } else {
        let end = authority.find(':').unwrap_or(authority.len());
        let (host, suffix) = authority.split_at(end);
        let mapper = Uts46Mapper::new();
        let mapped: String = mapper.map_normalize(host.chars()).collect();
        let host = mapped.strip_suffix('.').unwrap_or(&mapped);
        if host.chars().count() > 253
            || !host.split('.').all(|label| {
                !label.is_empty()
                    && label.chars().count() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.chars().all(|character| {
                        character.is_ascii_alphanumeric()
                            || character == '-'
                            || (!character.is_ascii() && character != '\u{fffd}')
                    })
            })
        {
            return false;
        }
        suffix
    };
    if !port.is_empty()
        && !port.strip_prefix(':').is_some_and(|value| {
            value.bytes().all(|byte| byte.is_ascii_digit()) && value.parse::<u16>().is_ok()
        })
    {
        return false;
    }
    let mut path = path.chars();
    while let Some(character) = path.next() {
        if character == '%' {
            if !(0..2).all(|_| path.next().is_some_and(|hex| hex.is_ascii_hexdigit())) {
                return false;
            }
        } else if !character.is_ascii_alphanumeric()
            && !"-._~!$&'()*+,;=:@/".contains(character)
            && !is_iri_path_character(character)
        {
            return false;
        }
    }
    true
}

fn is_iri_path_character(character: char) -> bool {
    // RFC 3987 ucschar ranges for internationalized paths.
    let code = u32::from(character);
    matches!(code, 0xa0..=0xd7ff | 0xf900..=0xfdcf | 0xfdf0..=0xffef)
        || ((0x10000..=0xdfffd).contains(&code) || (0xe1000..=0xefffd).contains(&code))
            && code & 0xffff <= 0xfffd
}

pub(crate) fn write_private_settings(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (temporary, mut file) = loop {
        let sequence = SETTINGS_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_file_name(format!(
            ".provider-settings-{}-{sequence}.tmp",
            std::process::id()
        ));
        match create_private_settings_file(&temporary) {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        #[cfg(windows)]
        require_persistent_acls(&file)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        crate::storage::replace_run_file(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(unix)]
fn create_private_settings_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(windows)]
fn require_persistent_acls(file: &File) -> io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetVolumeInformationByHandleW(
            file: *mut c_void,
            volume: *mut u16,
            volume_len: u32,
            serial: *mut u32,
            component_len: *mut u32,
            flags: *mut u32,
            filesystem: *mut u16,
            filesystem_len: u32,
        ) -> i32;
    }
    let mut flags = 0;
    let result = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    };
    const FILE_PERSISTENT_ACLS: u32 = 0x8;
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    if flags & FILE_PERSISTENT_ACLS == 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "provider settings require a filesystem with persistent access controls",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn create_private_settings_file(path: &Path) -> io::Result<File> {
    use std::ffi::c_void;
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use std::ptr::{null_mut, NonNull};

    #[repr(C)]
    struct SecurityAttributes {
        length: u32,
        descriptor: *mut c_void,
        inherit: i32,
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text: *const u16,
            revision: u32,
            descriptor: *mut *mut c_void,
            size: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut SecurityAttributes,
            disposition: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    let wide_path: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide_path.contains(&0) {
        return Err(invalid_settings("invalid provider settings path"));
    }
    let wide_path: Vec<u16> = wide_path.into_iter().chain(Some(0)).collect();
    // Protected DACL grants access to the file owner and Local System.
    let acl: Vec<u16> = "D:P(A;;GA;;;OW)(A;;GA;;;SY)"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut descriptor = null_mut();
    // The descriptor is allocated by Windows and remains live until CreateFileW returns.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    };
    if converted == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut security = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor,
        inherit: 0,
    };
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_NEW: u32 = 1;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    let handle = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            GENERIC_WRITE | FILE_READ_ATTRIBUTES,
            0,
            &mut security,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    let result = if handle as isize == -1 {
        Err(io::Error::last_os_error())
    } else {
        let handle =
            NonNull::new(handle).ok_or_else(|| io::Error::other("invalid settings file handle"));
        handle.map(|handle| unsafe { File::from_raw_handle(handle.as_ptr()) })
    };
    unsafe { LocalFree(descriptor) };
    result
}

fn find_binary(dir: &Path, name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let suffixes = [".com", ".exe", ".bat", ".cmd"];
    #[cfg(not(windows))]
    let suffixes = [""];
    suffixes
        .iter()
        .map(|suffix| dir.join(format!("{name}{suffix}")))
        .find_map(|path| {
            #[cfg(windows)]
            if name == "codex" {
                return windows_codex::normalize(&path);
            }
            is_executable(&path).then_some(path)
        })
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        unsafe extern "C" {
            fn access(path: *const std::ffi::c_char, mode: std::ffi::c_int) -> std::ffi::c_int;
        }
        const X_OK: std::ffi::c_int = 1;
        // The C string lives through the call and access only reads it.
        CString::new(path.as_os_str().as_bytes())
            .is_ok_and(|path| unsafe { access(path.as_ptr(), X_OK) == 0 })
    }
    #[cfg(windows)]
    {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["com", "exe", "bat", "cmd"]
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            })
    }
}

#[cfg(test)]
mod capability_tests {
    use super::*;
    #[test]
    fn only_declared_reasoning_levels_are_forwarded_without_private_metadata(){
        for row in [serde_json::json!({}),serde_json::json!({"supported_reasoning_efforts":"high"})]{assert!(model_capabilities(&row).is_empty());}
        let row=serde_json::json!({"supportedReasoningEfforts":[{"reasoningEffort":"high"},{"reasoning_effort":"low"},"medium","high","unsupported",null],"private_key":"never forwarded"});
        assert_eq!(serde_json::Value::Object(model_capabilities(&row)),serde_json::json!({"supported_reasoning_efforts":["high","low","medium"]}));
        assert_eq!(serde_json::Value::Object(model_capabilities(&serde_json::json!({"supported_reasoning_efforts":[]}))),serde_json::json!({"supported_reasoning_efforts":[]}));
    }
}
