#![cfg(unix)]
use auto_monitor_core::{
    console_session::Session,
    native_supervision::{watch_once, Preferences},
};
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
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!(
            "native-supervision-{}-{} with spaces",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let binary = root.join("paseo");
        let exe = shlex::try_quote(std::env::current_exe().unwrap().to_str().unwrap())
            .unwrap()
            .into_owned();
        fs::write(&binary,format!("#!/bin/sh\nreport=\"$PWD/reply-$$.json\"\n{exe} --ignored --exact paseo_child --quiet --nocapture -- \"$report\" \"$@\" > \"$PWD/child-$$.log\" 2>&1\nstatus=$?\nif [ \"$status\" -ne 0 ]; then exit \"$status\"; fi\ncat \"$report\"\n")).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(
            root.join("agent-settings.json"),
            json!({"agents":{"paseo":{"executable":binary}}}).to_string(),
        )
        .unwrap();
        Self(root)
    }
    fn session(&self) -> Session {
        Session::open(&self.0, &[], vec![]).unwrap()
    }
    fn rows(&self) -> Vec<Value> {
        serde_json::from_slice(&fs::read(self.0.join("mock-schedules.json")).unwrap()).unwrap()
    }
    fn input(&self) -> Value {
        json!({"name":"仅保存任务，不自动运行","modules":[{"name":"命令","program":std::env::current_exe().unwrap(),"cwd":self.0,"args":[]}]})
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn preferences() -> Value {
    json!({"action":"save","cron":"0 0 1 1 *","timezone":"Asia/Shanghai","provider":"codex/gpt-6.1-sol"})
}

#[test]
#[ignore = "controlled Paseo subprocess"]
fn paseo_child() {
    let args: Vec<_> = std::env::args().collect();
    let index = args.iter().position(|arg| arg == "schedule").unwrap();
    let report = &args[index - 1];
    let args = &args[index + 1..];
    let action = &args[0];
    let flag = |name: &str| {
        args.iter()
            .position(|arg| arg == name)
            .map(|index| args[index + 1].clone())
    };
    let path = PathBuf::from("mock-schedules.json");
    let mut rows: Vec<Value> = fs::read(&path)
        .ok()
        .map(|bytes| serde_json::from_slice(&bytes).unwrap())
        .unwrap_or_default();
    if action == "create" && PathBuf::from("fail-before").exists() {
        std::process::exit(7);
    }
    let result = match action.as_str() {
        "ls" => {
            if PathBuf::from("duplicate").exists() && !rows.is_empty() {
                rows.push(rows[0].clone());
            }
            json!(rows)
        }
        "create" => {
            assert!(!args.iter().any(|arg| arg == "--run-now"));
            assert_eq!(flag("--mode").unwrap(), "auto");
            let row = json!({"id":format!("schedule-{}",rows.len()+1),"name":flag("--name").unwrap(),"cadence":format!("cron:{} ({})",flag("--cron").unwrap(),flag("--timezone").unwrap()),"target":format!("new-agent:{}",flag("--provider").unwrap()),"status":"active","nextRunAt":"2035-01-01T00:00:00Z","prompt":args[args.len()-2],"cwd":flag("--cwd").unwrap()});
            rows.push(row.clone());
            row
        }
        "delete" => {
            rows.retain(|row| row["id"] != args[1]);
            json!({"deleted":true})
        }
        "update" | "pause" | "resume" => {
            let row = rows.iter_mut().find(|row| row["id"] == args[1]).unwrap();
            if action == "update" {
                row["name"] = json!(flag("--name").unwrap());
                row["cadence"] = json!(format!(
                    "cron:{} ({})",
                    flag("--cron").unwrap(),
                    flag("--timezone").unwrap()
                ));
                row["target"] = json!(format!("new-agent:{}", flag("--provider").unwrap()));
                row["prompt"] = json!(flag("--prompt").unwrap());
            } else {
                row["status"] = json!(if action == "pause" {
                    "paused"
                } else {
                    "active"
                });
                row["nextRunAt"] = if action == "pause" {
                    Value::Null
                } else {
                    json!("2035-01-01T00:00:00Z")
                };
            }
            row.clone()
        }
        other => panic!("unexpected command {other}"),
    };
    if action != "ls" {
        fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();
    }
    if action == "create" && PathBuf::from("lose-reply").exists() {
        fs::write(report, "not json").unwrap();
        return;
    }
    fs::write(report, serde_json::to_vec(&result).unwrap()).unwrap();
}

#[test]
fn global_and_task_schedules_update_pause_resume_and_survive_reopen() {
    let fixture = Fixture::new();
    let session = fixture.session();
    assert_eq!(
        session.service_operation("supervision", json!({})).unwrap()["status"],
        "unconfigured"
    );
    let task = session
        .create_task(serde_json::from_value(fixture.input()).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let global = session
        .service_operation("supervision", preferences())
        .unwrap();
    let task_schedule = session
        .task_operation(id, "supervision", preferences())
        .unwrap();
    assert_ne!(global["id"], task_schedule["id"]);
    assert_eq!(fixture.rows().len(), 2);
    let prompt = fixture.rows()[1]["prompt"].as_str().unwrap().to_owned();
    assert!(prompt.contains("--iterations 1"));
    assert!(prompt.contains(&format!("--task {id}")));
    assert!(!prompt.contains("仅保存任务，不自动运行"));
    assert!(prompt.contains("不启动或恢复任务"));
    let paused = session
        .task_operation(id, "supervision", json!({"action":"pause"}))
        .unwrap();
    assert_eq!(paused["status"], "paused");
    assert!(paused["next_run_at"].is_null());
    let mut changed = preferences();
    changed["cron"] = json!("0 3 1 1 *");
    let updated = session.task_operation(id, "supervision", changed).unwrap();
    assert_eq!(updated["id"], task_schedule["id"]);
    assert_eq!(updated["status"], "paused");
    drop(session);
    let reopened = fixture.session();
    assert_eq!(
        reopened
            .task_operation(id, "supervision", json!({}))
            .unwrap()["cron"],
        "0 3 1 1 *"
    );
    assert_eq!(
        reopened
            .task_operation(id, "supervision", json!({"action":"resume"}))
            .unwrap()["status"],
        "active"
    );
    assert_eq!(fixture.rows().len(), 2);
}

#[test]
fn create_failure_keeps_the_task_and_preferences_and_retry_does_not_duplicate() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("fail-before"), "").unwrap();
    let session = fixture.session();
    let mut input = fixture.input();
    let mut prefs = preferences();
    prefs.as_object_mut().unwrap().remove("action");
    input["supervision"] = prefs;
    let created = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    assert!(created["supervision_error"]
        .as_str()
        .unwrap()
        .contains("任务已创建"));
    assert_eq!(session.list_tasks().len(), 1);
    let state: Value =
        serde_json::from_slice(&fs::read(fixture.0.join("supervision.json")).unwrap()).unwrap();
    assert_eq!(
        state["scopes"]["task-1"]["preferences"]["timezone"],
        "Asia/Shanghai"
    );
    fs::remove_file(fixture.0.join("fail-before")).unwrap();
    fs::write(fixture.0.join("lose-reply"), "").unwrap();
    assert!(session
        .task_operation("task-1", "supervision", preferences())
        .is_err());
    assert_eq!(fixture.rows().len(), 1);
    fs::remove_file(fixture.0.join("lose-reply")).unwrap();
    let accepted = session
        .task_operation("task-1", "supervision", preferences())
        .unwrap();
    assert_eq!(accepted["status"], "active");
    assert_eq!(fixture.rows().len(), 1);
}

#[test]
fn duplicate_names_invalid_inputs_and_unknown_tasks_do_not_mutate_schedules() {
    let fixture = Fixture::new();
    let session = fixture.session();
    session
        .service_operation("supervision", preferences())
        .unwrap();
    fs::write(fixture.0.join("duplicate"), "").unwrap();
    assert!(session
        .service_operation("supervision", preferences())
        .unwrap_err()
        .contains("多个同名"));
    assert_eq!(fixture.rows().len(), 1);
    assert!(session
        .task_operation("task-404", "supervision", preferences())
        .is_err());
    for (field, value) in [
        ("cron", "* *"),
        ("timezone", "No/Such_Timezone"),
        ("provider", "codex; touch secret"),
    ] {
        let mut input = preferences();
        input[field] = json!(value);
        assert!(session.service_operation("supervision", input).is_err());
    }
    let status = session.service_operation("supervision", json!({})).unwrap();
    assert_eq!(status["status"], "unavailable");
    assert_eq!(status["last_known_status"], "active");
}

#[test]
fn readonly_watch_works_during_a_console_write_session_without_changing_task_state() {
    let fixture = Fixture::new();
    let session = fixture.session();
    let task = session
        .create_task(serde_json::from_value(fixture.input()).unwrap())
        .unwrap();
    let path = fixture.0.join("native-tasks/task-1.json");
    let before = fs::read(&path).unwrap();
    let args = vec![
        "--data-dir".into(),
        fixture.0.clone().into_os_string(),
        "--task".into(),
        task["id"].as_str().unwrap().into(),
        "--iterations".into(),
        "1".into(),
    ];
    let rows = watch_once(&args).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(fs::read(path).unwrap(), before);
    let mut invalid = args;
    invalid.push("--resume".into());
    invalid.push("1".into());
    assert!(watch_once(&invalid).is_err());
    assert!(Preferences {
        timezone: "No/Such_Zone".into(),
        ..Preferences::default()
    }
    .validate()
    .is_err());
}

#[test]
fn concurrent_saves_reuse_one_schedule_and_structured_server_state_is_supported() {
    let fixture = Fixture::new();
    let session = fixture.session();
    let other = session.clone();
    let thread = std::thread::spawn(move || {
        other
            .service_operation("supervision", preferences())
            .unwrap()
    });
    let first = session
        .service_operation("supervision", preferences())
        .unwrap();
    let second = thread.join().unwrap();
    assert_eq!(first["id"], second["id"]);
    assert_eq!(fixture.rows().len(), 1);
    let mut rows = fixture.rows();
    rows[0]["cadence"] = json!({"type":"cron","expression":"0 0 1 1 *","timezone":"UTC"});
    rows[0]["target"] =
        json!({"type":"new-agent","config":{"provider":"codex","model":"gpt-6.1-sol"}});
    fs::write(
        fixture.0.join("mock-schedules.json"),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
    let view = session.service_operation("supervision", json!({})).unwrap();
    assert_eq!(view["provider"], "codex/gpt-6.1-sol");
    assert_eq!(view["timezone"], "UTC");
    rows[0]["id"] = json!("../../other");
    fs::write(
        fixture.0.join("mock-schedules.json"),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
    assert!(session
        .service_operation("supervision", json!({"action":"pause"}))
        .is_err());
    assert_eq!(fixture.rows()[0]["status"], "active");
}

#[test]
fn permanent_task_cleanup_deletes_its_schedule_but_preserves_global_supervision() {
    let fixture = Fixture::new();
    let session = fixture.session();
    let task=session.create_task(serde_json::from_value(json!({"name":"清理巡检任务","modules":[{"name":"command","program":std::env::current_exe().unwrap(),"args":["--help"],"cwd":fixture.0}]})).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    session
        .service_operation(
            "supervision",
            json!({"action":"save","cron":"*/15 * * * *","timezone":"UTC","provider":"codex"}),
        )
        .unwrap();
    session
        .task_operation(
            id,
            "supervision",
            json!({"action":"save","cron":"*/20 * * * *","timezone":"UTC","provider":"codex"}),
        )
        .unwrap();
    assert_eq!(fixture.rows().len(), 2);
    session.task_operation(id, "delete", json!({})).unwrap();
    let schedules = fixture.rows();
    assert_eq!(schedules.len(), 1);
    assert!(!schedules[0]["name"].as_str().unwrap().contains(id));
    let store: Value =
        serde_json::from_slice(&fs::read(fixture.0.join("supervision.json")).unwrap()).unwrap();
    assert!(store["scopes"].get(id).is_none());
    assert!(store["scopes"]["global"].is_object());
}
