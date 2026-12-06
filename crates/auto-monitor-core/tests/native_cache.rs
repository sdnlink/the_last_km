use auto_monitor_core::native_cache::{lease, prune};
use std::fs;
#[test]
fn cache_cleanup_respects_active_leases_preview_and_unregistered_directories() {
    let root = std::env::temp_dir().join(format!("native-cache-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let parent = root.join("target/auto-monitor-shared");
    let first = parent.join("aaaaaaaaaaaaaaaaaaaaaaaa");
    let second = parent.join("bbbbbbbbbbbbbbbbbbbbbbbb");
    fs::create_dir_all(&first).unwrap();
    let active = lease(&first).unwrap();
    fs::write(first.join("binary"), b"keep active").unwrap();
    fs::create_dir_all(&second).unwrap();
    drop(lease(&second).unwrap());
    fs::write(second.join("binary"), b"remove idle").unwrap();
    let unknown = parent.join("cccccccccccccccccccccccc");
    fs::create_dir_all(&unknown).unwrap();
    fs::write(unknown.join("user.txt"), "unregistered").unwrap();
    let preview = prune(&root, 0, true).unwrap();
    assert_eq!(preview["candidates"].as_array().unwrap().len(), 1);
    assert!(second.exists());
    let result = prune(&root, 0, false).unwrap();
    assert_eq!(result["removed_bytes"], 11);
    assert!(!second.exists());
    assert!(first.exists());
    assert!(unknown.exists());
    drop(active);
    prune(&root, 0, false).unwrap();
    assert!(!first.exists());
    assert!(unknown.exists());
    fs::remove_dir_all(root).unwrap();
}
