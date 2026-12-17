use auto_monitor_core::execution_evidence::{capture, select};
use serde_json::json;
use std::{collections::BTreeMap, fs};
#[test]
fn reuse_requires_same_inputs_success_complete_fingerprints_and_original_bytes() {
    let path = std::env::temp_dir().join(format!("native-evidence-{}.log", std::process::id()));
    fs::write(&path, b"actual passed output").unwrap();
    let result = json!({"check_id":"api","command":"check api","status":"passed","exit_code":0,"stdout":path,"stderr":"","artifacts":[path],"fingerprints":{"source":"v1","configuration":"c1","environment":"e1","toolchain":"t1","dependencies":"d1"}});
    let receipt = capture(&result, "tree-A", "observed-A".into()).unwrap();
    let expected = BTreeMap::from([("api".into(), "observed-A".into())]);
    assert_eq!(select(std::slice::from_ref(&receipt), &expected).len(), 1);
    assert!(select(
        std::slice::from_ref(&receipt),
        &BTreeMap::from([("api".into(), "changed".into())])
    )
    .is_empty());
    let mut failed = result.clone();
    failed["status"] = json!("failed");
    failed["exit_code"] = json!(1);
    failed["command"] = json!("check api new options");
    assert!(select(
        &[
            receipt.clone(),
            capture(&failed, "tree-B", "observed-A".into()).unwrap()
        ],
        &expected
    )
    .is_empty());
    let mut missing = receipt.clone();
    missing.fingerprints = serde_json::Value::Null;
    assert!(select(&[missing], &expected).is_empty());
    let mut expired = receipt.clone();
    expired.expires_at = 0;
    assert!(select(&[expired], &expected).is_empty());
    fs::write(&path, "changed output").unwrap();
    assert!(select(&[receipt], &expected).is_empty());
    fs::remove_file(path).unwrap();
}

#[test]
fn relative_evidence_resolves_only_existing_unambiguous_files_and_keeps_original_on_error() {
    use auto_monitor_core::execution_evidence::resolve_artifact_paths;
    let root = std::env::temp_dir().join(format!("artifact-paths-{}", std::process::id()));
    let workspace = root.join("workspace");
    let execution = root.join("execution");
    fs::create_dir_all(workspace.join("docs")).unwrap();
    fs::create_dir_all(&execution).unwrap();
    fs::write(workspace.join("docs/design.md"), "actual document").unwrap();
    fs::write(execution.join("check.log"), "actual check").unwrap();
    let mut report = json!({"execution_results":[{"artifacts":["docs/design.md","check.log"]}]});
    let changes = resolve_artifact_paths(&mut report, &workspace, &execution).unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(
        report["execution_results"][0]["artifacts"][0],
        workspace.join("docs/design.md").canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(
        report["execution_results"][0]["artifacts"][1],
        execution.join("check.log").canonicalize().unwrap().to_str().unwrap()
    );
    assert!(resolve_artifact_paths(&mut report, &workspace, &execution)
        .unwrap()
        .is_empty());
    fs::write(workspace.join("check.log"), "different file").unwrap();
    for invalid in [
        "check.log",
        "missing.log",
        "../outside",
        "",
    ] {
        let mut report = json!({"execution_results":[{"artifacts":["docs/design.md",invalid]}]});
        let original = report.clone();
        assert!(resolve_artifact_paths(&mut report, &workspace, &execution).is_err());
        assert_eq!(report, original);
    }
    #[cfg(windows)]
    for invalid in [r"C:\report.txt", r"\\server\share\report.txt"] {
        let mut report = json!({"execution_results":[{"artifacts":["docs/design.md",invalid]}]});
        let original = report.clone();
        assert!(resolve_artifact_paths(&mut report, &workspace, &execution).is_err());
        assert_eq!(report, original);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("outside"), workspace.join("escape")).unwrap();
        fs::write(root.join("outside"), "outside").unwrap();
        let mut report = json!({"execution_results":[{"artifacts":["escape"]}]});
        assert!(resolve_artifact_paths(&mut report, &workspace, &execution).is_err());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn malformed_artifacts_still_fail_strict_capture_with_the_exact_path_and_check(){
 use auto_monitor_core::execution_evidence::resolve_artifact_paths;
 let mut report=json!({"execution_results":[{"check_id":"A-1","command":"check","status":"passed","exit_code":0,"stdout":"","stderr":"","artifacts":[null]}]});
 assert!(resolve_artifact_paths(&mut report,std::path::Path::new("/missing-workspace"),std::path::Path::new("/missing-execution")).unwrap().is_empty());
 assert!(capture(&report["execution_results"][0],"tree","observation".into()).err().unwrap().contains("产物路径须为字符串"));
 report["execution_results"][0]["artifacts"]=json!(["docs/design.md"]);
 let error=capture(&report["execution_results"][0],"tree","observation".into()).err().unwrap();assert!(error.contains("docs/design.md"));assert!(error.contains("A-1"));
}
