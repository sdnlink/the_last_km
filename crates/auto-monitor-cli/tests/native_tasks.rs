use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
const BIN: &str = env!("CARGO_BIN_EXE_auto-monitor-cli");

#[test]
fn installation_cli_observes_a_locked_console_and_reuses_an_existing_executable() {
    use auto_monitor_core::console_session::Session;
    let dir = Directory::new();
    let data = dir.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    fs::write(
        data.join("agent-settings.json"),
        json!({"agents":{"codex":{"executable":BIN}}}).to_string(),
    )
    .unwrap();
    let started = session
        .service_operation("agents-install", json!({"provider":"codex"}))
        .unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let result = session
            .service_operation("agents-installations", json!({}))
            .unwrap();
        if result["jobs"][0]["status"] == "succeeded" {
            break;
        }
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let observed = Command::new(BIN)
        .args(["agents-installations", "--data-dir"])
        .arg(&data)
        .output()
        .unwrap();
    assert!(
        observed.status.success(),
        "{}",
        String::from_utf8_lossy(&observed.stderr)
    );
    let result: Value = serde_json::from_slice(&observed.stdout).unwrap();
    assert_eq!(result["jobs"][0]["id"], started["id"]);
    assert_eq!(result["jobs"][0]["status"], "succeeded");
    drop(session);
    let input = dir.0.join("install.json");
    fs::write(&input, json!({"provider":"codex"}).to_string()).unwrap();
    let installed = Command::new(BIN)
        .args(["agents-install", "--data-dir"])
        .arg(&data)
        .arg("--file")
        .arg(input)
        .output()
        .unwrap();
    assert!(
        installed.status.success(),
        "{}",
        String::from_utf8_lossy(&installed.stderr)
    );
    let text = String::from_utf8(installed.stdout).unwrap();
    let result: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(result["status"], "succeeded");
    assert_eq!(result["executable"], BIN);
    assert!(!data.join("agent-tools").exists());
}
#[test]
fn continue_without_an_open_console_actually_runs_the_pending_task() {
    let dir = Directory::new();
    let input = dir.0.join("input.json");
    fs::write(&input,json!({"name":"独立恢复","modules":[{"name":"版本检查","program":BIN,"cwd":dir.0,"args":["--version"]}]}).to_string()).unwrap();
    let created = dir
        .command("create")
        .arg("--file")
        .arg(input)
        .output()
        .unwrap();
    assert!(created.status.success());
    let task: Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = task["id"].as_str().unwrap();
    let continued = Command::new(BIN)
        .args(["continue", "--data-dir"])
        .arg(dir.0.join("data"))
        .args(["--task", id])
        .output()
        .unwrap();
    assert!(
        continued.status.success(),
        "{}",
        String::from_utf8_lossy(&continued.stderr)
    );
    let rows: Value = serde_json::from_slice(&continued.stdout).unwrap();
    assert_eq!(rows[0]["status"], "Succeeded");
    let repeated = dir
        .command("continue")
        .args(["--task", id])
        .output()
        .unwrap();
    assert!(repeated.status.success());
    let rows: Value = serde_json::from_slice(&repeated.stdout).unwrap();
    assert_eq!(rows[0]["modules"][0]["attempt"], 1);
}
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "native-cli-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn command(&self, action: &str) -> Command {
        let mut command = Command::new(BIN);
        command
            .args(["tasks", action, "--data-dir"])
            .arg(self.0.join("data"));
        command
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn native_task_cli_creates_executes_reopens_and_reads_logs() {
    let dir = Directory::new();
    let input = dir.0.join("input.json");
    fs::write(&input, json!({"name":"原生命令", "modules":[{"name":"版本检查", "program":BIN,"cwd":dir.0,"args":["--version"]}]}).to_string()).unwrap();
    let created = dir
        .command("create")
        .arg("--file")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let created: Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = created["id"].as_str().unwrap();
    let run = dir.command("run").args(["--task", id]).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout)
        .contains(&format!("auto-monitor-cli {}", env!("CARGO_PKG_VERSION"))));
    let listed = dir.command("list").output().unwrap();
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed[0]["status"], "Succeeded");
    let logs = dir
        .command("logs")
        .args(["--task", id, "--module", "module-1"])
        .output()
        .unwrap();
    let logs: Value = serde_json::from_slice(&logs.stdout).unwrap();
    let bytes: Vec<u8> = serde_json::from_value(logs["stdout"].clone()).unwrap();
    assert_eq!(bytes, run.stdout);
    // Already completed commands never execute again through task resume.
    assert!(!dir
        .command("run")
        .args(["--task", id])
        .output()
        .unwrap()
        .status
        .success());
}
#[test]
fn invalid_native_options_do_not_create_a_store() {
    let dir = Directory::new();
    for action in ["create", "run", "logs", "invalid"] {
        assert!(!dir.command(action).output().unwrap().status.success());
    }
    assert!(!dir.0.join("data").exists());
    assert!(!dir
        .command("list")
        .args(["--task", "x"])
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn native_watch_filters_the_selected_task_without_acquiring_a_write_lock() {
    let dir = Directory::new();
    let input = dir.0.join("input.json");
    fs::write(&input,json!({"name":"观察任务","modules":[{"name":"版本","program":BIN,"cwd":dir.0,"args":["--version"]}]}).to_string()).unwrap();
    for _ in 0..2 {
        assert!(dir
            .command("create")
            .arg("--file")
            .arg(&input)
            .output()
            .unwrap()
            .status
            .success());
    }
    let _open_session =
        auto_monitor_core::console_session::Session::open(&dir.0.join("data"), &[], vec![])
            .unwrap();
    for action in ["status", "watch"] {
        let mut command = Command::new(BIN);
        command
            .args([action, "--data-dir"])
            .arg(dir.0.join("data"))
            .args(["--task", "task-2"]);
        if action == "watch" {
            command.args(["--iterations", "2", "--interval-ms", "100"]);
        }
        let result = command.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let tasks: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(tasks.as_array().unwrap().len(), 1);
        assert_eq!(tasks[0]["id"], "task-2");
    }
    let invalid = Command::new(BIN)
        .args(["watch", "--data-dir"])
        .arg(dir.0.join("data"))
        .args(["--task", "missing", "--iterations", "1"])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("任务不存在"));
}

#[test]
fn requirements_can_be_submitted_while_a_console_owns_the_session() {
    use auto_monitor_core::{agent_workflow, console_session::Session};
    let dir = Directory::new();
    let project = dir.0.join("project");
    fs::create_dir(&project).unwrap();
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "CLI 追加验收"],
        vec!["config", "user.email", "test@localhost"],
    ] {
        assert!(Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    }
    fs::write(project.join("README.md"), "initial").unwrap();
    assert!(Command::new("git")
        .arg("-C")
        .arg(&project)
        .args(["add", "."])
        .output()
        .unwrap()
        .status
        .success());
    assert!(Command::new("git")
        .arg("-C")
        .arg(&project)
        .args(["commit", "-m", "初始化命令行输入测试"])
        .output()
        .unwrap()
        .status
        .success());
    let data = dir.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let role = json!({"program":BIN,"provider":"adapter","args":["{context}","{report}"]});
    let task=session.create_task(serde_json::from_value(json!({"name":"持锁追加需求","agent":{"cwd":project,"requirement":"原始需求","worker":role,"reviewer":role}})).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let file = dir.0.join("direction.json");
    fs::write(&file, json!({"text":"控制台持锁时追加需求"}).to_string()).unwrap();
    let output = dir
        .command("directions")
        .args(["--task", id, "--file"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["status"],
        "pending"
    );
    assert!(!agent_workflow::read(&run)
        .unwrap()
        .config
        .requirement
        .contains("控制台持锁时追加需求"));
    let listener = session.control_listener(|_| {});
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !agent_workflow::read(&run)
        .unwrap()
        .config
        .requirement
        .contains("控制台持锁时追加需求")
    {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(agent_workflow::read(&run).unwrap().calls, 0);
    assert_eq!(
        session.tasks()[0].status,
        auto_monitor_core::RunStatus::Pending
    );
    drop(listener);
}

#[test]
fn archive_commands_restore_a_task_and_delete_removes_all_its_internal_data() {
    let dir = Directory::new();
    let input = dir.0.join("command.json");
    fs::write(&input,json!({"name":"可恢复归档","modules":[{"name":"版本检查","program":BIN,"cwd":dir.0,"args":["--version"]}]}).to_string()).unwrap();
    assert!(dir
        .command("create")
        .arg("--file")
        .arg(input)
        .output()
        .unwrap()
        .status
        .success());
    assert!(dir
        .command("run")
        .args(["--task", "task-1"])
        .output()
        .unwrap()
        .status
        .success());
    assert!(dir
        .command("archive")
        .args(["--task", "task-1"])
        .output()
        .unwrap()
        .status
        .success());
    let archived = dir.command("archives").output().unwrap();
    assert!(archived.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&archived.stdout).unwrap()["tasks"][0]["archive"]["action"],
        "archive"
    );
    let detail = dir
        .command("archive-detail")
        .args(["--task", "task-1"])
        .output()
        .unwrap();
    assert!(detail.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&detail.stdout).unwrap()["attempts"]["module-1"],
        1
    );
    assert!(dir
        .command("restore-task")
        .args(["--task", "task-1"])
        .output()
        .unwrap()
        .status
        .success());
    let rows = dir.command("list").output().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&rows.stdout).unwrap()[0]["status"],
        "Succeeded"
    );
    assert!(dir
        .0
        .join("data/native-logs/task-1/module-1/1.stdout")
        .is_file());
    assert!(dir
        .command("delete")
        .args(["--task", "task-1"])
        .output()
        .unwrap()
        .status
        .success());
    for relative in [
        "native-tasks/task-1.json",
        "native-archive/task-1.json",
        "native-logs/task-1",
        "native-delete",
    ] {
        assert!(!dir.0.join("data").join(relative).exists());
    }
    let archives = dir.command("archives").output().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&archives.stdout).unwrap()["total"],
        0
    );
}

#[test]
fn offline_doctor_runs_while_console_holds_the_lock_and_does_not_create_a_missing_store() {
    let dir = Directory::new();
    let missing = dir.0.join("absent-data");
    let run = |data: &std::path::Path| {
        Command::new(BIN)
            .args(["doctor", "--data-dir"])
            .arg(data)
            .output()
            .unwrap()
    };
    let result = run(&missing);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!missing.exists());
    let data = dir.0.join("data");
    let _session = auto_monitor_core::console_session::Session::open(&data, &[], vec![]).unwrap();
    let settings = data.join("agent-settings.json");
    fs::write(
        &settings,
        json!({"agents":{"codex":{"executable":BIN,"api_key":"synthetic-doctor-key"}}}).to_string(),
    )
    .unwrap();
    let before = fs::read(&settings).unwrap();
    let result = run(&data);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result["processes_started"], 0);
    assert_eq!(result["model_calls"], 0);
    assert!(!result.to_string().contains("synthetic-doctor-key"));
    assert_eq!(fs::read(settings).unwrap(), before);
}

#[test]
fn history_cli_reads_native_progress_and_previews_refs_without_executing_roles() {
    let dir = Directory::new();
    let project = dir.0.join("project");
    fs::create_dir(&project).unwrap();
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "CLI 历史验收"],
        vec!["config", "user.email", "test@localhost"],
    ] {
        assert!(Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    }
    fs::write(project.join("README.md"), "original").unwrap();
    for args in [
        vec!["add", "."],
        vec!["commit", "-m", "初始化历史命令验收项目"],
    ] {
        assert!(Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    }
    let input = dir.0.join("input.json");
    let role =
        json!({"program":BIN,"provider":"adapter","args":["--version","{context}","{report}"]});
    fs::write(&input,json!({"name":"命令行历史入口","agent":{"cwd":project,"requirement":"只创建，不执行模型","worker":role,"reviewer":role}}).to_string()).unwrap();
    let created = dir
        .command("create")
        .arg("--file")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let _console =
        auto_monitor_core::console_session::Session::open(&dir.0.join("data"), &[], vec![])
            .unwrap();
    let progress = dir
        .command("business-progress")
        .args(["--task", "task-1"])
        .output()
        .unwrap();
    assert!(progress.status.success());
    let progress: Value = serde_json::from_slice(&progress.stdout).unwrap();
    assert!(progress["assignments"].as_array().unwrap().is_empty());
    let selection = dir.0.join("history.json");
    fs::write(&selection, json!({"operation":"list"}).to_string()).unwrap();
    for mut command in [dir.command("audit-history"), {
        let mut c = Command::new(BIN);
        c.args(["history", "--data-dir"]).arg(dir.0.join("data"));
        c
    }] {
        let result = command
            .args(["--task", "task-1", "--file"])
            .arg(&selection)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let result: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(result["applied"], false);
        assert!(result["repositories"].as_array().unwrap().is_empty());
    }
    let saved =
        auto_monitor_core::agent_workflow::read(&dir.0.join("data/native-runs/task-1")).unwrap();
    assert_eq!(saved.calls, 0);
    let run = dir.0.join("data/native-runs/task-1");
    let captured = run.join("turns/000001");
    fs::create_dir_all(&captured).unwrap();
    let witness = project.join("must-not-run");
    fs::write(captured.join("context.json"), json!({"stage":"execute","repair_only":false,"report_template":{"task_id":"T1","candidate_id":saved.binding.candidate_id,"input_revision":saved.binding.input_revision}}).to_string()).unwrap();
    fs::write(captured.join("report.json"), json!({"version":1,"action":"submit","summary":"历史样本","task_id":"T1","candidate_id":saved.binding.candidate_id,"input_revision":saved.binding.input_revision,"wait_condition":"","requests":[],"evidence":[],"blockers":[],"module_ids":[],"retired_task_ids":[],"plan":[],"modules":[],"issue_resolutions":[],"execution_results":[{"check_id":"dangerous-history-command","command":format!("touch {}",witness.display()),"status":"passed","exit_code":0,"stdout":"","stderr":"","artifacts":[]}]}).to_string()).unwrap();
    let before = fs::read(run.join("workflow.json")).unwrap();
    let evaluation = Command::new(BIN).args(["history-evaluate","--data-dir"]).arg(dir.0.join("data")).args(["--task","task-1"]).output().unwrap();
    assert!(evaluation.status.success(), "{}", String::from_utf8_lossy(&evaluation.stderr));
    let evaluation: Value = serde_json::from_slice(&evaluation.stdout).unwrap();
    assert_eq!(evaluation["valid_reports"], 1);
    assert_eq!(evaluation["fresh_execution"], false);
    assert!(!witness.exists(), "历史评测不能执行保存的命令");
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
    let invalid = Command::new(BIN).args(["history-evaluate","--data-dir"]).arg(dir.0.join("data")).args(["--task","../invalid"]).output().unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("任务编号无效"));
    drop(_console);
    let release = dir.0.join("release.json");
    fs::write(&release, "{}").unwrap();
    let rejected = dir.command("deployment-request").args(["--task","task-1","--file"]).arg(release).output().unwrap();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("已完成独立验收"));
}

#[test]
fn evolution_cli_previews_without_state_and_stops_before_models_on_failed_baseline() {
    let dir = Directory::new();
    let project = dir.0.join("project");
    fs::create_dir(&project).unwrap();
    let git = |args: &[&str]| {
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
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "演进命令验收"]);
    git(&["config", "user.email", "test@localhost"]);
    fs::write(project.join("README.md"), "original").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "准备演进原分支"]);
    let role =
        json!({"provider":"adapter","program":BIN,"args":["--version","{context}","{report}"]});
    let input = dir.0.join("input.json");
    fs::write(&input,json!({"name":"演进预览","agent":{"requirement":"在独立回归之前不要执行角色","cwd":project,"auto_merge":true,"worker":role,"reviewer":role},
        "verification":{"checks":[{"id":"regression","program":BIN,"args":["unknown-check"],"timeout_seconds":10}]}}).to_string()).unwrap();
    let command = || {
        let mut command = Command::new(BIN);
        command
            .args(["evolve", "--data-dir"])
            .arg(dir.0.join("data"))
            .arg("--file")
            .arg(&input);
        command
    };
    let preview = command().arg("--plan-only").output().unwrap();
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let plan: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(plan["status"], "planned");
    assert_eq!(plan["action"], "start");
    assert_eq!(plan["source_clean"], true);
    assert!(!dir.0.join("data").exists());
    assert!(!project.join("target").exists());
    let history = dir.0.join("history");
    fs::create_dir(&history).unwrap();
    let run = history.join("old-task");
    fs::create_dir(&run).unwrap();
    let fault = run.join("state.json");
    fs::write(
        &fault,
        json!({"status":"failed","summary":"Cannot resume checkpoint: retained issue"}).to_string(),
    )
    .unwrap();
    let observed = command()
        .arg("--evidence-root")
        .arg(&history)
        .arg("--evidence-root")
        .arg(&history)
        .arg("--plan-only")
        .output()
        .unwrap();
    assert!(
        observed.status.success(),
        "{}",
        String::from_utf8_lossy(&observed.stderr)
    );
    let observed: Value = serde_json::from_slice(&observed.stdout).unwrap();
    assert_eq!(
        observed["selection"]["issue"]["kind"],
        "Cannot resume checkpoint"
    );
    assert!(!dir.0.join("data").exists());
    assert!(!command()
        .args(["--evidence-root", "relative", "--plan-only"])
        .output()
        .unwrap()
        .status
        .success());
    assert!(!dir.0.join("data").exists());
    let before = git(&["rev-parse", "HEAD"]);
    let failed = command().output().unwrap();
    assert_eq!(
        failed.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&failed.stderr)
    );
    let state: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(state["status"], "waiting");
    assert_eq!(state["calls"], 0);
    assert_eq!(state["current"]["baseline"]["passed"], false);
    assert_eq!(git(&["rev-parse", "HEAD"]), before);
    let preview = command().arg("--plan-only").output().unwrap();
    assert!(preview.status.success());
    let plan: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(plan["action"], "resume");
    assert_eq!(plan["current"]["task_id"], "task-1");
    assert_eq!(plan["calls"], 0);
    assert!(!git(&["worktree", "list", "--porcelain"]).contains("auto-monitor-shared"));
}
