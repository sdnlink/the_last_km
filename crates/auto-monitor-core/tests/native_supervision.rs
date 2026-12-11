use auto_monitor_core::{
    console_session::Session,
    native_supervision::{run_due, watch_once},
};
use jiff::Timestamp;
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "native-supervision-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn session(&self) -> Session {
        Session::open(&self.0, &[], vec![]).unwrap()
    }
    fn state(&self) -> Value {
        serde_json::from_slice(&fs::read(self.0.join("supervision.json")).unwrap()).unwrap()
    }
    fn task(&self, session: &Session) -> String {
        session.create_task(serde_json::from_value(json!({"name":"本地巡检","modules":[{"name":"命令","program":std::env::current_exe().unwrap(),"cwd":self.0,"args":[]}]})).unwrap()).unwrap()["id"].as_str().unwrap().into()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn prefs(cron: &str) -> Value {
    json!({"action":"save","cron":cron,"timezone":"Asia/Shanghai"})
}
#[test]
fn native_schedules_run_and_persist_without_paseo() {
    let fixture = Fixture::new();
    let session = fixture.session();
    let id = fixture.task(&session);
    assert_eq!(
        session.service_operation("supervision", json!({})).unwrap()["status"],
        "unconfigured"
    );
    let global = session
        .service_operation("supervision", prefs("* * * * *"))
        .unwrap();
    let task = session
        .task_operation(&id, "supervision", prefs("* * * * *"))
        .unwrap();
    assert_eq!(global["status"], "active");
    assert_ne!(global["id"], task["id"]);
    let before = fs::read(fixture.0.join(format!("native-tasks/{id}.json"))).unwrap();
    let due: Timestamp = task["next_run_at"].as_str().unwrap().parse().unwrap();
    run_due(&fixture.0, due).unwrap();
    let report = &fixture.state()["scopes"][&id]["last_report"];
    assert_eq!(report["tasks"][0]["id"], id);
    assert_eq!(report["changes"][0]["id"], id);
    assert_eq!(report["read_only"], true);
    assert_eq!(
        fs::read(fixture.0.join(format!("native-tasks/{id}.json"))).unwrap(),
        before
    );
    let next: Timestamp = fixture.state()["scopes"][&id]["last_view"]["next_run_at"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(next > due);
    run_due(&fixture.0, due).unwrap();
    assert_eq!(
        fixture.state()["scopes"][&id]["last_view"]["next_run_at"],
        next.to_string()
    );
    let paused = session
        .task_operation(&id, "supervision", json!({"action":"pause"}))
        .unwrap();
    assert_eq!(paused["status"], "paused");
    assert!(paused["next_run_at"].is_null());
    run_due(
        &fixture.0,
        Timestamp::from_second(due.as_second() + 120).unwrap(),
    )
    .unwrap();
    assert_eq!(
        fixture.state()["scopes"][&id]["last_report"]["inspected_at"],
        due.to_string()
    );
    let changed = session
        .task_operation(&id, "supervision", prefs("*/20 * * * *"))
        .unwrap();
    assert_eq!(changed["status"], "paused");
    drop(session);
    let reopened = fixture.session();
    assert_eq!(
        reopened
            .task_operation(&id, "supervision", json!({}))
            .unwrap()["cron"],
        "*/20 * * * *"
    );
    assert_eq!(
        reopened
            .task_operation(&id, "supervision", json!({"action":"resume"}))
            .unwrap()["status"],
        "active"
    );
    reopened.task_operation(&id, "delete", json!({})).unwrap();
    assert!(fixture.state()["scopes"].get(&id).is_none());
    assert!(fixture.state()["scopes"]["global"].is_object());
}
#[test]
fn prior_paseo_schedule_migrates_to_native_time_without_paseo() {
    let fixture = Fixture::new();
    let session = fixture.session();
    let id = fixture.task(&session);
    session
        .task_operation(&id, "supervision", prefs("* * * * *"))
        .unwrap();
    let mut saved = fixture.state();
    saved["scopes"][&id]["last_view"] =
        json!({"status":"active","next_run_at":"2035-01-01T00:00:00Z"});
    fs::write(
        fixture.0.join("supervision.json"),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    let now: Timestamp = "2026-12-11T04:00:00Z".parse().unwrap();
    run_due(&fixture.0, now).unwrap();
    let migrated = fixture.state();
    assert_eq!(migrated["scopes"][&id]["last_view"]["backend"], "native");
    assert_eq!(migrated["scopes"][&id]["last_report"]["tasks"][0]["id"], id);
    assert_ne!(
        migrated["scopes"][&id]["last_view"]["next_run_at"],
        "2035-01-01T00:00:00Z"
    );
}

#[test]
fn cron_validation_timezone_and_scoped_read_only_watch() {
    let fixture = Fixture::new();
    let session = fixture.session();
    let id = fixture.task(&session);
    for expression in [
        "* *",
        "61 * * * *",
        "*/0 * * * *",
        "0 0 32 * *",
        "0 0 1 13 *",
        "0 0 * * 8",
    ] {
        let error = session
            .service_operation("supervision", prefs(expression))
            .unwrap_err();
        assert!(error.contains("Cron"), "{error}");
    }
    let mut bad = prefs("0 1 * * *");
    bad["timezone"] = json!("No/Such_Zone");
    assert!(session.service_operation("supervision", bad).is_err());
    let first = session
        .service_operation("supervision", prefs("0 3 1 1 *"))
        .unwrap();
    let second = session
        .service_operation("supervision", prefs("0 3 1 1 *"))
        .unwrap();
    assert_eq!(first["id"], second["id"]);
    let before = fs::read(fixture.0.join(format!("native-tasks/{id}.json"))).unwrap();
    let args = vec![
        "--data-dir".into(),
        fixture.0.clone().into_os_string(),
        "--task".into(),
        id.clone().into(),
        "--iterations".into(),
        "1".into(),
    ];
    assert_eq!(watch_once(&args).unwrap().as_array().unwrap().len(), 1);
    assert_eq!(
        fs::read(fixture.0.join(format!("native-tasks/{id}.json"))).unwrap(),
        before
    );
}
