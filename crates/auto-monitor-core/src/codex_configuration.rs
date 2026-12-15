//! Invocation-scoped Codex configuration shared by tasks, catalogs and diagnostics.
use crate::providers::ProviderProfile;
use std::io;

/// Never put credentials in argv or change the user's config/auth files.
pub fn arguments(profile: &ProviderProfile) -> io::Result<Vec<String>> {
    // Reuse validation, including missing API keys and invalid endpoints.
    crate::providers::role_environment("codex", profile, None)?;
    let mut values = Vec::new();
    if profile.auth_mode.as_deref() == Some("api_key") {
        let endpoint = profile
            .endpoint
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("https://api.openai.com/v1");
        values.extend([
            "model_provider=\"auto_monitor\"".to_owned(),
            "model_providers.auto_monitor.name=\"Auto Monitor\"".to_owned(),
            format!("model_providers.auto_monitor.base_url={}", quoted(endpoint)),
            "model_providers.auto_monitor.env_key=\"OPENAI_API_KEY\"".to_owned(),
            "model_providers.auto_monitor.wire_api=\"responses\"".to_owned(),
            "model_providers.auto_monitor.requires_openai_auth=false".to_owned(),
        ]);
    } else if let Some(endpoint) = profile.endpoint.as_deref().filter(|s| !s.is_empty()) {
        values.push(format!(
            "model_providers.openai.base_url={}",
            quoted(endpoint)
        ));
        values.push("model_provider=\"openai\"".into());
    }
    Ok(values
        .into_iter()
        .flat_map(|value| ["-c".into(), value])
        .collect())
}

fn quoted(value: &str) -> String {
    // A TOML basic string; endpoint validation excludes control characters.
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn profile(value: serde_json::Value) -> ProviderProfile {
        serde_json::from_value(value).unwrap()
    }
    #[test]
    fn scoped_providers_validate_and_preserve_responses_auth_without_secrets_in_argv() {
        assert!(arguments(&ProviderProfile::default()).unwrap().is_empty());
        let absent = std::env::temp_dir()
            .join(format!("codex-absent-{}", std::process::id()))
            .join("settings.json");
        let (empty, revision) = crate::providers::profile_snapshot(&absent, "codex").unwrap();
        assert!(empty.api_key().is_none());
        assert!(!revision.is_empty());
        let existing = arguments(&profile(
            json!({"endpoint":"https://已有.example/v1/a%20b"}),
        ))
        .unwrap();
        assert!(existing.contains(&"model_provider=\"openai\"".into()));
        let config = existing[1].split_once('=').unwrap().1;
        let decoded: toml::Value = toml::from_str(&format!("url={config}")).unwrap();
        assert_eq!(
            decoded["url"].as_str(),
            Some("https://已有.example/v1/a%20b")
        );
        let api = arguments(&profile(
            json!({"auth_mode":"api_key","api_key":"synthetic-secret"}),
        ))
        .unwrap();
        assert!(api.contains(
            &"model_providers.auto_monitor.base_url=\"https://api.openai.com/v1\"".into()
        ));
        assert!(!api.join(" ").contains("synthetic-secret"));
        for value in [
            json!({"auth_mode":"api_key"}),
            json!({"endpoint":"https://user:secret@example.com"}),
            json!({"auth_mode":"unknown"}),
        ] {
            assert!(arguments(&profile(value)).is_err());
        }
    }
}
