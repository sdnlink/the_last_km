use auto_monitor_core::project_checks::{preflight, scan, select, ScanRequest, Selection};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Project(PathBuf);
impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "native-checks-{}-{} with spaces",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn put(&self, name: &str, bytes: impl AsRef<[u8]>) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    fn request(&self) -> ScanRequest {
        ScanRequest {
            cwd: self.0.clone(),
            task_type: "code".into(),
            python: String::new(),
        }
    }
    fn selection(&self, ids: &[&str]) -> Selection {
        let found = scan(&self.request()).unwrap();
        Selection {
            signature: found.signature,
            selected_ids: ids.iter().map(|id| (*id).into()).collect(),
            python: found.python,
            task_type: found.task_type,
        }
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn discovery_reads_multiple_ecosystems_and_ci_without_running_project_code() {
    let project = Project::new();
    project.put(
        "tests/test_api.py",
        "import unittest\nraise RuntimeError('must not import')",
    );
    project.put("tests/api.test.mjs", "throw new Error('must not execute')");
    project.put("pytest.ini", "[pytest]");
    project.put(
        "package.json",
        json!({"scripts":{"test":"touch executed","pretest":"touch hook","build":"false"}})
            .to_string(),
    );
    project.put("Cargo.toml", "[package]\nname='test'\n");
    project.put("build.rs", "panic!(\"never execute\");");
    project.put("go.mod", "module test");
    project.put("Native App/Package.swift", "// swift-tools-version: 5.10");
    project.put(
        "scripts/check_docs.py",
        "raise RuntimeError('must not execute')",
    );
    project.put(
        ".github/workflows/test.yml",
        "steps:\n- run: touch workflow-executed",
    );
    let found = scan(&project.request()).unwrap();
    for id in [
        "python-unittest",
        "python-pytest",
        "node-test",
        "npm-test",
        "npm-build",
        "cargo-test",
        "go-test",
        "swift-test-1",
        "check_docs.py",
    ] {
        assert!(
            found.checks.iter().any(|check| check.id == id),
            "missing {id}"
        );
    }
    let swift = found
        .checks
        .iter()
        .find(|check| check.id == "swift-test-1")
        .unwrap();
    assert_eq!(
        swift.argv,
        vec!["swift", "test", "--package-path", "Native App"]
    );
    assert_eq!(found.ci_sources, vec![".github/workflows/test.yml"]);
    assert!(!found.executed);
    assert!(!project.0.join("executed").exists());
    assert!(!project.0.join("hook").exists());
    assert!(!project.0.join("workflow-executed").exists());
    assert!(!project.0.join("target").exists());
}

#[test]
fn empty_or_invalid_package_projects_do_not_get_fake_test_entries() {
    let project = Project::new();
    assert!(scan(&project.request()).unwrap().checks.is_empty());
    project.put("package.json", "[]");
    let found = scan(&project.request()).unwrap();
    assert!(found.checks.is_empty());
    assert!(!found.warnings.is_empty());
    project.put("test_oversized.py", vec![b' '; 512 * 1024 + 1]);
    assert!(scan(&project.request()).unwrap().checks.is_empty());
}

#[test]
fn changed_added_and_deleted_sources_invalidate_selection_and_fake_ids_are_rejected() {
    let project = Project::new();
    project.put("tests/api.test.mjs", b"//\xff");
    let initial = project.selection(&["node-test"]);
    project.put("tests/api.test.mjs", b"//\xfe");
    assert!(select(&project.request(), &initial)
        .unwrap_err()
        .contains("重新扫描"));
    let before_add = project.selection(&["node-test"]);
    project.put("tests/new.test.mjs", "");
    assert!(select(&project.request(), &before_add).is_err());
    let before_delete = project.selection(&["node-test"]);
    fs::remove_file(project.0.join("tests/new.test.mjs")).unwrap();
    assert!(select(&project.request(), &before_delete).is_err());
    let mut fake = project.selection(&["fake"]);
    assert!(select(&project.request(), &fake).is_err());
    fake.selected_ids = vec!["node-test".into(), "node-test".into()];
    assert!(select(&project.request(), &fake).is_err());
}

#[test]
fn traversal_skips_dependencies_hidden_and_deep_directories_and_caps_each_runner() {
    let project = Project::new();
    for name in [
        "node_modules/test.mjs",
        ".hidden/test.mjs",
        "target/test.mjs",
        "a/b/c/d/e/test.mjs",
    ] {
        project.put(name, "");
    }
    assert!(scan(&project.request()).unwrap().checks.is_empty());
    for index in 0..85 {
        project.put(&format!("tests/test_{index:03}.mjs"), "");
    }
    let found = scan(&project.request()).unwrap();
    assert!(found.truncated);
    assert_eq!(
        found
            .checks
            .iter()
            .find(|check| check.id == "node-test")
            .unwrap()
            .sources
            .len(),
        80
    );
}

#[cfg(unix)]
#[test]
fn symlinked_files_and_external_directories_are_not_scanned() {
    use std::os::unix::fs::symlink;
    let project = Project::new();
    let external = Project::new();
    external.put("test_secret.mjs", "throw new Error('external')");
    symlink(
        external.0.join("test_secret.mjs"),
        project.0.join("test_link.mjs"),
    )
    .unwrap();
    symlink(&external.0, project.0.join("linked")).unwrap();
    symlink(
        external.0.join("test_secret.mjs"),
        project.0.join("package.json"),
    )
    .unwrap();
    assert!(scan(&project.request()).unwrap().checks.is_empty());
}

#[test]
fn preflight_reports_missing_dependencies_without_running_tests_or_installing_anything() {
    let project = Project::new();
    project.put(
        "package.json",
        json!({"scripts":{"test":"touch executed"},"devDependencies":{"vitest":"1"}}).to_string(),
    );
    let result = preflight(&project.request(), &project.selection(&["npm-test"])).unwrap();
    assert_eq!(result["ready"], false);
    assert_eq!(result["executed"], false);
    assert!(result["checks"][0]["errors"]
        .to_string()
        .contains("node_modules"));
    assert!(!project.0.join("executed").exists());
    assert!(!project.0.join("node_modules").exists());
    project.put("tests/test_api.py", "import unittest");
    let mut request = project.request();
    request.python = project.0.join("absent-python").to_string_lossy().into();
    let found = scan(&request).unwrap();
    let selection = Selection {
        signature: found.signature,
        selected_ids: vec!["python-unittest".into()],
        python: found.python,
        task_type: found.task_type,
    };
    let result = preflight(&request, &selection).unwrap();
    assert_eq!(result["ready"], false);
    assert!(result["checks"][0]["errors"]
        .to_string()
        .contains("找不到可执行程序"));
}

#[test]
fn python_probe_uses_isolated_lookup_and_never_imports_the_project() {
    let project = Project::new();
    project.put(
        "tests/test_api.py",
        "import unittest\nraise RuntimeError('never import')",
    );
    project.put("sitecustomize.py", "raise RuntimeError('must not load')");
    project.put("pytest.py", "raise RuntimeError('must not import')");
    let result = preflight(&project.request(), &project.selection(&["python-unittest"])).unwrap();
    assert_eq!(result["executed"], false);
    assert!(!project.0.join("__pycache__").exists());
}
