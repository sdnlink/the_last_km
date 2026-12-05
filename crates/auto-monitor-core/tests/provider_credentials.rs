use auto_monitor_core::execution::{
    run_command_streaming_with_environment, run_command_with_environment, ExecutionRequest,
    OutputStream,
};
use auto_monitor_core::providers::{role_environment, ProviderProfile};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::process::Command;

const WORKER_KEY: &str = "synthetic-p04-worker-credential";
const REVIEW_KEY: &str = r#"synthetic-p04-review-"quoted"\credential"#;
const UNICODE_KEY: &str = r#"synthetic-p04-密🔑/"quoted"\credential"#;
const BRACKET_KEY: &str = "synthetic-p04-[]-credential";
const MIXED_KEY: &str = r#"synthetic-p04"suffix"#;
const INHERITED_KEY: &str = "synthetic-p04-inherited-key";
const INHERITED_TOKEN: &str = "synthetic-p04-inherited-token";
const MODEL_VARS: [&str; 4] = [
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
];

fn profile(value: Value) -> ProviderProfile {
    serde_json::from_value(value).unwrap()
}

#[test]
fn worker_and_reviewer_receive_only_their_role_configuration() {
    // Seed a separate test process so the checks use a real inherited
    // environment without mutating environment variables in the test harness.
    let output = Command::new(env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "role_fixture",
            "--nocapture",
            "--",
            "parent",
        ])
        .env("ANTHROPIC_API_KEY", INHERITED_KEY)
        .env("ANTHROPIC_AUTH_TOKEN", INHERITED_TOKEN)
        .env("ANTHROPIC_BASE_URL", "https://parent.invalid")
        .env("ANTHROPIC_MODEL", "parent-model")
        .env("P04_UNRELATED", "inherited")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("P04: both children verified"),
        "fixture did not execute role assertions"
    );
}

#[test]
#[ignore = "spawned explicitly by the credential test"]
fn role_fixture() {
    let args: Vec<_> = env::args().collect();
    if args.last().is_some_and(|arg| arg == "reviewer-mixed") {
        let key = env::var("ANTHROPIC_API_KEY").unwrap();
        let quoted = serde_json::to_string(&key).unwrap();
        let escaped = &quoted[1..quoted.len() - 1];
        println!("provider warning: \"{escaped} and {key} (retry [])");
        eprintln!("provider failure: \"{escaped} and {key} (request ended)");
        return;
    }
    if args.last().is_some_and(|arg| arg == "reviewer-plain") {
        let key = env::var("ANTHROPIC_API_KEY").unwrap();
        println!("provider warning: {key} (retry [])");
        eprintln!("provider failure: {key} (request ended)");
        return;
    }
    if args.last().is_some_and(|arg| arg == "parent") {
        assert_role_launches();
        println!("P04: both children verified");
        return;
    }
    let models = MODEL_VARS.map(|key| env::var(key).ok());
    assert!(matches!(
        args.last().map(String::as_str),
        Some("worker" | "reviewer" | "reviewer-unicode")
    ));
    let payload = json!({
            "argv": args,
            "models": models,
            "endpoint": env::var("ANTHROPIC_BASE_URL").ok(),
            "token": env::var("ANTHROPIC_AUTH_TOKEN").ok(),
            "key": env::var("ANTHROPIC_API_KEY").ok(),
            "unrelated": env::var("P04_UNRELATED").ok(),
    })
    .to_string();
    if args.last().unwrap() == "reviewer-unicode" {
        let mut ascii = String::new();
        for ch in payload.chars() {
            if ch.is_ascii() {
                ascii.push(ch);
            } else {
                use std::fmt::Write as _;
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    write!(ascii, "\\u{unit:04X}").unwrap();
                }
            }
        }
        println!("P04_CAPTURE={ascii}");
    } else {
        println!("P04_CAPTURE={payload}");
    }
}

#[test]
fn plain_diagnostics_mask_credentials_containing_json_fragments() {
    let config = profile(json!({"auth_mode": "api_key", "api_key": BRACKET_KEY}));
    let environment = role_environment("deepseek", &config, None).unwrap();
    let request = ExecutionRequest {
        program: env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--exact",
            "role_fixture",
            "--nocapture",
            "--",
            "reviewer-plain",
        ]
        .map(OsString::from)
        .to_vec(),
        cwd: env::current_dir().unwrap(),
        environment: Vec::new(),
    };
    let result = run_command_with_environment(&request, &environment).unwrap();
    assert_eq!(result.status.code(), Some(0));
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    let warning = format!("provider warning: {BRACKET_KEY} (retry [])");
    let failure = format!("provider failure: {BRACKET_KEY} (request ended)\n");
    assert!(stdout.lines().any(|line| line == warning));
    assert_eq!(stderr, failure);
    assert_eq!(
        environment.redact(&stdout),
        stdout.replace(&warning, "provider warning: [REDACTED] (retry [])")
    );
    assert_eq!(
        environment.redact(&stderr),
        "provider failure: [REDACTED] (request ended)\n"
    );
}

#[test]
fn mixed_diagnostics_mask_escaped_and_boundary_crossing_credentials() {
    let config = profile(json!({"auth_mode": "api_key", "api_key": MIXED_KEY}));
    let environment = role_environment("deepseek", &config, None).unwrap();
    let request = ExecutionRequest {
        program: env::current_exe().unwrap(),
        args: [
            "--ignored",
            "--exact",
            "role_fixture",
            "--nocapture",
            "--",
            "reviewer-mixed",
        ]
        .map(OsString::from)
        .to_vec(),
        cwd: env::current_dir().unwrap(),
        environment: Vec::new(),
    };
    let result = run_command_with_environment(&request, &environment).unwrap();
    assert_eq!(result.status.code(), Some(0));
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    let warning = r#"provider warning: "synthetic-p04\"suffix and synthetic-p04"suffix (retry [])"#;
    let failure =
        "provider failure: \"synthetic-p04\\\"suffix and synthetic-p04\"suffix (request ended)\n";
    assert_eq!(stdout.matches(warning).count(), 1);
    assert_eq!(stderr, failure);
    assert_eq!(
        environment.redact(&stdout),
        stdout.replace(
            warning,
            "provider warning: \"[REDACTED] and [REDACTED] (retry [])"
        )
    );
    assert_eq!(
        environment.redact(&stderr),
        "provider failure: \"[REDACTED] and [REDACTED] (request ended)\n"
    );
}

fn assert_role_launches() {
    let before: BTreeMap<_, _> = env::vars_os().collect();
    assert_eq!(env::var("ANTHROPIC_API_KEY").unwrap(), INHERITED_KEY);
    assert_eq!(env::var("ANTHROPIC_AUTH_TOKEN").unwrap(), INHERITED_TOKEN);

    for (
        role,
        provider,
        key,
        saved_model,
        override_model,
        endpoint,
        expected_endpoint,
        token,
        api_key,
    ) in [
        (
            "worker",
            "claude",
            WORKER_KEY,
            "worker-saved",
            Some("worker-turn"),
            Some("https://worker.invalid/anthropic"),
            "https://worker.invalid/anthropic",
            Some(WORKER_KEY),
            None,
        ),
        (
            "reviewer",
            "deepseek",
            REVIEW_KEY,
            "reviewer-saved",
            None,
            None,
            "https://api.deepseek.com/anthropic",
            None,
            Some(REVIEW_KEY),
        ),
        (
            "reviewer-unicode",
            "deepseek",
            UNICODE_KEY,
            "unicode-model",
            None,
            Some("https://unicode.invalid/anthropic"),
            "https://unicode.invalid/anthropic",
            None,
            Some(UNICODE_KEY),
        ),
    ] {
        let config = profile(json!({
            "auth_mode": "api_key", "api_key": key, "model": saved_model, "endpoint": endpoint
        }));
        let environment = role_environment(provider, &config, override_model).unwrap();
        let executable = env::current_exe().unwrap();
        let request = ExecutionRequest {
            program: executable.clone(),
            args: [
                "--ignored",
                "--exact",
                "role_fixture",
                "--nocapture",
                "--",
                role,
            ]
            .map(OsString::from)
            .to_vec(),
            cwd: env::current_dir().unwrap(),
            environment: vec![("ANTHROPIC_AUTH_TOKEN".into(), INHERITED_TOKEN.into())],
        };
        let result = if role == "worker" {
            run_command_with_environment(&request, &environment).unwrap()
        } else {
            let mut observed = Vec::new();
            let result = run_command_streaming_with_environment(&request, &environment, |event| {
                if event.stream == OutputStream::Stdout {
                    observed.extend_from_slice(&event.bytes);
                }
            })
            .unwrap();
            assert!(observed == result.stdout, "streaming output mismatch");
            result
        };
        assert_eq!(result.status.code(), Some(0));
        assert!(result.stderr.is_empty());
        let captured = String::from_utf8(result.stdout).unwrap();
        let payload = captured
            .lines()
            .find_map(|line| line.strip_prefix("P04_CAPTURE="))
            .unwrap();
        let actual: Value = serde_json::from_str(payload).unwrap();
        if role == "reviewer-unicode" {
            assert!(payload.is_ascii());
            assert!(payload.contains(r"\u5BC6\uD83D\uDD11"));
        }
        let model = override_model.unwrap_or(saved_model);
        let expected_models = [model; 4];
        let mut argv = vec![executable.to_str().unwrap()];
        argv.extend([
            "--ignored",
            "--exact",
            "role_fixture",
            "--nocapture",
            "--",
            role,
        ]);
        assert!(
            actual
                == json!({
                    "argv": argv, "models": expected_models, "endpoint": expected_endpoint,
                    "token": token, "key": api_key, "unrelated": "inherited",
                }),
            "{role} child argv or environment mismatch"
        );

        let public_output = environment.redact(&captured);
        let public_payload = public_output
            .lines()
            .find_map(|line| line.strip_prefix("P04_CAPTURE="))
            .unwrap();
        let public: Value = serde_json::from_str(public_payload).unwrap();
        let mut expected_public = actual;
        expected_public[if role == "worker" { "token" } else { "key" }] = json!("[REDACTED]");
        assert!(
            public == expected_public,
            "{role} public JSON did not replace only the credential"
        );
        assert!(environment.redact(key) == "[REDACTED]");
        let diagnostic = format!("{request:?} {environment:?} {public_output}");
        for secret in [
            WORKER_KEY,
            REVIEW_KEY,
            UNICODE_KEY,
            INHERITED_KEY,
            INHERITED_TOKEN,
        ] {
            assert!(
                !diagnostic.contains(secret),
                "{role} diagnostic contains a credential"
            );
        }
        let after: BTreeMap<_, _> = env::vars_os().collect();
        assert!(
            before == after,
            "{role} launch changed the parent environment"
        );
    }
}

#[test]
fn invalid_credential_configuration_reports_no_secrets() {
    let config = profile(json!({
        "auth_mode": "api_key", "api_key": WORKER_KEY,
        "endpoint": "https://synthetic-user:synthetic-password@example.invalid"
    }));
    let error = role_environment("claude", &config, None).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    let diagnostics = format!("{error} {error:?}");
    for secret in [WORKER_KEY, "synthetic-user", "synthetic-password"] {
        assert!(!diagnostics.contains(secret));
    }
    let missing = profile(json!({"auth_mode": "api_key"}));
    assert!(role_environment("deepseek", &missing, None).is_err());
}
