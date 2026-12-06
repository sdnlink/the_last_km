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

#[test]
fn mcp_role_diagnosis_reads_service_configuration_without_starting_tools_or_connecting() {
    use auto_monitor_core::{console_session::Session, mcp};
    use std::process::Command;
    let root = std::env::temp_dir().join(format!("native-mcp-doctor-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let fixture = Fixture(root.canonicalize().unwrap());
    let project = fixture.0.join("project");
    let data = fixture.0.join("data");
    fs::create_dir(&project).unwrap();
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "离线诊断测试"],
        vec!["config", "user.email", "test@localhost"],
    ] {
        let output = Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::write(project.join("README.md"), "initial").unwrap();
    for args in [vec!["add", "."], vec!["commit", "-m", "初始化离线诊断测试"]] {
        let output = Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
    }
    let session = Session::open(&data, &[], vec![]).unwrap();
    let revision = mcp::settings(&data, None, false).unwrap()["new_revision"].clone();
    for (id, profile) in [
        (
            "local",
            json!({"transport":"stdio","program":std::env::current_exe().unwrap(),"cwd":project,"args":["must-never-start"],"environment":{"MODEL_KEY":"synthetic-mcp-env-secret"}}),
        ),
        (
            "remote",
            json!({"transport":"http","endpoint":"https://not-contacted.invalid/mcp","headers":{"X-API-Key":"synthetic-mcp-header-secret"}}),
        ),
    ] {
        mcp::settings(
            &data,
            Some(&json!({"id":id,"revision":revision,"profile":profile})),
            false,
        )
        .unwrap();
    }
    let local = json!({"provider":"mcp","mcp":{"server":"local","tool":"model"}});
    let remote = json!({"provider":"mcp","mcp":{"server":"remote","tool":"model"}});
    let created=session.create_task(serde_json::from_value(json!({"name":"MCP 离线诊断","agent":{"requirement":"检查配置而不调用模型","cwd":project,"worker":local,"reviewer":remote,"referee":local}})).unwrap()).unwrap();
    let id = created["id"].as_str().unwrap();
    let state_file = data.join("native-runs").join(id).join("workflow.json");
    let state = fs::read(&state_file).unwrap();
    let configured = native_doctor::inspect(&data, &json!({"task_id":id})).unwrap();
    assert_eq!(configured["roles"].as_array().unwrap().len(), 3);
    assert!(configured["roles"]
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row["status"] == "configured" && row["available"] == true));
    assert!(configured["roles"][1]["execution_scope"]
        .as_str()
        .unwrap()
        .contains("HTTP MCP"));
    assert_eq!(configured["model_calls"], 0);
    assert_eq!(configured["processes_started"], 0);
    assert_eq!(configured["roles"][0]["local_process_limits"], true);
    assert_eq!(configured["roles"][1]["local_process_limits"], false);
    for secret in [
        "synthetic-mcp-env-secret",
        "synthetic-mcp-header-secret",
        "not-contacted.invalid",
        "must-never-start",
    ] {
        assert!(!configured.to_string().contains(secret));
    }
    let mut document: serde_json::Value =
        serde_json::from_slice(&fs::read(data.join("mcp-settings.json")).unwrap()).unwrap();
    document["servers"]["remote"]["headers"] = json!("synthetic-invalid-secret");
    fs::write(data.join("mcp-settings.json"), document.to_string()).unwrap();
    let invalid = native_doctor::inspect(&data, &json!({"task_id":id})).unwrap();
    assert_eq!(invalid["roles"][1]["status"], "missing");
    assert_eq!(invalid["roles"][0]["status"], "configured");
    assert!(!invalid.to_string().contains("synthetic-invalid-secret"));
    assert_eq!(fs::read(state_file).unwrap(), state);
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    assert_eq!(reopened.list_tasks()[0]["kind"], "agent");
    assert_eq!(reopened.list_tasks()[0]["workflow"]["calls"], 0);
}
