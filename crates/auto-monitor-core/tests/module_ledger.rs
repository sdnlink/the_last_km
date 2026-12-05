use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use auto_monitor_core::module_ledger::{add_definitions, load_definitions};
use serde_json::{json, Value};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        loop {
            let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("module-ledger-{}-{sequence}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create {}: {error}", path.display()),
            }
        }
    }

    fn ledger(&self) -> PathBuf {
        self.0.join("modules.json")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const ORIGINAL: &str = r#"[
    {"id":"M1","title":"原模块","acceptance":["快照可重载"],"files":["src/**"],
     "status":"accepted","evidence":["raw.log"],"round":4,"tree":"saved-tree"}
]"#;

fn definition(id: &str) -> Value {
    json!({"id": id, "title": id, "acceptance": ["独立检查"]})
}

fn reject(path: &Path, proposal: Value, diagnostic: &str) {
    let before = fs::read(path).unwrap();
    let error = add_definitions(path, &proposal).unwrap_err();
    assert!(error.to_string().contains(diagnostic), "{error}");
    assert_eq!(fs::read(path).unwrap(), before);
    assert_eq!(
        load_definitions(path).unwrap(),
        serde_json::from_slice::<Vec<Value>>(&before).unwrap()
    );
}

#[test]
fn rejects_entire_batch_and_reloads_complete_legal_batch() {
    let fixture = Fixture::new();
    let path = fixture.ledger();
    fs::write(&path, ORIGINAL).unwrap();
    let mut changed = json!({"id":"M1","title":"原模块","acceptance":["快照可重载"]});
    let mut m2 = definition("M2");
    m2["depends_on"] = json!(["M1"]);
    let mut m3 = definition("M3");
    m3["acceptance"] = json!([]);
    reject(&path, json!([m2, m3]), "module M3 has invalid acceptance");

    for (field, new) in [
        ("files", json!(["src/changed.rs"])),
        ("acceptance", json!(["更弱的检查"])),
        ("title", json!("新标题")),
        ("depends_on", json!(["M2"])),
        ("checks", json!(["other-check"])),
    ] {
        let mut conflict = changed.clone();
        conflict[field] = new;
        reject(
            &path,
            json!([m2, conflict]),
            &format!("module M1 definition cannot change ({field})"),
        );
    }
    reject(&path, json!([m2, m2]), "duplicate module ID M2");

    let original = serde_json::from_str::<Vec<Value>>(ORIGINAL).unwrap();
    let mut expected = original;
    expected.extend([
        json!({"id":"M3","title":"M3","acceptance":["独立检查"],"depends_on":["M2"],
               "status":"pending","round":0,"evidence":[]}),
        json!({"id":"M2","title":"M2","acceptance":["独立检查"],"depends_on":["M1"],
               "status":"pending","round":0,"evidence":[]}),
    ]);
    m3 = definition("M3");
    m3["depends_on"] = json!(["M2"]);
    // Explicit empty defaults and omitted optional fields are both compatible.
    changed["checks"] = json!([]);
    assert_eq!(
        add_definitions(&path, &json!([m3, changed, m2])).unwrap(),
        expected
    );
    let committed = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Vec<Value>>(&committed).unwrap(),
        expected
    );
    assert_eq!(load_definitions(&path).unwrap(), expected);
    assert_eq!(add_definitions(&path, &json!([m2, m3])).unwrap(), expected);
    assert_eq!(fs::read(&path).unwrap(), committed);
}

#[test]
fn rejects_invalid_dependencies_paths_and_aggregate_limits() {
    let fixture = Fixture::new();
    let path = fixture.ledger();
    fs::write(&path, ORIGINAL).unwrap();
    let mut first = definition("M2");
    let mut second = definition("M3");
    first["depends_on"] = json!(["M3"]);
    reject(&path, json!([first]), "unknown module dependency M3");
    second["depends_on"] = json!(["M2"]);
    reject(&path, json!([first, second]), "cycle at M2");
    first["depends_on"] = json!(["M2"]);
    reject(&path, json!([first]), "cannot depend on itself");

    for pattern in ["../outside", "src/../outside", "C:\\outside", "/outside"] {
        let mut out_of_scope = definition("M2");
        out_of_scope["files"] = json!([pattern]);
        reject(&path, json!([out_of_scope]), "project-relative patterns");
    }

    let too_many = (2..=201).map(|n| definition(&format!("M{n}"))).collect();
    reject(&path, Value::Array(too_many), "cannot exceed 200 entries");

    first["depends_on"] = json!([]);
    first["acceptance"] = json!(vec!["界".repeat(2000); 22]);
    reject(&path, json!([first]), "cannot exceed 128 KiB");
}

#[test]
fn counts_omitted_optional_fields_of_saved_definitions_in_merge_limit() {
    let fixture = Fixture::new();
    let path = fixture.ledger();
    let m1 = json!({"id":"M1","title":"M1","acceptance":["a"]});
    add_definitions(&path, &json!([m1])).unwrap();
    let before = fs::read(&path).unwrap();
    let expected = json!([{
        "id":"M1","title":"M1","acceptance":["a"],
        "status":"pending","evidence":[],"round":0
    }]);
    assert_eq!(serde_json::from_slice::<Value>(&before).unwrap(), expected);

    let mut acceptance = vec!["界".repeat(2000); 21];
    acceptance.push("界".repeat(1627));
    let m2 = json!({"id":"M2","title":"M2","acceptance":acceptance});
    let error = add_definitions(&path, &json!([m2]))
        .expect_err("saved optional fields must count toward the merge limit");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(
        error.to_string().contains("cannot exceed 128 KiB"),
        "{error}"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(
        load_definitions(&path).unwrap(),
        expected.as_array().unwrap().as_slice()
    );

    // Both definitions fit when submitted as new entries in the same batch.
    let fresh_path = fixture.0.join("fresh.json");
    let committed = add_definitions(&fresh_path, &json!([m1, m2])).unwrap();
    assert_eq!(committed.len(), 2);
    assert_eq!(load_definitions(&fresh_path).unwrap(), committed);
}

#[test]
fn first_write_and_concurrent_appends_keep_both_batches() {
    let fixture = Fixture::new();
    let path = fixture.ledger();
    assert!(load_definitions(&path).unwrap().is_empty());
    let gate = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for id in ["M1", "M2"] {
            let path = &path;
            let gate = &gate;
            scope.spawn(move || {
                gate.wait();
                add_definitions(path, &json!([definition(id)])).unwrap();
            });
        }
    });
    let mut persisted = load_definitions(&path).unwrap();
    persisted.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    assert_eq!(
        persisted,
        json!([
            {"id":"M1","title":"M1","acceptance":["独立检查"],"status":"pending","round":0,"evidence":[]},
            {"id":"M2","title":"M2","acceptance":["独立检查"],"status":"pending","round":0,"evidence":[]}
        ]).as_array().unwrap().as_slice()
    );
}

#[test]
fn corrupt_saved_ledger_is_preserved() {
    let fixture = Fixture::new();
    let path = fixture.ledger();
    let truncated = b"[{";
    fs::write(&path, truncated).unwrap();
    assert_eq!(
        load_definitions(&path).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert_eq!(
        add_definitions(&path, &json!([definition("M2")]))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(path).unwrap(), truncated);
}
