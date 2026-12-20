use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

struct Run(PathBuf);

impl Run {
    fn new() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "conveyor-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn command(&self, action: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_auto-monitor-cli"));
        command
            .args(["conveyor", action, "--state-dir"])
            .arg(self.0.join("log"));
        command
    }

    fn status(&self) -> Value {
        result(self.command("status").output().unwrap())
    }

    fn message(
        &self,
        task: &str,
        stage: &str,
        verdict: &str,
        to: Option<&str>,
        payload: Value,
    ) -> Value {
        let state = self.status();
        let delivery = state["ready"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ready| ready["task_id"] == task)
            .unwrap_or_else(|| panic!("{task} not ready: {state}"));
        assert_eq!(delivery["stage"], stage, "{state}");
        let issues = if matches!(verdict, "REJECT" | "NEED_INFO" | "RULED") {
            json!([{"id":"I-1","severity":"major","location":"docs/design/design.md:4","desc":"接口定义缺失","suggestion":"补齐返回类型"}])
        } else {
            json!([])
        };
        json!({"msg_id":format!("m-{}", state["state"]["messages"].as_u64().unwrap()+1),
            "task_id":task,"stage":stage,"from":delivery["to"],"to":to,"reply_to":delivery["reply_to"],
            "round":1,"verdict":verdict,"issues":issues,"payload":payload,"refs":["REQ-1"],"ts":"2026-12-19T09:00:00Z"})
    }

    fn submit(&self, input: &Value) -> Value {
        let raw = format!("  {input}\n");
        result(self.send(input["from"].as_str().unwrap(), &raw))
    }

    fn send(&self, actor: &str, raw: &str) -> Output {
        let path = self.0.join("message.json");
        fs::write(&path, raw).unwrap();
        self.command("submit")
            .args(["--as", actor, "--file"])
            .arg(path)
            .output()
            .unwrap()
    }

    fn step(
        &self,
        task: &str,
        stage: &str,
        verdict: &str,
        to: Option<&str>,
        payload: Value,
    ) -> Value {
        self.submit(&self.message(task, stage, verdict, to, payload))
    }

    fn stages(&self, task: &str, rows: &[(&str, &str, Option<&str>)]) {
        for &(stage, verdict, to) in rows {
            self.step(task, stage, verdict, to, json!({}));
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn result(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn rejected(output: Output, needle: &str) -> Value {
    assert_eq!(output.status.code(), Some(2));
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["accepted"], false);
    assert!(
        reply["reason"].as_str().unwrap().contains(needle),
        "{reply}"
    );
    reply
}

fn task(id: &str, dependencies: &[&str]) -> Value {
    json!({"id":id,"title":"交付接口","description":"提供可观察的业务行为","acceptance":["请求返回批准结果"],"depends_on":dependencies,"boundaries":["仅修改此接口"]})
}

const DESIGN: &[(&str, &str, Option<&str>)] = &[
    ("design", "SUBMIT", Some("reviewer")),
    ("design_review", "PASS", Some("tool")),
    ("record_design", "PASS", None),
];

const IMPLEMENT: &[(&str, &str, Option<&str>)] = &[
    ("test_design", "PASS", Some("tool")),
    ("record_tests", "PASS", Some("worker")),
    ("coding", "SUBMIT", Some("tool")),
    ("checks", "PASS", Some("tool")),
    ("tests", "PASS", Some("reviewer")),
    ("code_review", "PASS", Some("tool")),
    ("commit", "PASS", None),
];

#[test]
fn routes_the_whole_pipeline_with_targeted_rework_and_final_human_confirmation() {
    let run = Run::new();
    run.step(
        "T-0",
        "intake",
        "SUBMIT",
        Some("reviewer"),
        json!({"g1":true,"g2":true}),
    );
    run.step("T-0", "requirements", "NEED_INFO", Some("human"), json!({}));
    run.step(
        "T-0",
        "human_queue",
        "RULED_BY_HUMAN",
        Some("reviewer"),
        json!({"answer":"沿用现有接口"}),
    );
    run.step(
        "T-0",
        "requirements",
        "PASS",
        Some("tool"),
        json!({"tasks":[task("T-2",&["T-1"]),task("T-1",&[]),task("T-3",&[])]}),
    );
    run.stages(
        "T-0",
        &[
            ("record_requirements", "PASS", Some("human")),
            ("confirm_requirements", "PASS", None),
        ],
    );
    run.stages(
        "T-1",
        &[
            ("design", "SUBMIT", Some("reviewer")),
            ("design_review", "NEED_INFO", Some("human")),
        ],
    );
    assert!(!run.status()["ready"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["task_id"] == "T-2"));
    run.stages("T-3", DESIGN);
    run.stages(
        "T-1",
        &[
            ("human_queue", "RULED_BY_HUMAN", Some("reviewer")),
            ("design_review", "PASS", Some("tool")),
            ("record_design", "PASS", None),
        ],
    );
    run.stages("T-2", DESIGN);
    run.step(
        "T-0",
        "design_consistency",
        "REJECT",
        None,
        json!({"affected_tasks":["T-2"]}),
    );
    assert_eq!(run.status()["ready"].as_array().unwrap().len(), 1);
    run.stages("T-2", DESIGN);
    run.stages(
        "T-0",
        &[
            ("design_consistency", "PASS", Some("tool")),
            ("freeze_design", "PASS", Some("human")),
            ("confirm_design", "PASS", None),
        ],
    );
    run.stages("T-1", &IMPLEMENT[..3]);
    run.stages(
        "T-1",
        &[
            ("checks", "REJECT", Some("worker")),
            ("coding", "SUBMIT", Some("tool")),
            ("checks", "PASS", Some("tool")),
            ("tests", "REJECT", Some("worker")),
        ],
    );
    run.stages(
        "T-1",
        &[
            ("coding", "ESCALATE", Some("referee")),
            ("arbitration", "RULED", Some("worker")),
        ],
    );
    run.stages("T-1", &IMPLEMENT[2..]);
    run.stages("T-2", IMPLEMENT);
    run.stages("T-3", IMPLEMENT);
    run.step(
        "T-0",
        "regression",
        "REJECT",
        None,
        json!({"affected_tasks":["T-1"]}),
    );
    assert_eq!(run.status()["ready"].as_array().unwrap().len(), 1);
    run.stages("T-1", &IMPLEMENT[2..]);
    run.stages(
        "T-0",
        &[
            ("regression", "PASS", Some("reviewer")),
            ("acceptance", "PASS", Some("human")),
        ],
    );
    assert_eq!(
        run.status()["state"]["project"]["stage"],
        "confirm_acceptance"
    );
    run.stages("T-0", &[("confirm_acceptance", "REJECT", Some("reviewer"))]);
    run.step(
        "T-0",
        "requirements",
        "PASS",
        Some("tool"),
        json!({
            "affected_tasks":["T-2"],
            "tasks":[task("T-2",&["T-1"]),task("T-1",&[]),task("T-3",&[])]
        }),
    );
    run.stages(
        "T-0",
        &[
            ("record_requirements", "PASS", Some("human")),
            ("confirm_requirements", "PASS", None),
        ],
    );
    assert_eq!(run.status()["ready"].as_array().unwrap().len(), 1);
    run.stages("T-2", DESIGN);
    run.stages(
        "T-0",
        &[
            ("design_consistency", "PASS", Some("tool")),
            ("freeze_design", "PASS", Some("human")),
            ("confirm_design", "PASS", None),
        ],
    );
    run.stages("T-2", IMPLEMENT);
    run.stages(
        "T-0",
        &[
            ("regression", "PASS", Some("reviewer")),
            ("acceptance", "PASS", Some("human")),
        ],
    );
    run.stages("T-0", &[("confirm_acceptance", "DONE", None)]);
    assert_eq!(run.status()["state"]["project"]["stage"], "done");
    assert_eq!(run.status()["ready"], json!([]));
}

#[test]
fn rejects_invalid_stale_and_conflicting_messages_without_changing_the_journal() {
    let run = Run::new();
    let malformed = "  { invalid json\n";
    assert_eq!(
        rejected(run.send("human", malformed), "key must be")["original"],
        malformed
    );
    let first = run.message(
        "T-0",
        "intake",
        "SUBMIT",
        Some("reviewer"),
        json!({"g1":"yes"}),
    );
    rejected(run.send("human", &first.to_string()), "布尔值");
    let mut first = run.message("T-0", "intake", "SUBMIT", Some("reviewer"), json!({}));
    rejected(run.send("reviewer", &first.to_string()), "角色");
    first["round"] = json!(0);
    rejected(run.send("human", &first.to_string()), "轮次");
    first["round"] = json!(1);
    let original = format!("  {first}\n");
    let state = result(run.send("human", &original));
    assert_eq!(result(run.send("human", &original)), state);
    rejected(run.send("human", &first.to_string()), "msg_id");
    let mut stale = run.message(
        "T-0",
        "requirements",
        "PASS",
        Some("tool"),
        json!({"tasks":[task("T-1",&[])]}),
    );
    stale["reply_to"] = json!("expired");
    rejected(run.send("reviewer", &stale.to_string()), "reply_to");
    assert_eq!(state, run.status());
    let raw = fs::read_to_string(run.0.join("log/00000000000000000001.json")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&raw).unwrap()["raw"],
        original
    );
    fs::rename(
        run.0.join("log/00000000000000000001.json"),
        run.0.join("log/00000000000000000002.json"),
    )
    .unwrap();
    let error = run.command("status").output().unwrap();
    assert!(!error.status.success());
    assert!(String::from_utf8_lossy(&error.stderr).contains("日志序号"));
}

#[test]
fn rejects_wrong_affected_tasks_and_recovers_a_tool_budget_notice() {
    let run = Run::new();
    run.stages("T-0", &[("intake", "SUBMIT", Some("reviewer"))]);
    for (tasks, error) in [
        (json!([]), "数量"),
        (
            json!([task("T-2", &["T-1"]), task("T-1", &["T-2"])]),
            "cycle",
        ),
        (json!([task("T-0", &[])]), "合法编号"),
        (json!([task("T-1", &["T-9"])]), "undeclared"),
    ] {
        let message = run.message(
            "T-0",
            "requirements",
            "PASS",
            Some("tool"),
            json!({"tasks":tasks}),
        );
        rejected(run.send("reviewer", &message.to_string()), error);
    }
    let mut report = run.message(
        "T-0",
        "requirements",
        "PASS",
        Some("worker"),
        json!({"tasks":[task("T-1",&[])]}),
    );
    rejected(run.send("reviewer", &report.to_string()), "to 与路由不符");
    report["to"] = json!("tool");
    report["tokens"] = json!(8);
    run.submit(&report);
    run.stages("T-0", &[("record_requirements", "PASS", None)]);
    let mut budget = run.message(
        "T-1",
        "design",
        "ESCALATE_HUMAN",
        Some("human"),
        json!({"reason":"预算耗尽"}),
    );
    budget["from"] = json!("tool");
    run.submit(&budget);
    run.stages("T-1", &[("human_queue", "RULED_BY_HUMAN", Some("worker"))]);
    run.stages("T-1", DESIGN);
    for (ids, error) in [
        (json!([]), "至少"),
        (json!(["T-9"]), "不存在"),
        (json!(["T-1", "T-1"]), "重复"),
        (json!([1]), "编号"),
    ] {
        let report = run.message(
            "T-0",
            "design_consistency",
            "REJECT",
            None,
            json!({"affected_tasks":ids}),
        );
        rejected(run.send("reviewer", &report.to_string()), error);
    }
    run.stages(
        "T-0",
        &[
            ("design_consistency", "PASS", Some("tool")),
            ("freeze_design", "PASS", None),
        ],
    );
    assert_eq!(run.status()["ready"][0]["stage"], "test_design");
    assert_eq!(run.status()["state"]["reported_tokens"], 8);
}

#[test]
fn arbitration_only_resumes_a_legal_phase_and_cannot_reject_the_same_ruling_again() {
    let run = Run::new();
    run.stages("T-0", &[("intake", "SUBMIT", Some("reviewer"))]);
    run.step(
        "T-0",
        "requirements",
        "PASS",
        Some("tool"),
        json!({"tasks":[task("T-1",&[])]}),
    );
    run.stages("T-0", &[("record_requirements", "PASS", None)]);
    let wrong_action = run.message("T-1", "design", "PASS", Some("reviewer"), json!({}));
    rejected(run.send("worker", &wrong_action.to_string()), "不接受");
    run.stages("T-1", &[("design", "SUBMIT", Some("reviewer"))]);
    let mut no_issues = run.message("T-1", "design_review", "REJECT", Some("worker"), json!({}));
    no_issues["issues"] = json!([]);
    rejected(run.send("reviewer", &no_issues.to_string()), "具体问题");
    run.stages(
        "T-1",
        &[
            ("design_review", "REJECT", Some("worker")),
            ("design", "SUBMIT", Some("reviewer")),
            ("design_review", "ESCALATE", Some("referee")),
        ],
    );
    let wrong_route = run.message(
        "T-1",
        "arbitration",
        "RULED",
        Some("tool"),
        json!({"resume_stage":"commit"}),
    );
    rejected(
        run.send("referee", &wrong_route.to_string()),
        "裁决只能恢复",
    );
    run.step(
        "T-1",
        "arbitration",
        "RULED",
        Some("worker"),
        json!({"resume_stage":"design"}),
    );
    assert_eq!(run.status()["state"]["tasks"][0]["position"]["round"], 0);
    run.stages("T-1", &[("design", "SUBMIT", Some("reviewer"))]);
    let same_issue = run.message("T-1", "design_review", "REJECT", Some("worker"), json!({}));
    rejected(run.send("reviewer", &same_issue.to_string()), "已裁决");
    run.stages(
        "T-1",
        &[
            ("design_review", "PASS", Some("tool")),
            ("record_design", "PASS", None),
        ],
    );
}

#[test]
fn concurrent_identical_submissions_write_one_entry_and_replay_detects_corruption() {
    use std::process::Stdio;
    let run = Run::new();
    let message = run.message("T-0", "intake", "SUBMIT", Some("reviewer"), json!({}));
    let path = run.0.join("same.json");
    fs::write(&path, message.to_string()).unwrap();
    let process = || {
        run.command("submit")
            .args(["--as", "human", "--file"])
            .arg(&path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let left = process();
    let right = process();
    assert_eq!(
        result(left.wait_with_output().unwrap()),
        result(right.wait_with_output().unwrap())
    );
    let log = run.0.join("log");
    let first = log.join("00000000000000000001.json");
    let second = log.join("00000000000000000002.json");
    let large = " ".repeat(2 * 1024 * 1024 + 1);
    rejected(run.send("human", &large), "超过 2 MiB");
    assert!(!second.exists());
    fs::copy(&first, &second).unwrap();
    let duplicate = run.command("status").output().unwrap();
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("重复的 msg_id"));
    let mut entry: Value = serde_json::from_slice(&fs::read(&second).unwrap()).unwrap();
    entry["version"] = json!(2);
    fs::write(&second, entry.to_string()).unwrap();
    let unsupported = run.command("status").output().unwrap();
    assert!(String::from_utf8_lossy(&unsupported.stderr).contains("不支持的日志版本"));
}

#[test]
fn command_help_and_usage_identify_the_supported_entry() {
    let cli = env!("CARGO_BIN_EXE_auto-monitor-cli");
    for args in [&["--help"][..], &["conveyor", "--help"][..]] {
        let help = Command::new(cli).args(args).output().unwrap();
        assert!(help.status.success());
        assert!(String::from_utf8_lossy(&help.stdout).contains("auto-monitor-cli conveyor"));
    }
    let unsupported = Command::new(cli)
        .args(["conveyor", "invalid"])
        .output()
        .unwrap();
    assert!(!unsupported.status.success());
    assert!(String::from_utf8_lossy(&unsupported.stderr).contains("conveyor status"));
}

fn strict(
    run: &Run,
    task: &str,
    stage: &str,
    verdict: &str,
    to: Option<&str>,
    payload: Value,
) -> Value {
    let mut message = run.message(task, stage, verdict, to, payload);
    message["schema_version"] = json!(1);
    let object = message.as_object_mut().unwrap();
    if let Some(parent) = object.remove("reply_to").filter(|value| !value.is_null()) {
        object.insert("parent_id".into(), parent);
    }
    object.insert("refs".into(), json!({"requirement":"REQ-1"}));
    for issue in object["issues"].as_array_mut().unwrap() {
        issue["severity"] = json!("BLOCKER");
        issue["status"] = json!("OPEN");
    }
    message
}

fn strict_begin(run: &Run, config: Value) {
    let mut intake = strict(run, "T-0", "intake", "SUBMIT", Some("reviewer"), config);
    intake["task_id"] = json!("REQ-1");
    run.submit(&intake);
    run.submit(&strict(
        run,
        "REQ-1",
        "requirements",
        "PASS",
        Some("tool"),
        json!({"tasks":[task("T-1",&[])]}),
    ));
    run.submit(&strict(
        run,
        "REQ-1",
        "record_requirements",
        "PASS",
        None,
        json!({"artifact":"docs/requirements/T-1.md"}),
    ));
}

#[test]
fn strict_schema_and_sender_escalation_replay_the_same_decision() {
    use std::io::Write;
    let run = Run::new();
    strict_begin(&run, json!({}));
    let design = json!({"design":"设计","files_touched":["src/lib.rs"],"requirements":["T-1"]});
    for round in [1, 2] {
        run.submit(&strict(
            &run,
            "T-1",
            "design",
            "SUBMIT",
            Some("reviewer"),
            design.clone(),
        ));
        let mut review = strict(
            &run,
            "T-1",
            "design_review",
            "REJECT",
            Some("worker"),
            json!({}),
        );
        review["round"] = json!(round);
        run.submit(&review);
    }
    let state = run.status();
    assert_eq!(state["ready"][0]["stage"], "arbitration");
    let log = run.0.join("log/messages.jsonl");
    let committed = fs::read_to_string(&log).unwrap();
    let last: Value = serde_json::from_str(committed.lines().last().unwrap()).unwrap();
    assert_eq!(last["escalation"], "连续两轮 BLOCKER 数量未减少");
    assert!(last["raw"].as_str().unwrap().contains("REJECT"));
    fs::OpenOptions::new()
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(b"{ incomplete")
        .unwrap();
    assert_eq!(run.status(), state);
    run.submit(&strict(
        &run,
        "T-1",
        "arbitration",
        "ESCALATE_HUMAN",
        Some("human"),
        json!({}),
    ));
    let ruled = run.submit(&strict(
        &run,
        "T-1",
        "human_queue",
        "RULED_BY_HUMAN",
        Some("reviewer"),
        json!({}),
    ));
    assert_eq!(ruled["state"]["tasks"][0]["position"]["ruled"], true);
    assert_eq!(ruled["state"]["tasks"][0]["position"]["round"], 0);
    assert!(!fs::read_to_string(&log).unwrap().contains("incomplete"));
    let legacy = run.message("T-1", "design_review", "REJECT", Some("worker"), json!({}));
    rejected(run.send("reviewer", &legacy.to_string()), "不能混用");
}

#[test]
fn strict_reject_limits_hold_even_when_the_issue_is_minor() {
    for (config, reason) in [
        (json!({"stage_rounds":1}), "阶段返工次数达到上限"),
        (json!({"task_rounds":1}), "派单总返工次数达到上限"),
    ] {
        let run = Run::new();
        strict_begin(&run, config);
        let empty = strict(&run, "T-1", "design", "SUBMIT", Some("reviewer"), json!({}));
        rejected(run.send("worker", &empty.to_string()), "/payload/design");
        run.submit(&strict(
            &run,
            "T-1",
            "design",
            "SUBMIT",
            Some("reviewer"),
            json!({"design":"D1","files_touched":["src.rs"],"requirements":["T-1"]}),
        ));
        let mut review = strict(
            &run,
            "T-1",
            "design_review",
            "REJECT",
            Some("worker"),
            json!({}),
        );
        review["issues"][0]["severity"] = json!("MINOR");
        run.submit(&review);
        assert_eq!(run.status()["ready"][0]["stage"], "arbitration");
        assert!(fs::read_to_string(run.0.join("log/messages.jsonl"))
            .unwrap()
            .contains(reason));
    }
}

#[test]
fn schema_rejects_invalid_fields_and_watchdog_reads_metered_messages() {
    let run = Run::new();
    let intake = strict(&run, "T-0", "intake", "SUBMIT", Some("reviewer"), json!({}));
    for (key, value, error) in [
        ("schema_version", json!(2), "/schema_version"),
        ("verdict", json!("UNKNOWN"), "enum"),
        ("payload", json!("string"), "object"),
        ("msg_id", json!(""), "minLength"),
        ("msg_id", json!("x".repeat(129)), "maxLength"),
        ("task_id", json!("T-00"), "pattern"),
        ("ts", json!("not-a-date"), "date-time"),
        ("round", json!(0), "minimum"),
        ("round", json!(u64::MAX), "maximum"),
        ("unknown", json!({}), "未登记字段"),
    ] {
        let mut invalid = intake.clone();
        invalid[key] = value;
        rejected(run.send("human", &invalid.to_string()), error);
    }
    let config = run.0.join("watchdog.json");
    fs::write(&config, r#"{"max_tokens":9}"#).unwrap();
    let watchdog = || {
        result(
            run.command("watchdog")
                .arg("--file")
                .arg(&config)
                .output()
                .unwrap(),
        )
    };
    assert_eq!(watchdog()["held"], false);
    run.submit(&intake);
    let empty_plan = strict(
        &run,
        "T-0",
        "requirements",
        "PASS",
        Some("tool"),
        json!({"tasks":[]}),
    );
    rejected(run.send("reviewer", &empty_plan.to_string()), "minItems");
    let mut data = strict(
        &run,
        "T-0",
        "requirements",
        "PASS",
        Some("tool"),
        json!({"tasks":[task("T-1",&[])]}),
    );
    data["meta"] = json!({"tokens_in":5,"tokens_out":4});
    run.submit(&data);
    let alert = watchdog();
    assert_eq!(alert["tokens"], 9);
    assert_eq!(alert["reasons"], json!(["tokens"]));
    assert_eq!(watchdog(), alert);
    let path = run.0.join("log/messages.jsonl");
    let raw = fs::read_to_string(&path).unwrap();
    use std::io::Write;
    writeln!(
        fs::OpenOptions::new().append(true).open(&path).unwrap(),
        "{}",
        raw.lines().next().unwrap()
    )
    .unwrap();
    let invalid = run.command("status").output().unwrap();
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("日志版本无效或 msg_id 重复"));
}

#[cfg(target_os = "linux")]
#[test]
fn strict_checks_require_a_bound_tool_execution_and_preserve_real_results() {
    let run = Run::new();
    let project = run.0.join("workspace");
    fs::create_dir(&project).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&project)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-b", "main"]);
    fs::write(project.join("main.txt"), "baseline\n").unwrap();
    git(&["add", "main.txt"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@localhost",
        "commit",
        "-m",
        "baseline",
    ]);
    strict_begin(&run, json!({}));
    for (id, stage, verdict, to, payload) in [
        (
            "T-1",
            "design",
            "SUBMIT",
            Some("reviewer"),
            json!({"design":"修改 main.txt","files_touched":["main.txt"],"requirements":["T-1"]}),
        ),
        ("T-1", "design_review", "PASS", Some("tool"), json!({})),
        (
            "T-1",
            "record_design",
            "PASS",
            None,
            json!({"artifact":"docs/design/design.md"}),
        ),
        (
            "REQ-1",
            "design_consistency",
            "PASS",
            Some("tool"),
            json!({}),
        ),
        (
            "REQ-1",
            "freeze_design",
            "PASS",
            None,
            json!({"tag":"fixture-design","commit":git(&["rev-parse","HEAD"])}),
        ),
        (
            "T-1",
            "test_design",
            "SUBMIT",
            Some("tool"),
            json!({"tests":["main.txt 内容检查"],"acceptance":["真实结果"]}),
        ),
        (
            "T-1",
            "record_tests",
            "PASS",
            Some("worker"),
            json!({"artifact":"docs/test/T-1.md"}),
        ),
    ] {
        run.submit(&strict(&run, id, stage, verdict, to, payload));
    }
    fs::write(project.join("main.txt"), "changed\n").unwrap();
    git(&["add", "main.txt"]);
    let tree = git(&["write-tree"]);
    run.submit(&strict(
        &run,
        "T-1",
        "coding",
        "SUBMIT",
        Some("tool"),
        json!({"candidate":tree}),
    ));
    let forged = strict(
        &run,
        "T-1",
        "checks",
        "PASS",
        Some("tool"),
        json!({"candidate":tree,"results":[{"id":"build","exit_code":0,"stdout":"missing","stderr":"missing"}]}),
    );
    rejected(run.send("tool", &forged.to_string()), "tool-check");
    let watch_file = run.0.join("watchdog.json");
    fs::write(&watch_file, r#"{"deadline":"2000-01-01T00:00:00Z"}"#).unwrap();
    let tool_file = run.0.join("tool.json");
    let before = run.status();
    fs::write(&tool_file, json!({"task_id":"T-1","parent_id":before["ready"][0]["reply_to"],"workspace":project,
        "timeout_seconds":15,"commands":[{"id":"interruptible","program":"/bin/sh","args":["-c","printf started > \"$TMPDIR/started\"; sleep 12"]}]}).to_string()).unwrap();
    let started = std::time::Instant::now();
    let child = run
        .command("tool-check")
        .arg("--file")
        .arg(&tool_file)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    loop {
        let marker = fs::read_dir(run.0.join("log/tool-results"))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .any(|attempt| attempt.path().join("scratch/started").is_file());
        if marker {
            break;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "工具未达到执行点"
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    result(
        run.command("watchdog")
            .arg("--file")
            .arg(&watch_file)
            .output()
            .unwrap(),
    );
    let stopped = child.wait_with_output().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    assert!(String::from_utf8_lossy(&stopped.stderr).contains("保留已经采集的日志"));
    assert_eq!(before, run.status());
    fs::rename(
        run.0.join("log/watchdog/hold.json"),
        run.0.join("log/watchdog/interrupted.json"),
    )
    .unwrap();
    let check = |program: &str| {
        let state = run.status();
        let config = json!({"task_id":state["ready"][0]["task_id"],"parent_id":state["ready"][0]["reply_to"],"workspace":project,
            "affected_tasks":["T-1"],"timeout_seconds":15,"commands":[{"id":"real","program":"/bin/sh","args":["-c",program]}]});
        let file = run.0.join("tool.json");
        fs::write(&file, config.to_string()).unwrap();
        result(
            run.command("tool-check")
                .arg("--file")
                .arg(file)
                .output()
                .unwrap(),
        )
    };
    assert_eq!(
        check("printf real_failure >&2; exit 7")["ready"][0]["stage"],
        "coding"
    );
    run.submit(&strict(
        &run,
        "T-1",
        "coding",
        "SUBMIT",
        Some("tool"),
        json!({"candidate":tree}),
    ));
    let before = run.status();
    let hold = result(
        run.command("watchdog")
            .arg("--file")
            .arg(&watch_file)
            .output()
            .unwrap(),
    );
    assert_eq!(hold["reasons"], json!(["deadline"]));
    assert_eq!(run.status(), before);
    let blocked = run
        .command("tool-check")
        .arg("--file")
        .arg(run.0.join("tool.json"))
        .output()
        .unwrap();
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("Watchdog 已挂起"));
    fs::rename(
        run.0.join("log/watchdog/hold.json"),
        run.0.join("log/watchdog/released.json"),
    )
    .unwrap();
    assert_eq!(
        check("test -f main.txt && printf actual_pass")["ready"][0]["stage"],
        "tests"
    );
    let log = fs::read_to_string(run.0.join("log/messages.jsonl")).unwrap();
    let receipts: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|entry| serde_json::from_str::<Value>(entry["raw"].as_str().unwrap()).unwrap())
        .filter(|report| report["stage"] == "checks")
        .collect();
    assert_eq!(receipts.len(), 2);
    assert_eq!(receipts[0]["payload"]["results"][1]["exit_code"], 7);
    assert_eq!(
        fs::read_to_string(
            receipts[0]["payload"]["results"][1]["stderr"]
                .as_str()
                .unwrap()
        )
        .unwrap(),
        "real_failure"
    );
    assert_eq!(
        fs::read_to_string(
            receipts[1]["payload"]["results"][1]["stdout"]
                .as_str()
                .unwrap()
        )
        .unwrap(),
        "actual_pass"
    );
    assert_eq!(
        check("grep -q changed main.txt")["ready"][0]["stage"],
        "code_review"
    );
    run.submit(&strict(
        &run,
        "T-1",
        "code_review",
        "PASS",
        Some("tool"),
        json!({}),
    ));
    // Git publication is an external fixture here. Regression uses the native Tool.
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@localhost",
        "commit",
        "-m",
        "完成 T-1",
    ]);
    let commit = git(&["rev-parse", "HEAD"]);
    run.submit(&strict(&run,"T-1","commit","DONE",None,json!({"candidate":tree,"commit":commit,
        "dod":{"build":true,"lint":true,"scope":true,"security":true,"secrets":true,"tests":true,"coverage":true,"review":true,"docs":true,"trace":true}})));
    assert_eq!(run.status()["ready"][0]["stage"], "regression");
    assert_eq!(check("exit 6")["ready"][0]["stage"], "coding");
    fs::write(project.join("unapproved.txt"), "outside design\n").unwrap();
    git(&["add", "unapproved.txt"]);
    run.submit(&strict(
        &run,
        "T-1",
        "coding",
        "SUBMIT",
        Some("tool"),
        json!({"candidate":git(&["write-tree"])}),
    ));
    assert_eq!(check("exit 8")["ready"][0]["stage"], "coding");
    let journal = fs::read_to_string(run.0.join("log/messages.jsonl")).unwrap();
    let scope_entry: Value = serde_json::from_str(journal.lines().last().unwrap()).unwrap();
    let scope: Value = serde_json::from_str(scope_entry["raw"].as_str().unwrap()).unwrap();
    assert_eq!(scope["payload"]["results"].as_array().unwrap().len(), 1);
    assert_eq!(scope["payload"]["results"][0]["id"], "files_touched");
    assert_eq!(scope["payload"]["results"][0]["exit_code"], 1);
}
