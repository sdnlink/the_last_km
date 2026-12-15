//! Real controlled CLI processes: no external login, installation or paid model calls.
use auto_monitor_core::{
    console_session::Session,
    providers::{editable_profile, save_settings},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    thread,
    time::{Duration, Instant},
};
struct Fixture {
    root: PathBuf,
    session: Session,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "codex-auth-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let source = root.join("peer.rs");
        fs::write(&source,r###"
use std::{env,fs,io::{self,Read,Write},thread,time::Duration};
fn main(){
 let cwd=env::current_dir().unwrap();let root=cwd.parent().unwrap();
 let args:Vec<_>=env::args().skip(1).collect();let mode=fs::read_to_string(root.join("mode")).unwrap();
 fs::write(root.join("argv"),args.join("\n")).unwrap();
 if args==["login","status"] { eprintln!("Logged in using API key sk-secret-must-never-appear");if mode=="missing" {std::process::exit(1)}if mode=="silent"{thread::sleep(Duration::from_secs(30))}return }
 if args==["logout"] {if mode=="fail"{std::process::exit(1)}return}
 if args==["login","--device-auth"] {
  print!("Open https://auth.openai.com/codex/device and enter ABCD-1234\nBearer synthetic-bearer\nsynthetic-");io::stdout().flush().unwrap();thread::sleep(Duration::from_millis(50));
  println!("codex-key");io::stdout().flush().unwrap();
  if mode=="overflow"{print!("{}","x".repeat(70000));return}
  if mode=="fail"{std::process::exit(1)}
  while !root.join("finish").is_file(){thread::sleep(Duration::from_millis(10));}return
 }
 assert_eq!(args[0],"exec");assert!(args.windows(2).any(|w|w==["--sandbox","read-only"]));assert!(args.iter().any(|a|a=="--ephemeral"));assert!(args.iter().any(|a|a=="approval_policy=\"never\""));
 assert!(!args.join(" ").contains("synthetic-codex-key"));
 if mode=="api" {
  assert_eq!(env::var("OPENAI_API_KEY").unwrap(),"synthetic-codex-key");assert_eq!(env::var("OPENAI_BASE_URL").unwrap(),"https://gateway.example/v1");
  for value in ["model_provider=\"auto_monitor\"","model_providers.auto_monitor.wire_api=\"responses\"","model_providers.auto_monitor.requires_openai_auth=false","model_providers.auto_monitor.env_key=\"OPENAI_API_KEY\""] {assert!(args.iter().any(|a|a==value),"{value}");}
  assert!(args.windows(2).any(|w|w==["-m","saved-model"]));
 }
 let mut input=String::new();io::stdin().read_to_string(&mut input).unwrap();assert!(input.contains("Do not use tools"));
 if mode=="503"{println!(r#"{{"type":"error","message":"Reconnecting... 1/5 unexpected status 503 Service Unavailable"}}"#);println!(r#"{{"type":"turn.failed","error":{{"message":"HTTP 503 Service Unavailable final attempt synthetic-codex-key"}}}}"#);std::process::exit(1)}
 if mode=="fail"{eprintln!("synthetic-codex-key");std::process::exit(1)}
 if mode=="silent"{thread::sleep(Duration::from_secs(30));}
 if mode=="empty"{return}
 println!(r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"OK"}}}}"#);
 println!(r#"{{"type":"turn.completed","usage":{{"input_tokens":1}}}}"#);
}
"###).unwrap();
        let program = root.join(format!("codex-peer{}", std::env::consts::EXE_SUFFIX));
        let built = Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&program)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        fs::write(
            root.join("agent-settings.json"),
            json!({"agents":{"codex":{"executable":program,"api_key":"synthetic-codex-key"}}})
                .to_string(),
        )
        .unwrap();
        fs::write(root.join("mode"), "login").unwrap();
        Self {
            session: Session::open(&root, &[], vec![]).unwrap(),
            root,
        }
    }
    fn call(&self, action: &str) -> Result<Value, String> {
        self.session.service_operation(action,json!({"provider":"codex","revision":editable_profile(self.root.join("agent-settings.json"),"codex").unwrap()["revision"]}))
    }
    fn mode(&self, mode: &str) {
        fs::write(self.root.join("mode"), mode).unwrap();
    }
    fn job(&self) -> Value {
        self.call("agents-auth-job").unwrap()["job"].clone()
    }
    fn wait(&self) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let job = self.job();
            if job["status"] != "running" {
                return job;
            }
            assert!(Instant::now() < until, "{job}");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.session.shutdown().unwrap();
        let _ = fs::remove_dir_all(&self.root);
    }
}
#[test]
fn codex_login_status_cancel_logout_and_recovery_use_bounded_real_children() {
    let f = Fixture::new();
    assert!(f.job().is_null());
    let original = fs::read(f.root.join("agent-settings.json")).unwrap();
    let status = f.call("agents-auth-status").unwrap();
    assert_eq!(status["credentials_present"], true);
    assert!(!status.to_string().contains("sk-secret"));
    f.mode("missing");
    assert_eq!(
        f.call("agents-auth-status").unwrap()["credentials_present"],
        false
    );
    f.mode("login");
    assert_eq!(f.call("agents-login").unwrap()["status"], "running");
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let j = f.job();
        if j["output"].as_str().unwrap().contains("ABCD-1234") {
            assert!(!j.to_string().contains("synthetic-bearer"));
            assert!(!j.to_string().contains("synthetic-"));
            break;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    assert!(f.call("agents-logout").unwrap_err().contains("正在进行"));
    f.call("agents-auth-cancel").unwrap();
    assert_eq!(f.wait()["status"], "interrupted");
    assert_eq!(f.job()["output"], "");
    f.call("agents-login").unwrap();
    fs::write(f.root.join("finish"), "").unwrap();
    assert_eq!(f.wait()["status"], "succeeded");
    f.call("agents-logout").unwrap();
    assert_eq!(f.wait()["status"], "succeeded");
    f.mode("fail");
    f.call("agents-logout").unwrap();
    assert_eq!(f.wait()["status"], "failed");
    f.mode("overflow");
    f.call("agents-login").unwrap();
    assert_eq!(f.wait()["status"], "interrupted");
    f.mode("silent");
    assert!(f.call("agents-auth-status").unwrap_err().contains("超时"));
    assert_eq!(
        fs::read(f.root.join("agent-settings.json")).unwrap(),
        original
    );
    assert!(f
        .session
        .service_operation("agents-login", json!({"provider":"claude"}))
        .is_err());
    assert!(f
        .session
        .service_operation(
            "agents-login",
            json!({"provider":"codex","revision":"stale"})
        )
        .unwrap_err()
        .contains("配置已变化"));
    f.session.shutdown().unwrap();
    assert!(f.call("agents-login").unwrap_err().contains("正在退出"));
}
#[test]
fn api_key_connection_requires_a_completed_model_response_and_never_changes_login() {
    let f = Fixture::new();
    save_settings(f.root.join("agent-settings.json"),&json!({"agents":[{"id":"codex","auth_mode":"api_key","endpoint":"https://gateway.example/v1","model":"saved-model"}]})).unwrap();
    let original = fs::read(f.root.join("agent-settings.json")).unwrap();
    f.mode("api");
    assert!(f.call("agents-login").unwrap_err().contains("使用已有登录"));
    f.call("agents-test").unwrap();
    assert_eq!(f.wait()["status"], "succeeded");
    f.mode("503");f.call("agents-test").unwrap();let job=f.wait();assert!(job["message"].as_str().unwrap().contains("HTTP 503"));assert!(job["output"].as_str().unwrap().contains("final attempt"));assert!(!job.to_string().contains("Reconnecting"));assert!(!job.to_string().contains("synthetic-codex-key"));
    for mode in ["fail", "empty"] {
        f.mode(mode);
        f.call("agents-test").unwrap();
        let j = f.wait();
        assert_eq!(j["status"], "failed");
        assert!(!j.to_string().contains("synthetic-codex-key"));
    }
    f.mode("silent");
    f.call("agents-test").unwrap();
    f.session.shutdown().unwrap();
    assert_eq!(f.wait()["status"], "interrupted");
    assert_eq!(
        fs::read(f.root.join("agent-settings.json")).unwrap(),
        original
    );
}
#[test]
fn missing_or_unstartable_cli_and_unknown_actions_fail_without_changing_configuration() {
    let f = Fixture::new();
    let manager = std::sync::Arc::new(auto_monitor_core::codex_auth::Manager::default());
    let payload = json!({"provider":"codex","revision":editable_profile(f.root.join("agent-settings.json"),"codex").unwrap()["revision"]});
    assert!(manager
        .operate(&f.root, "unknown", &payload, None)
        .unwrap_err()
        .contains("未知"));
    let invalid = f
        .root
        .join(format!("unstartable{}", std::env::consts::EXE_SUFFIX));
    fs::write(&invalid, b"#!/auto-monitor-test-missing-interpreter\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&invalid, fs::Permissions::from_mode(0o700)).unwrap();
    }
    save_settings(
        f.root.join("agent-settings.json"),
        &json!({"agents":[{"id":"codex","executable":invalid}]}),
    )
    .unwrap();
    assert!(f.call("agents-auth-status").is_err());
    f.call("agents-login").unwrap();
    assert_eq!(f.wait()["status"], "failed");
    save_settings(
        f.root.join("agent-settings.json"),
        &json!({"agents":[{"id":"codex","executable":f.root.join("missing-cli")}]}),
    )
    .unwrap();
    assert!(f.call("agents-login").unwrap_err().contains("未找到"));
}
#[cfg(target_os = "linux")]
#[test]
fn failed_background_thread_creation_preserves_the_retryable_state() {
    let f = Fixture::new();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "thread_creation_failure_child",
            "--nocapture",
            "--",
        ])
        .arg(&f.root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
#[cfg(target_os = "linux")]
#[test]
#[ignore = "isolated resource limit child invoked by the background thread regression"]
fn thread_creation_failure_child() {
    let root = PathBuf::from(std::env::args_os().last().unwrap());
    let manager = std::sync::Arc::new(auto_monitor_core::codex_auth::Manager::default());
    let payload = json!({"provider":"codex","revision":editable_profile(root.join("agent-settings.json"),"codex").unwrap()["revision"]});
    // This limit affects only the isolated child, never the test runner or host user.
    let limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NPROC, &limit) }, 0);
    assert!(manager
        .operate(&root, "agents-login", &payload, None)
        .unwrap_err()
        .contains("后台操作"));
    assert!(!manager.active());
    assert!(manager
        .operate(&root, "agents-auth-job", &json!({"provider":"codex"}), None)
        .unwrap()["job"]
        .is_null());
}

#[test]
fn custom_gateway_requires_a_saved_model_before_test() {
    let f = Fixture::new();
    save_settings(f.root.join("agent-settings.json"),&json!({"agents":[{"id":"codex","auth_mode":"api_key","endpoint":"https://gateway.example/v1"}]})).unwrap();
    assert!(f
        .call("agents-test")
        .unwrap_err()
        .contains("选择模型并保存"));
    assert!(f.job().is_null());
}
