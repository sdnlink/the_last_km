use auto_monitor_core::providers::{
    discover_providers, load_settings, public_settings, save_settings, DiscoveryOptions,
    ProviderAvailability,
};
use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const KEY: &str = "p03-synthetic-provider-key";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "provider-settings-{}-{now}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn path(&self) -> PathBuf {
        self.0.join("agents.json")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn save_initial(path: &Path) {
    save_settings(
        path,
        &json!({
            "complete": true,
            "agents": [{
                "id": "codex", "enabled": true, "auth_mode": "api_key",
                "model": "配置模型", "endpoint": "https://provider.example/v1", "api_key": KEY
            }]
        }),
    )
    .unwrap();
}

#[test]
fn empty_keys_retain_credentials_until_explicit_clear() {
    let fixture = Fixture::new();
    let path = fixture.path();
    assert!(!public_settings(&path).unwrap().initialized);
    assert!(!path.exists());
    save_initial(&path);
    let summary = save_settings(
        &path,
        &json!({
            "agents": [{"id": "codex", "model": "updated-model", "api_key": "   "}]
        }),
    )
    .unwrap();
    assert!(summary.initialized);
    assert_eq!(summary.agents["codex"].enabled, Some(true));
    assert!(summary.agents["codex"].api_key_set);
    assert_eq!(summary, public_settings(&path).unwrap());
    assert!(!serde_json::to_string(&summary).unwrap().contains(KEY));

    let local = load_settings(&path).unwrap();
    let codex = &local.agents["codex"];
    assert_eq!(codex.api_key(), Some(KEY));
    assert_eq!(codex.model.as_deref(), Some("updated-model"));
    assert_eq!(
        codex.endpoint.as_deref(),
        Some("https://provider.example/v1")
    );

    let cleared = save_settings(
        &path,
        &json!({"agents": [{
            "id": "codex", "api_key": "an-unused-synthetic-replacement", "clear_api_key": true
        }]}),
    )
    .unwrap();
    assert!(!cleared.agents["codex"].api_key_set);
    assert!(cleared.initialized);
    assert_eq!(
        load_settings(&path).unwrap().agents["codex"].api_key(),
        None
    );
    let bytes = fs::read(&path).unwrap();
    let disk: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(disk["version"], 1);
    assert_eq!(disk["agents"]["codex"]["auth_mode"], "api_key");
    assert!(disk["agents"]["codex"].get("api_key").is_none());
}

#[test]
fn embedded_url_credentials_alone_are_rejected_without_exposing_them() {
    let fixture = Fixture::new();
    let path = fixture.path();
    save_initial(&path);
    let original = fs::read(&path).unwrap();
    let username = "p03-synthetic-user";
    let password = "p03-synthetic-password";
    let update = json!({"agents": [{
        "id": "codex", "endpoint": format!("https://{username}:{password}@provider.example:8443/v1")
    }]});
    let error = save_settings(&path, &update).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("endpoint"));
    for diagnostic in [error.to_string(), format!("{error:?}")] {
        assert!(!diagnostic.contains(username));
        assert!(!diagnostic.contains(password));
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        load_settings(&path).unwrap().agents["codex"].api_key(),
        Some(KEY)
    );
    assert!(!serde_json::to_string(&public_settings(&path).unwrap())
        .unwrap()
        .contains(KEY));
}

#[test]
fn invalid_rows_reject_the_entire_batch() {
    let fixture = Fixture::new();
    let path = fixture.path();
    save_initial(&path);
    let original = fs::read(&path).unwrap();
    for invalid in [
        json!({"id":"unknown"}),
        json!({"id":"codex","enabled":"true"}),
        json!({"id":"codex","executable":"relative"}),
        json!({"id":"codex","endpoint":"file:///not-an-http-endpoint"}),
        json!({"id":"codex","endpoint":"https://provider.example?api_key=synthetic"}),
        json!({"id":"codex","endpoint":"https://provider.example/#fragment"}),
        json!({"id":"codex","endpoint":"https://provider.example:70000"}),
        json!({"id":"codex","endpoint":"https://@provider.example"}),
        json!({"id":"codex","endpoint":"https://provider.example\\other.example"}),
        json!({"id":"codex","model":"bad\nmodel"}),
        json!({"id":"codex","model":null}),
        json!({"id":"codex","unexpected":true}),
        json!({"id":"codex","command":"arbitrary shell command"}),
        json!({"id":"copilot","endpoint":"https://provider.example"}),
        json!({"id":"kimi","auth_mode":"api_key","api_key":"another-synthetic-key"}),
        json!({"id":"codex","provider_type":"openai"}),
        json!({"id":"kimi","provider_type":"unknown"}),
        json!({"id":"claude","model":"duplicate"}),
    ] {
        let update = json!({"agents": [{"id":"claude","model":"must-not-be-saved"}, invalid]});
        assert_eq!(
            save_settings(&path, &update).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    assert!(save_settings(&path, &json!({"agents": [], "typo": true})).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn positional_arrays_are_rejected_as_updates_and_profiles() {
    let fixture = Fixture::new();
    let path = fixture.path();
    save_initial(&path);
    let original = fs::read(&path).unwrap();
    let positional_profile = json!(["claude", true, false, "model", "", "", "", "existing", ""]);
    for update in [json!([[], true]), json!({"agents": [positional_profile]})] {
        assert_eq!(
            save_settings(&path, &update).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[test]
fn persisted_arrays_are_rejected_by_private_and_public_readers() {
    let fixture = Fixture::new();
    let path = fixture.path();
    for original in [
        br#"[true,{"codex":{}}]"#.as_slice(),
        br#"{"initialized":true,"agents":[]}"#,
        br#"{"initialized":true,"agents":{"codex":["",true,"model",null,null,null,"synthetic"]}}"#,
    ] {
        fs::write(&path, original).unwrap();
        let private_error = load_settings(&path)
            .err()
            .expect("invalid private settings");
        let public_error = public_settings(&path).expect_err("invalid public settings");
        for error in [private_error, public_error] {
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(!error.to_string().contains("synthetic"));
        }
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[test]
fn a_persisted_array_profile_blocks_saving_another_provider() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let original = b"{\n  \"agents\": {\"codex\": [\"\", true, \"model\", null, null, null, \"synthetic\"]}\n}\n";
    fs::write(&path, original).unwrap();
    let update = json!({"agents": [{"id": "claude", "enabled": true}]});
    let error = save_settings(&path, &update).expect_err("invalid existing profile");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn internationalized_endpoints_roundtrip_without_rewriting() {
    for endpoint in [
        "https://例え.テスト:8443/v1",
        "https://provider.example/v1/模型",
    ] {
        let fixture = Fixture::new();
        let path = fixture.path();
        save_settings(
            &path,
            &json!({"agents": [{"id": "codex", "endpoint": endpoint}]}),
        )
        .unwrap();
        assert_eq!(
            load_settings(&path).unwrap().agents["codex"]
                .endpoint
                .as_deref(),
            Some(endpoint)
        );
    }
}

#[cfg(unix)]
#[test]
fn every_successful_replacement_is_private_and_preserves_open_readers() {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    let path = fixture.path();
    save_initial(&path);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let initial_mode = mode(&path);
    assert_eq!(initial_mode, 0o600);
    let old_bytes = fs::read(&path).unwrap();
    let mut old_file = fs::File::open(&path).unwrap();

    save_settings(
        &path,
        &json!({"agents": [{
            "id": "codex", "endpoint": "http://[::1]:8443/v1/a%20b"
        }]}),
    )
    .unwrap();
    let replacement_mode = mode(&path);
    assert_eq!(replacement_mode, 0o600);
    let mut old_reader_bytes = Vec::new();
    old_file.read_to_end(&mut old_reader_bytes).unwrap();
    assert_eq!(old_reader_bytes, old_bytes);
    assert_ne!(fs::read(&path).unwrap(), old_bytes);
    assert_eq!(
        load_settings(&path).unwrap().agents["codex"]
            .endpoint
            .as_deref(),
        Some("http://[::1]:8443/v1/a%20b")
    );
    assert!(fs::read_dir(&fixture.0).unwrap().all(|entry| !entry
        .unwrap()
        .path()
        .extension()
        .is_some_and(|ext| ext == "tmp")));
    println!("observed file modes: initial={initial_mode:04o} replacement={replacement_mode:04o}");
}

#[test]
fn concurrent_disjoint_updates_both_survive_reload() {
    let fixture = Fixture::new();
    let path = fixture.path();
    save_initial(&path);
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for (id, model) in [("claude", "claude-model"), ("gemini", "gemini-model")] {
            let path = &path;
            let start = &start;
            scope.spawn(move || {
                start.wait();
                save_settings(path, &json!({"agents": [{"id": id, "model": model}]})).unwrap();
            });
        }
    });
    let settings = load_settings(&path).unwrap();
    assert_eq!(
        settings.agents["claude"].model.as_deref(),
        Some("claude-model")
    );
    assert_eq!(
        settings.agents["gemini"].model.as_deref(),
        Some("gemini-model")
    );
    assert_eq!(settings.agents["codex"].api_key(), Some(KEY));
}

#[test]
fn saved_absolute_executable_is_available_to_discovery() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let program = std::env::current_exe().unwrap();
    save_settings(
        &path,
        &json!({"agents": [{"id": "codex", "executable": program}]}),
    )
    .unwrap();
    let available = discover_providers(&DiscoveryOptions {
        settings_path: Some(path),
        ..DiscoveryOptions::default()
    })
    .unwrap();
    assert_eq!(available["codex"], ProviderAvailability::Available(program));
}

#[test]
fn desktop_discovers_official_hermes_and_windows_antigravity_install_locations() {
    let fixture = Fixture::new();
    for (provider, folder, binary) in [
        ("hermes", ".hermes/bin", "hermes"),
        ("antigravity", "AppData/Local/agy/bin", "agy"),
    ] {
        let folder = fixture.0.join(folder);
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join(if cfg!(windows) {
            format!("{binary}.exe")
        } else {
            binary.into()
        });
        fs::write(&program, b"not executed by discovery").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let available = discover_providers(&DiscoveryOptions {
            home_directory: Some(fixture.0.clone()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            available[provider],
            ProviderAvailability::Available(program)
        );
    }
}

#[test]
fn selected_editing_profile_roundtrips_allowed_fields_without_exposing_keys_or_unknown_data() {
    use auto_monitor_core::providers::editable_profile;
    let fixture = Fixture::new();
    let path = fixture.path();
    let executable = std::env::current_exe().unwrap();
    fs::write(&path,json!({"version":1,"custom":"keep-root","agents":{
        "kimi":{"model":"saved-kimi","endpoint":"https://model.example/v1","auth_mode":"api_key","provider_type":"anthropic","executable":executable,"enabled":false,"api_key":KEY,"private_extension":"must-not-be-returned"},
        "codex":{"model":"other-model","api_key":"other-synthetic-secret"}
    }}).to_string()).unwrap();
    let editing = editable_profile(&path, "kimi").unwrap();
    assert_eq!(
        editing["profile"],
        json!({"model":"saved-kimi","endpoint":"https://model.example/v1","auth_mode":"api_key","provider_type":"anthropic","executable":executable,"enabled":false})
    );
    assert_eq!(editing["api_key_set"], true);
    assert_eq!(
        editing["capabilities"]["provider_types"],
        json!(["kimi", "openai", "anthropic"])
    );
    let serialized = editing.to_string();
    for secret in [
        KEY,
        "must-not-be-returned",
        "other-model",
        "other-synthetic-secret",
    ] {
        assert!(!serialized.contains(secret));
    }
    save_settings(
        &path,
        &json!({"agents":[{"id":"kimi","revision":editing["revision"],"model":"new-kimi"}]}),
    )
    .unwrap();
    let disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(disk["agents"]["kimi"]["provider_type"], "anthropic");
    assert_eq!(disk["agents"]["kimi"]["enabled"], false);
    assert_eq!(disk["agents"]["kimi"]["api_key"], KEY);
    assert_eq!(
        disk["agents"]["kimi"]["private_extension"],
        "must-not-be-returned"
    );
    assert_eq!(disk["custom"], "keep-root");
    let public = serde_json::to_string(&public_settings(&path).unwrap()).unwrap();
    for text in ["new-kimi", "model.example", "/opt/agents/kimi", KEY] {
        assert!(!public.contains(text));
    }
}
#[test]
fn editing_revisions_reject_stale_selected_profiles_without_blocking_other_provider_updates() {
    use auto_monitor_core::providers::editable_profile;
    let fixture = Fixture::new();
    let path = fixture.path();
    save_initial(&path);
    let editing = editable_profile(&path, "codex").unwrap();
    save_settings(
        &path,
        &json!({"agents":[{"id":"kimi","model":"separate-change"}]}),
    )
    .unwrap();
    save_settings(
        &path,
        &json!({"agents":[{"id":"codex","revision":editing["revision"],"model":"fresh"}]}),
    )
    .unwrap();
    let bytes = fs::read(&path).unwrap();
    let error=save_settings(&path,&json!({"agents":[{"id":"codex","revision":editing["revision"],"endpoint":"https://stale.example"},{"id":"kimi","model":"must-not-save"}]})).unwrap_err();
    assert!(error.to_string().contains("配置已变化"));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let draft = editable_profile(&path, "codex").unwrap();
    save_settings(
        &path,
        &json!({"agents":[{"id":"codex","api_key":"replacement-synthetic-key"}]}),
    )
    .unwrap();
    assert!(save_settings(
        &path,
        &json!({"agents":[{"id":"codex","revision":draft["revision"],"clear_api_key":true}]})
    )
    .is_err());
}
#[test]
fn editor_capabilities_include_paseo_and_reject_unsafe_legacy_endpoints_without_leaking_them() {
    use auto_monitor_core::providers::editable_profile;
    let fixture = Fixture::new();
    let path = fixture.path();
    let missing = editable_profile(&path, "paseo").unwrap();
    assert_eq!(missing["profile"], json!({}));
    assert_eq!(missing["capabilities"]["auth_modes"], json!(["existing"]));
    assert_eq!(missing["capabilities"]["install"], false);
    assert!(!path.exists());
    assert!(editable_profile(&path, "unknown").is_err());
    fs::write(&path,json!({"agents":{"codex":{"endpoint":"https://private-user:private-password@example.test/?secret=value"}}}).to_string()).unwrap();
    let error = editable_profile(&path, "codex").unwrap_err().to_string();
    for secret in ["private-user", "private-password", "secret=value"] {
        assert!(!error.contains(secret));
    }
}

#[test]
fn configured_kimi_interface_reaches_the_actual_child_after_editing() {
    use auto_monitor_core::{
        execution::{run_command_with_environment, ExecutionRequest},
        providers::{editable_profile, role_environment},
    };
    let fixture = Fixture::new();
    let path = fixture.path();
    for interface in ["kimi", "openai", "anthropic"] {
        let draft = editable_profile(&path, "kimi").unwrap();
        save_settings(&path,&json!({"agents":[{"id":"kimi","revision":draft["revision"],"provider_type":interface,"auth_mode":"api_key","api_key":KEY,"model":"child-model","endpoint":"https://child.example/v1"}]})).unwrap();
        let settings = load_settings(&path).unwrap();
        let environment = role_environment("kimi", &settings.agents["kimi"], None).unwrap();
        let request = ExecutionRequest {
            program: std::env::current_exe().unwrap(),
            args: [
                "--ignored",
                "--exact",
                "kimi_edit_child",
                "--nocapture",
                "--",
                interface,
            ]
            .map(Into::into)
            .to_vec(),
            cwd: fixture.0.clone(),
            environment: vec![],
        };
        let result = run_command_with_environment(&request, &environment).unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!String::from_utf8_lossy(&result.stdout).contains(KEY));
    }
}
#[test]
#[ignore = "controlled child process for saved Kimi interface configuration"]
fn kimi_edit_child() {
    assert_eq!(
        std::env::var("KIMI_MODEL_PROVIDER_TYPE").unwrap(),
        std::env::args().next_back().unwrap()
    );
    assert_eq!(std::env::var("KIMI_MODEL_NAME").unwrap(), "child-model");
    assert_eq!(
        std::env::var("KIMI_MODEL_BASE_URL").unwrap(),
        "https://child.example/v1"
    );
    assert!(std::env::var("KIMI_MODEL_API_KEY").is_ok_and(|key| key == KEY));
}
