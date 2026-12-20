use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn conveyor(directory: &Path, action: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_auto-monitor-cli"));
    command
        .args(["conveyor", action, "--state-dir"])
        .arg(directory);
    command
}

#[test]
fn historical_numbered_and_jsonl_journals_keep_their_dispatch_and_bytes() {
    let root = std::env::temp_dir().join(format!(
        "auto-monitor-conveyor-history-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    for (name, task) in [("numbered", "T-0"), ("jsonl", "REQ-1")] {
        let directory = root.join(name);
        fs::create_dir_all(&directory).unwrap();
        if name == "numbered" {
            let records: Vec<Value> =
                serde_json::from_str(include_str!("fixtures/conveyor/numbered.json")).unwrap();
            for (index, record) in records.iter().enumerate() {
                fs::write(
                    directory.join(format!("{:020}.json", index + 1)),
                    record.to_string(),
                )
                .unwrap();
            }
        } else {
            fs::write(
                directory.join("messages.jsonl"),
                include_bytes!("fixtures/conveyor/messages.jsonl"),
            )
            .unwrap();
            fs::write(directory.join(".lock"), []).unwrap();
        }
        let snapshot = || {
            let mut records: Vec<_> = fs::read_dir(&directory)
                .unwrap()
                .map(|entry| {
                    let path = entry.unwrap().path();
                    (
                        path.file_name().unwrap().to_owned(),
                        fs::read(&path).unwrap(),
                    )
                })
                .collect();
            records.sort();
            records
        };
        let original = snapshot();
        let result = conveyor(&directory, "status").output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let view: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(view["state"]["messages"], 3);
        assert_eq!(view["state"]["tasks"][0]["assignment"]["id"], "T-1");
        assert_eq!(view["ready"][0]["task_id"], task);
        assert_eq!(view["ready"][0]["stage"], "confirm_requirements");
        assert_eq!(view["read_only"], true);
        for action in ["submit", "tool-check", "watchdog"] {
            let rejected = conveyor(&directory, action)
                .arg("--file")
                .arg("unused")
                .output()
                .unwrap();
            assert_eq!(rejected.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&rejected.stderr).contains("历史日志只读"));
        }
        assert_eq!(snapshot(), original);
    }
    let missing = root.join("missing");
    assert!(conveyor(&missing, "status")
        .output()
        .unwrap()
        .status
        .success());
    assert!(!missing.exists());
    let corrupt = root.join("corrupt");
    fs::create_dir(&corrupt).unwrap();
    fs::write(corrupt.join("messages.jsonl"), "{}\n").unwrap();
    let rejected = conveyor(&corrupt, "status").output().unwrap();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("messages.jsonl:1"));
    fs::remove_dir_all(root).unwrap();
}
