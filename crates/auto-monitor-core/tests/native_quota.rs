use auto_monitor_core::native_quota::{measure, reason};
use serde_json::json;
use std::{fs, path::PathBuf};
fn temporary() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "native-quota-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&p).unwrap();
    p.canonicalize().unwrap()
}
#[test]
fn counts_unique_roots_without_following_links_or_modifying_files() {
    let root = temporary();
    let nested = root.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(root.join("one"), vec![1u8; 100]).unwrap();
    fs::write(nested.join("two"), vec![2u8; 200]).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&root, nested.join("loop")).unwrap();
    let value = measure(&[root.clone(), nested]);
    assert_eq!(value["bytes"], 300);
    assert_eq!(value["complete"], true);
    assert_eq!(fs::read(root.join("one")).unwrap(), vec![1u8; 100]);
    assert_eq!(measure(&[root.join("absent")])["bytes"], 0);
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn missing_measurements_and_exceeded_shared_totals_have_distinct_recovery_reasons() {
    let ready = json!({"history":{"bytes":1048576,"complete":true},"agent_state":{"bytes":0,"complete":false},"shared_cache":{"bytes":0,"complete":true}});
    assert!(reason(&ready, 1, 0, 0).unwrap().contains("Git 历史已达到"));
    assert!(reason(&ready, 2, 1, 0)
        .unwrap()
        .contains("无法完整统计本机会话库"));
    assert!(reason(&ready, 2, 0, 1).is_none());
    assert!(reason(&json!(null), 0, 0, 0).is_none());
    #[cfg(unix)]
    {
        let root = temporary();
        let link = root.join("link");
        std::os::unix::fs::symlink(root.join("outside"), &link).unwrap();
        assert_eq!(measure(&[link.join("nested")])["complete"], false);
        fs::remove_dir_all(root).unwrap();
    }
}
