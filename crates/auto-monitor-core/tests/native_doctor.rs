use auto_monitor_core::native_doctor;
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn offline_diagnosis_reports_missing_projects_without_running_tools_or_exposing_credentials() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!(
        "native-doctor-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    let fixture = Fixture(root);
    let tools = fixture.0.join("not-a-real-agent");
    let marker = fixture.0.join("unexpected-tool-execution");
    fs::write(&tools, "must never execute").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(&tools, format!("#!/bin/sh\n: > '{}'\n", marker.display())).unwrap();
        fs::set_permissions(&tools, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(fixture.0.join("agent-settings.json"),json!({"agents":{"codex":{"executable":tools,"api_key":"synthetic-doctor-secret","endpoint":"https://not-contacted.invalid/v1"}}}).to_string()).unwrap();
    let before = fs::read(fixture.0.join("agent-settings.json")).unwrap();
    let output = native_doctor::inspect(
        &fixture.0,
        &json!({"cwd":fixture.0.join("missing-project")}),
    )
    .unwrap();
    assert_eq!(output["processes_started"], 0);
    assert_eq!(output["model_calls"], 0);
    assert!(output["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == "project" && r["status"] == "missing"));
    assert!(output["unverified"].as_array().unwrap().len() >= 3);
    assert!(!output.to_string().contains("synthetic-doctor-secret"));
    assert!(!output.to_string().contains("not-contacted.invalid"));
    assert_eq!(
        fs::read(fixture.0.join("agent-settings.json")).unwrap(),
        before
    );
    assert!(!fixture.0.join("missing-project").exists());
    assert!(!marker.exists(), "离线诊断不能启动已配置的执行器");
    fs::write(
        fixture.0.join("agent-settings.json"),
        br#"{"agents":"synthetic-doctor-secret"}"#,
    )
    .unwrap();
    let broken = native_doctor::inspect(&fixture.0, &json!({})).unwrap();
    assert!(broken["settings_error"]
        .as_str()
        .unwrap()
        .contains("无法读取"));
    assert!(!broken.to_string().contains("synthetic-doctor-secret"));
    assert!(native_doctor::inspect(&fixture.0, &json!({"cwd":"relative"})).is_err());
    assert!(native_doctor::inspect(&fixture.0, &json!({"task_id":"../bad"})).is_err());
}

#[test]
fn diagnostic_command_rejects_invalid_options_before_observing_or_creating_data() {
    use std::ffi::OsString;
    for args in [
        vec!["--task"],
        vec!["--bad", "1"],
        vec!["--task", "one", "--task", "two"],
        vec!["--file", "--task"],
    ] {
        assert!(
            native_doctor::command(&args.into_iter().map(OsString::from).collect::<Vec<_>>())
                .is_err()
        );
    }
}
