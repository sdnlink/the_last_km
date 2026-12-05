use auto_monitor_core::native_guardian::supervise;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn root() -> Fixture {
    let path = std::env::temp_dir().join(format!(
        "native-guard-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).unwrap();
    Fixture(path)
}
#[test]
#[ignore = "native guardian subprocess fixture"]
fn guard_child() {
    let args: Vec<_> = std::env::args().collect();
    let counter = PathBuf::from(args.last().unwrap());
    let count = fs::read_to_string(&counter)
        .unwrap_or_else(|_| "0".into())
        .parse::<u32>()
        .unwrap();
    fs::write(counter, (count + 1).to_string()).unwrap();
    if args.iter().any(|v| v == "crash") {
        #[cfg(unix)]
        {
            unsafe extern "C" {
                fn kill(pid: i32, signal: i32) -> i32;
                fn getpid() -> i32;
            }
            unsafe {
                kill(getpid(), 9);
            }
        }
    }
    std::process::exit(7);
}
fn arguments(fixture: &Fixture, mode: &str) -> Vec<String> {
    vec![
        "--ignored".into(),
        "--exact".into(),
        "guard_child".into(),
        "--nocapture".into(),
        "--quiet".into(),
        "--".into(),
        mode.into(),
        fixture.0.join("calls").to_string_lossy().into(),
    ]
}
#[test]
fn a_normal_error_exit_does_not_restart_or_erase_recovery_state() {
    let fixture = root();
    let args = arguments(&fixture, "normal");
    assert_eq!(
        supervise(
            &fixture.0.join("guard"),
            &std::env::current_exe().unwrap(),
            &args,
            3
        )
        .unwrap(),
        7
    );
    assert_eq!(fs::read_to_string(fixture.0.join("calls")).unwrap(), "1");
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.0.join("guard/guardian.json")).unwrap()).unwrap();
    assert_eq!(state["status"], "action_required");
    assert_eq!(state["restarts"], 0);
}
#[test]
#[cfg(unix)]
fn abnormal_restarts_are_bounded_and_cumulative() {
    let fixture = root();
    let args = arguments(&fixture, "crash");
    let exe = std::env::current_exe().unwrap();
    assert!(supervise(&fixture.0.join("guard"), &exe, &args, 1).is_err());
    assert_eq!(fs::read_to_string(fixture.0.join("calls")).unwrap(), "2");
    assert_eq!(fs::read_to_string(fixture.0.join("calls")).unwrap(), "2");
    // Explicitly invoking the same guard must not reset its accumulated counter.
    assert!(supervise(&fixture.0.join("guard"), &exe, &args, 1).is_err());
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.0.join("guard/guardian.json")).unwrap()).unwrap();
    assert_eq!(state["restarts"], 1);
}
