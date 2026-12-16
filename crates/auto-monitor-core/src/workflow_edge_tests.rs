use super::*;
use project_pipeline::edge_tests::Project;

#[test]
fn ci_configuration_is_protected_even_before_files_exist() {
    let project = Project::new();
    let state = project.state();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"execute","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    let protected = verification::protected_paths(&state, &checkpoint).unwrap();
    for file in [".github/workflows/new.yml", ".gitlab-ci.yml", ".circleci/config.yml",
        "Jenkinsfile", ".buildkite/pipeline.yml", "azure-pipelines.yml", "bitbucket-pipelines.yml",
        ".auto-monitor-pipeline.json"] {
        assert!(protected.iter().any(|path| crate::native_isolation::path_is_protected(file, path)), "{file}");
    }
    assert!(!protected.iter().any(|path| crate::native_isolation::path_is_protected("src/main.rs", path)));
}

#[test]
fn automatic_acceptance_preserves_deferred_and_blocked_publication_outcomes() {
    assert!(delivery::Publication::Published
        .require_published()
        .unwrap());
    assert!(!delivery::Publication::Deferred.require_published().unwrap());
    assert_eq!(
        delivery::Publication::SourceBlocked("原工作区被占用，保留候选".into())
            .require_published()
            .unwrap_err(),
        "原工作区被占用，保留候选"
    );
}

#[test]
fn exhausted_environment_wait_requires_manual_recovery_but_storage_cleanup_remains_actionable() {
    let project = Project::new();
    let state = project.state();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"execute","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":10},"used":{"calls":0}},"receipts":{}
    }))
    .unwrap();
    for (kind, expected) in [
        ("configuration_changed", "manual_recovery"),
        ("storage_available", "external_wait"),
        ("shared_storage_available", "external_wait"),
        ("session_cleanup", "external_wait"),
    ] {
        let wait = json!({"status":"waiting","expected_calls":0,"resume_phase":"execute",
            "attempts":crate::native_wait::MAX_RESUMES,"probe":{"kind":kind}});
        let intervention = workflow_intervention(&state, &checkpoint, &Value::Null, &wait).unwrap();
        assert_eq!(intervention["kind"], expected, "{kind}");
    }
}
