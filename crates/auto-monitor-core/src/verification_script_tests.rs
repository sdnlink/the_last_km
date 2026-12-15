use super::*;
use crate::agent_workflow::project_pipeline::edge_tests::Project;
use base64::Engine;

#[test]
fn integration_refuses_a_missing_source_ref_before_running_checks_or_saving_a_pass() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    let directory = project.0.join(".git/run");
    fs::create_dir(&directory).unwrap();
    state.checkpoint_directory = directory.clone();
    let tree = project.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();
    let commit = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"review","tasks":[{"id":"BUILD","depends_on":[]}],"accepted":[],
        "budget":{"authorized":{"calls":10},"used":{"calls":0}},
        "receipts":{ "/contract/verification":{"passed":true,"task_id":"BUILD","binding":state.binding,
            "spec_version":null,"tree":tree,"repository":"main"}}
    })).unwrap();
    let staged: delivery::Integration = serde_json::from_value(json!({
        "binding":state.binding,"repository":"main","task_id":"BUILD","spec_version":null,
        "source":"missing-source-ref","commit":commit,"tree":tree,"review":{},"result":null
    }))
    .unwrap();
    let error =
        integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap_err();
    assert!(error.contains("missing-source-ref"), "{error}");
    assert_eq!(project.git(&["rev-parse", "HEAD"]).trim(), commit);
    assert!(state.deliveries.is_empty());
    let attempts = fs::read_dir(directory.join("integration/000000")).unwrap();
    for attempt in attempts {
        assert!(!attempt.unwrap().path().join("result.json").exists());
    }
}

#[test]
fn powershell_materialization_preserves_unicode_and_encodes_the_script_path_as_data() {
    let root = std::env::temp_dir().join(format!(
        "am-script-中文 '$literal-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let test: workflow_contract::AcceptanceTest = serde_json::from_value(json!({
        "id":"unicode","shell":"powershell","source":"\u{feff}Write-Output '实际验收'"
    }))
    .unwrap();
    let (run, syntax) = materialize_test(&root, &test).unwrap();
    assert_eq!(
        fs::read(root.join("unicode.ps1")).unwrap(),
        "\u{feff}Write-Output '实际验收'".as_bytes()
    );
    let encoded = run
        .split("-EncodedCommand '")
        .nth(1)
        .unwrap()
        .split('\'')
        .next()
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let utf16: Vec<_> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let command = String::from_utf16(&utf16).unwrap();
    let path = base64::engine::general_purpose::STANDARD
        .encode(root.join("unicode.ps1").to_str().unwrap());
    assert!(command.contains(&format!("FromBase64String('{path}')")));
    assert!(!command.contains("$literal"));
    assert!(command.contains("exit $LASTEXITCODE"));
    assert!(syntax.contains(&format!("FromBase64String('{path}')")));
    assert!(syntax.contains("Parser]::ParseFile"));
    fs::remove_dir_all(root).unwrap();
}
