use auto_monitor_core::{console_session::Session, native_resources};
use std::{
    fs,
    process::{Child, Command},
    time::{Duration, Instant},
};
struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
#[ignore = "real CPU child for process-tree sampling"]
fn resource_child() {
    let start = Instant::now();
    let mut n = 1u64;
    while start.elapsed() < Duration::from_secs(30) {
        n = std::hint::black_box(n.wrapping_mul(7).wrapping_add(11));
    }
    std::hint::black_box(n);
}
#[test]
fn actual_process_tree_cpu_disk_and_bounded_storage_are_observed() {
    let directory = std::env::temp_dir().join(format!(
        "native-resource-observation-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let directory = directory.canonicalize().unwrap();
    let _session = Session::open(&directory, &[], vec![]).unwrap();
    fs::write(directory.join("content"), [1u8; 1024]).unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "resource_child", "--quiet"])
        .spawn()
        .unwrap();
    let child = ChildGuard(child);
    let before = native_resources::snapshot(&directory).unwrap();
    assert_eq!(before["pid"], std::process::id());
    assert!(before["disk"]["total_bytes"].as_u64().unwrap() > 0);
    assert!(before["disk"]["available_bytes"].as_u64().unwrap() > 0);
    assert!(before["system_memory"]["MemTotal"].as_u64().unwrap() > 0);
    assert_eq!(before["data_storage"]["complete"], true);
    assert!(before["data_bytes"].as_u64().unwrap() >= 1024);
    assert!(before["processes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["pid"] == child.0.id() && p["parent_pid"] == std::process::id()));
    std::thread::sleep(Duration::from_millis(2150));
    let after = native_resources::snapshot(&directory).unwrap();
    assert!(after["system_cpu_percent"].as_f64().is_some());
    assert!(after["processes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["pid"] == child.0.id() && p["cpu_percent"].as_f64().is_some_and(|p| p > 0.0)));
    assert!(after["tree_rss_bytes"].as_u64().unwrap() > 0);
    assert_eq!(after["external_daemons_included"], false);
    drop(child);
    drop(_session);
    fs::remove_dir_all(directory).unwrap();
}
#[cfg(unix)]
#[test]
fn data_observation_does_not_follow_a_symlink_to_another_directory() {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("native-resource-links-{}", std::process::id()));
    fs::create_dir_all(root.join("data")).unwrap();
    fs::create_dir_all(root.join("external")).unwrap();
    fs::write(root.join("external/large"), [1u8; 4096]).unwrap();
    symlink(root.join("external"), root.join("data/link")).unwrap();
    let data: std::path::PathBuf = root.join("data");
    let result = native_resources::snapshot(&data).unwrap();
    assert_eq!(result["data_bytes"], 0);
    assert_eq!(result["data_storage"]["skipped_symlinks"], 1);
    fs::remove_dir_all(root).unwrap();
}
