use auto_monitor_core::providers::{
    discover_providers, probe_version, DiscoveryOptions, ProbeCompletion, ProviderAvailability,
};
use serde_json::json;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn install(fixture: &Path, dir: &Path, name: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    fs::copy(fixture, &path).unwrap();
    path
}

#[test]
fn discovery_uses_local_precedence_and_only_explicit_probe_starts_a_process() {
    let root = env::temp_dir().join(format!(
        "provider-discovery-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let source = root.join("fixture.rs");
    let fixture = root.join(format!("fixture{}", env::consts::EXE_SUFFIX));
    fs::write(
        &source,
        r#"
use std::{env, fs, process};
fn main() {
    let binary = env::current_exe().unwrap();
    let args: Vec<_> = env::args().skip(1).collect();
    if args != ["--version"] {
        fs::write(binary.with_extension("model-call"), args.join("\n")).unwrap();
        process::exit(19);
    }
    use std::io::Write;
    let mut log = fs::OpenOptions::new().create(true).append(true)
        .open(binary.with_extension("version-call")).unwrap();
    writeln!(log, "{}", args[0]).unwrap();
    println!("controlled provider 1.0");
    eprintln!("version diagnostic");
}
"#,
    )
    .unwrap();
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg(&source)
        .arg("-o")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let settings = root.join("settings.json");
    let private = root.join("agent-tools/npm/bin");
    let path_dir = root.join("path");
    let home = root.join("home");
    let configured = install(&fixture, &root.join("custom path"), "chosen");
    let private_codex = install(&fixture, &private, "codex");
    let path_codex = install(&fixture, &path_dir, "codex");
    let private_copilot = install(&fixture, &private, "copilot");
    let path_copilot = install(&fixture, &path_dir, "copilot");
    let path_antigravity = install(&fixture, &path_dir, "antigravity");
    let home_grok = install(&fixture, &home.join(".grok/bin"), "grok");
    let home_codebuddy = install(&fixture, &home.join("AppData/Local/codebuddy/bin"), "codebuddy");
    let path_gemini = install(&fixture, &path_dir, "gemini");
    fs::write(
        &settings,
        serde_json::to_vec(&json!({"agents":{
            "codex":{"executable": configured},
            "gemini":{"executable": root.join("missing-gemini")}
        }}))
        .unwrap(),
    )
    .unwrap();
    let found = discover_providers(&DiscoveryOptions {
        settings_path: Some(settings),
        path_entries: vec![path_dir],
        home_directory: Some(home),
    })
    .unwrap();

    use ProviderAvailability::{Available, Missing};
    assert_eq!(found["codex"], Available(configured.clone()));
    assert_eq!(found["copilot"], Available(private_copilot.clone()));
    assert_eq!(found["antigravity"], Available(path_antigravity.clone()));
    assert_eq!(found["grok"], Available(home_grok.clone()));
    assert_eq!(found["codebuddy"], Available(home_codebuddy.clone()));
    assert_eq!(found["cursor"], Missing);
    assert_eq!(found["gemini"], Missing);
    let fixtures = [
        &configured,
        &private_codex,
        &path_codex,
        &private_copilot,
        &path_copilot,
        &path_antigravity,
        &home_grok,
        &home_codebuddy,
        &path_gemini,
    ];
    for path in fixtures {
        assert!(!path.with_extension("version-call").exists());
    }
    assert!(probe_version(&found["cursor"], &root).unwrap().is_none());
    let result = probe_version(&found["codex"], &root).unwrap().unwrap();
    assert_eq!(result.completion, ProbeCompletion::Exited);
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(result.stdout, b"controlled provider 1.0\n");
    assert_eq!(result.stderr, b"version diagnostic\n");
    assert_eq!(
        fs::read(configured.with_extension("version-call")).unwrap(),
        b"--version\n"
    );
    for path in fixtures {
        assert!(!path.with_extension("model-call").exists());
        if path != &configured {
            assert!(!path.with_extension("version-call").exists());
        }
    }
    println!("explicit version calls: 1, model calls: 0");
    if env::var_os("P01_KEEP_FIXTURES").is_some() {
        println!("fixture evidence: {}", root.display());
    } else {
        fs::remove_dir_all(root).unwrap();
    }
}

struct ProbeFixture {
    root: PathBuf,
    program: PathBuf,
}

impl ProbeFixture {
    fn new(mode: &str) -> Self {
        let evidence_dir = env::var_os("P01_PROBE_EVIDENCE")
            .map(PathBuf::from)
            .unwrap_or_else(env::temp_dir);
        let root = evidence_dir.join(format!("probe-{mode}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let source = root.join("fixture.rs");
        let program = root.join(format!("{mode}{}", env::consts::EXE_SUFFIX));
        fs::write(
            &source,
            r#"
use std::{env, fs, io::{self, Write}, process, thread, time::Duration};

fn main() {
    let binary = env::current_exe().unwrap();
    let args: Vec<_> = env::args().skip(1).collect();
    if args != ["--version"] {
        fs::write("model-call", args.join("\n")).unwrap();
        process::exit(19);
    }
    let cwd = env::current_dir().unwrap();
    fs::write("actual-cwd", cwd.as_os_str().as_encoded_bytes()).unwrap();
    fs::write("version-argv", b"--version\n").unwrap();
    let mut out = io::stdout().lock();
    let mut err = io::stderr().lock();
    match binary.file_stem().unwrap().to_str().unwrap() {
        "stall" => {
            out.write_all(b"waiting out\0\xff").unwrap();
            err.write_all(b"waiting err\0\xfe").unwrap();
            out.flush().unwrap();
            err.flush().unwrap();
            thread::sleep(Duration::from_secs(20));
        }
        "flood" => {
            for _ in 0..2048 {
                out.write_all(&[0x91; 1024]).unwrap();
                err.write_all(&[0xe2; 1024]).unwrap();
                out.flush().unwrap();
                err.flush().unwrap();
                thread::sleep(Duration::from_millis(2));
            }
        }
        "exact" => {
            out.write_all(&[0x91; 32_768]).unwrap();
            err.write_all(&[0xe2; 32_768]).unwrap();
            out.flush().unwrap();
            err.flush().unwrap();
            process::exit(7);
        }
        _ => unreachable!(),
    }
    fs::write("completed-naturally", b"yes").unwrap();
}
"#,
        )
        .unwrap();
        let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let output = Command::new(rustc)
            .arg(&source)
            .arg("-o")
            .arg(&program)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        Self { root, program }
    }

    fn run(
        &self,
    ) -> (
        auto_monitor_core::providers::VersionProbe,
        std::time::Duration,
    ) {
        let started = std::time::Instant::now();
        let result = probe_version(
            &ProviderAvailability::Available(self.program.clone()),
            &self.root,
        )
        .unwrap()
        .unwrap();
        let elapsed = started.elapsed();
        assert_eq!(
            fs::read(self.root.join("version-argv")).unwrap(),
            b"--version\n"
        );
        let actual_cwd = fs::read(self.root.join("actual-cwd")).unwrap();
        assert_eq!(
            PathBuf::from(String::from_utf8(actual_cwd).unwrap())
                .canonicalize()
                .unwrap(),
            self.root
        );
        assert!(!self.root.join("model-call").exists());
        assert!(!self.root.join("completed-naturally").exists());
        if env::var_os("P01_PROBE_EVIDENCE").is_some() {
            fs::write(self.root.join("captured.stdout"), &result.stdout).unwrap();
            fs::write(self.root.join("captured.stderr"), &result.stderr).unwrap();
            let details = json!({
                "argv": [&self.program, Path::new("--version")],
                "cwd": &self.root,
                "status": result.status.to_string(),
                "exit_code": result.status.code(),
                "completion": format!("{:?}", result.completion),
                "elapsed_ms": elapsed.as_millis(),
                "stdout_bytes": result.stdout.len(),
                "stderr_bytes": result.stderr.len(),
                "model_calls": 0
            });
            fs::write(self.root.join("observation.json"), details.to_string()).unwrap();
        }
        (result, elapsed)
    }
}

impl Drop for ProbeFixture {
    fn drop(&mut self) {
        if env::var_os("P01_PROBE_EVIDENCE").is_none() {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

#[test]
fn version_probe_times_out_and_preserves_already_captured_streams() {
    let (result, elapsed) = ProbeFixture::new("stall").run();
    assert_eq!(result.completion, ProbeCompletion::TimedOut);
    assert!(!result.status.success());
    assert!(
        (std::time::Duration::from_secs(8)..std::time::Duration::from_secs(12)).contains(&elapsed)
    );
    assert_eq!(result.stdout, b"waiting out\0\xff");
    assert_eq!(result.stderr, b"waiting err\0\xfe");
}

#[test]
fn version_probe_stops_continuous_dual_stream_output_at_combined_limit() {
    let (result, elapsed) = ProbeFixture::new("flood").run();
    assert_eq!(result.completion, ProbeCompletion::OutputLimit);
    assert!(!result.status.success());
    assert!(elapsed < std::time::Duration::from_secs(8));
    assert_eq!(result.stdout.len() + result.stderr.len(), 65_536);
    assert!(!result.stdout.is_empty() && !result.stderr.is_empty());
    assert!(result.stdout.iter().all(|&byte| byte == 0x91));
    assert!(result.stderr.iter().all(|&byte| byte == 0xe2));
}

#[test]
fn exact_output_limit_preserves_natural_nonzero_exit() {
    let (result, _) = ProbeFixture::new("exact").run();
    assert_eq!(result.completion, ProbeCompletion::Exited);
    assert_eq!(result.status.code(), Some(7));
    assert_eq!(result.stdout, vec![0x91; 32_768]);
    assert_eq!(result.stderr, vec![0xe2; 32_768]);
}

#[cfg(unix)]
#[test]
fn live_model_catalog_keeps_native_and_paseo_backends_with_the_same_id() {
    use auto_monitor_core::providers::model_catalog;
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;
    let root = env::temp_dir().join(format!(
        "model-catalog-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(root.join(".grok")).unwrap();
    fs::write(
        root.join(".grok/models_cache.json"),
        json!({"models":[{"id":"cached-model"}]}).to_string(),
    )
    .unwrap();
    let paseo = root.join("paseo");
    let grok = root.join("grok");
    fs::write(&paseo,"#!/bin/sh\ncase \"$1 $2\" in\n'provider ls') printf '%s' '[{\"provider\":\"grok\",\"status\":\"loading\"}]';;\n'provider models') test \"$3\" = grok || exit 8; printf '%s' '[{\"id\":\"paseo-model\"}]';;\n*) exit 9;;\nesac\n").unwrap();
    fs::write(&grok,"#!/bin/sh\ntest \"$1\" = models || exit 7\nprintf 'Available models:\\nlocal-model (default)\\n'\n").unwrap();
    for path in [&paseo, &grok] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let options = DiscoveryOptions {
        home_directory: Some(root.clone()),
        ..Default::default()
    };
    let mut available = BTreeMap::from([
        ("paseo", ProviderAvailability::Available(paseo)),
        ("grok", ProviderAvailability::Available(grok)),
    ]);
    let catalog = model_catalog(&options, &available, &root);
    let ids: Vec<_> = catalog["models"]["grok"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["cached-model", "local-model", "paseo-model"]);
    assert_eq!(
        catalog["paseo_backends"][0]["models"][0]["id"],
        "paseo-model"
    );
    available.remove("paseo");
    let native_only = model_catalog(&options, &available, &root);
    assert!(native_only["models"]["grok"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["id"] == "local-model"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn gui_discovery_finds_npm_nvm_and_aliases_without_running_shell_initialization() {
    let root = env::temp_dir().join(format!("gui-provider-discovery-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let binary = env::current_exe().unwrap();
    let home = root.join("home");
    let npm = install(&binary, &home.join(".npm-global/bin"), "codex");
    let alias = install(&binary, &home.join(".local/bin"), "antigravity");
    let older = install(
        &binary,
        &home.join(".nvm/versions/node/v9.9.0/bin"),
        "gemini",
    );
    let newer = install(
        &binary,
        &home.join(".nvm/versions/node/v22.13.0/bin"),
        "gemini",
    );
    let options = DiscoveryOptions {
        settings_path: None,
        path_entries: vec![],
        home_directory: Some(home),
    };
    let found = discover_providers(&options).unwrap();
    assert_eq!(found["codex"], ProviderAvailability::Available(npm.clone()));
    assert_eq!(
        found["antigravity"],
        ProviderAvailability::Available(alias.clone())
    );
    assert_eq!(
        found["gemini"],
        ProviderAvailability::Available(newer.clone())
    );
    assert_ne!(found["gemini"], ProviderAvailability::Available(older));
    fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[test]
fn store_desktop_selection_discovers_and_probes_only_its_bundled_cli() {
    let root = env::temp_dir().join(format!(
        "store-provider-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    let source = root.join("fixture.rs");
    let fixture = root.join("fixture.exe");
    fs::write(&source,r#"fn main(){let path=std::env::current_exe().unwrap();std::fs::write(path.with_extension("called"),"invoked").unwrap();assert_eq!(std::env::args().skip(1).collect::<Vec<_>>(),["--version"]);println!("codex-store-fixture 1.0");}"#).unwrap();
    let built = Command::new("rustc")
        .arg(source)
        .arg("-o")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let app = root.join("商店 程序/OpenAI.Codex_26.1201.1.0_x64__2p2nqsd0c76g0/app");
    let gui = install(&fixture, &app, "Codex");
    let cli = install(&fixture, &app.join("resources"), "codex");
    let settings = root.join("settings.json");
    fs::write(
        &settings,
        json!({"agents":{"codex":{"executable":gui}}}).to_string(),
    )
    .unwrap();
    let found = discover_providers(&DiscoveryOptions {
        settings_path: Some(settings),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(found["codex"], ProviderAvailability::Available(cli.clone()));
    assert!(!gui.with_extension("called").exists());
    assert!(!cli.with_extension("called").exists());
    let result = probe_version(&found["codex"], &root).unwrap().unwrap();
    assert_eq!(result.completion, ProbeCompletion::Exited);
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("codex-store-fixture 1.0"));
    assert!(cli.with_extension("called").exists());
    assert!(!gui.with_extension("called").exists());
    let home = root.join("home");
    let cached = install(
        &fixture,
        &home.join("AppData/Local/OpenAI/Codex/bin/complete-runtime"),
        "codex",
    );
    let found = discover_providers(&DiscoveryOptions {
        home_directory: Some(home),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        found["codex"],
        ProviderAvailability::Available(cached.clone())
    );
    assert!(!cached.with_extension("called").exists());
    let result = probe_version(&found["codex"], &root).unwrap().unwrap();
    assert_eq!(result.completion, ProbeCompletion::Exited);
    assert!(result.status.success());
    assert!(cached.with_extension("called").exists());
}
