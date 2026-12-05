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
