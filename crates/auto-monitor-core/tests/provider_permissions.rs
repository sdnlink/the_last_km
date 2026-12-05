use auto_monitor_core::providers::{
    validate_review, ReadOnlyMode, ReviewPermissionError, ReviewPermissionProblem, ReviewRole,
    ReviewTurn,
};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const ROLES: [ReviewRole; 2] = [ReviewRole::Reviewer, ReviewRole::DiagnosticReferee];
const TURNS: [ReviewTurn; 2] = [ReviewTurn::Start, ReviewTurn::Resume];
const FIXTURE_LOG: &str = "AUTO_MONITOR_P02_FIXTURE_LOG";
const FIXTURE_MODE: &str = "AUTO_MONITOR_P02_FIXTURE_MODE";

// Stand in for a future adapter: the public preflight must succeed before
// constructing and running the local provider command.
fn dispatch(
    log: &Path,
    role: ReviewRole,
    provider: &str,
    backend: Option<&str>,
    turn: ReviewTurn,
    configured_mode: Option<&str>,
    extra_args: &[String],
) -> Result<ReadOnlyMode, ReviewPermissionError> {
    let mode = validate_review(role, provider, backend, turn, configured_mode, extra_args)?;
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "provider_fixture", "--ignored"])
        .env(FIXTURE_LOG, log)
        .env(FIXTURE_MODE, mode.as_str())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "fixture failed: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(mode)
}

#[test]
#[ignore = "started explicitly by the review dispatch tests"]
fn provider_fixture() {
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::var_os(FIXTURE_LOG).unwrap())
        .unwrap();
    writeln!(log, "{}", std::env::var(FIXTURE_MODE).unwrap()).unwrap();
}

#[test]
fn both_roles_dispatch_only_after_read_only_preflight() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("review-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let allowed = dir.join("allowed");
    let denied = dir.join("denied");

    for role in ROLES {
        for turn in TURNS {
            assert_eq!(
                dispatch(&allowed, role, "claude", None, turn, Some("plan"), &[]),
                Ok(ReadOnlyMode::Plan)
            );
            assert_eq!(
                dispatch(&allowed, role, "codex", None, turn, None, &[]),
                Ok(ReadOnlyMode::ReadOnly)
            );

            for (provider, mode, required) in [
                ("claude", "bypassPermissions", ReadOnlyMode::Plan),
                ("codex", "workspace-write", ReadOnlyMode::ReadOnly),
                ("cursor", "force", ReadOnlyMode::Plan),
                ("gemini", "default", ReadOnlyMode::Plan),
            ] {
                let error =
                    dispatch(&denied, role, provider, None, turn, Some(mode), &[]).unwrap_err();
                assert_eq!(error.role, role);
                assert_eq!(
                    error.problem,
                    ReviewPermissionProblem::IncompatibleMode { required }
                );
                assert!(error.to_string().contains("read-only permissions"));
            }
            for provider in ["command", "copilot", "kimi", "hermes", "unknown"] {
                let error =
                    dispatch(&denied, role, provider, None, turn, Some("plan"), &[]).unwrap_err();
                assert_eq!(error.role, role);
                assert_eq!(error.problem, ReviewPermissionProblem::UnsupportedProvider);
            }
            for args in [
                vec!["--sandbox=workspace-write"],
                vec!["--sandbox", "workspace-write"],
                vec!["-sworkspace-write"],
                vec!["--json", "-capproval_policy=never"],
                vec!["--permission-mode=plan"],
                vec!["--force"],
                vec!["--resume=old-session"],
                vec!["--", "resume"],
            ] {
                let expected_index = usize::from(args.first() == Some(&"--json"));
                let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
                assert_eq!(
                    dispatch(&denied, role, "codex", None, turn, None, &args),
                    Err(ReviewPermissionError {
                        role,
                        problem: ReviewPermissionProblem::UnapprovedArgument {
                            index: expected_index
                        },
                    })
                );
            }
        }
    }
    assert_eq!(
        fs::read_to_string(allowed).unwrap(),
        "plan\nread-only\n".repeat(4)
    );
    assert!(!denied.exists(), "a denied provider was started");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn supported_interfaces_normalize_read_only_modes_and_paseo_requires_a_new_session() {
    for role in ROLES {
        for provider in [
            "claude",
            "grok",
            "gemini",
            "cursor",
            "antigravity",
            "codebuddy",
            "glm",
            "deepseek",
        ] {
            assert_eq!(
                validate_review(
                    role,
                    provider,
                    None,
                    ReviewTurn::Start,
                    Some(" Read_Only "),
                    &[]
                ),
                Ok(ReadOnlyMode::Plan)
            );
        }
        assert_eq!(
            validate_review(
                role,
                "codex",
                None,
                ReviewTurn::Resume,
                Some("plan"),
                &["--json".into()]
            ),
            Ok(ReadOnlyMode::ReadOnly)
        );
        assert_eq!(
            validate_review(
                role,
                "paseo",
                Some("claude/model"),
                ReviewTurn::Start,
                None,
                &[]
            ),
            Ok(ReadOnlyMode::Plan)
        );
        assert_eq!(
            validate_review(role, "paseo", Some("claude"), ReviewTurn::Resume, None, &[])
                .unwrap_err()
                .problem,
            ReviewPermissionProblem::FreshSessionRequired
        );
        for backend in [None, Some("codex/model"), Some("grok"), Some("custom-acp")] {
            assert_eq!(
                validate_review(role, "paseo", backend, ReviewTurn::Start, Some("plan"), &[])
                    .unwrap_err()
                    .problem,
                ReviewPermissionProblem::UnsupportedProvider
            );
        }
    }
}
