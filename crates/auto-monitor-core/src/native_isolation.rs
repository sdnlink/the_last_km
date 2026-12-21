//! Filesystem boundaries for directly launched role processes.
use crate::execution::ExecutionRequest;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
use std::ffi::OsString;
use std::path::Path;
#[cfg(any(target_os = "linux", target_os = "macos", windows, test))]
use std::{collections::BTreeSet, path::PathBuf};

#[cfg(windows)]
#[path = "native_isolation_windows.rs"]
mod windows;

/// Retain this guard until the role and its report processing have finished.
#[must_use = "角色执行期间必须持有文件保护句柄"]
#[derive(Default)]
pub struct IsolationGuard {
    #[cfg(windows)]
    handles: Vec<std::fs::File>,
}
impl IsolationGuard {
    pub fn receipt(&self) -> serde_json::Value {
        #[cfg(windows)]
        {
            serde_json::json!({"mechanism":"windows_shared_handles","full_write_boundary":false,
                "protected_entries":self.handles.len(),"scope":"existing_files_and_directory_entries"})
        }
        #[cfg(not(windows))]
        {
            serde_json::json!({"mechanism":if cfg!(target_os="linux"){"bubblewrap"}else if cfg!(target_os="macos"){"seatbelt"}else{"unsupported"},
                "full_write_boundary":cfg!(any(target_os="linux",target_os="macos")),"scope":"direct_child_process"})
        }
    }
}

pub(crate) fn path_is_protected(file: &str, protected: &str) -> bool {
    let mut target = Path::new(file)
        .components()
        .filter(|part| !matches!(part, std::path::Component::CurDir));
    Path::new(protected)
        .components()
        .filter(|part| !matches!(part, std::path::Component::CurDir))
        .all(|part| {
            target.next().is_some_and(|actual| {
                #[cfg(windows)]
                {
                    windows::same_component(actual.as_os_str(), part.as_os_str())
                }
                #[cfg(not(windows))]
                {
                    actual == part
                }
            })
        })
}

/// The role can write its execution directory and shared toolchain cache.
/// Implementation turns also get their worktree, with its Git marker and
/// existing configured protected paths mounted read-only on Linux/macOS.
/// Windows retains share guards for existing entries; it has no full write boundary.
pub fn isolate_role(
    request: &mut ExecutionRequest,
    execution_root: &Path,
    cache: Option<&Path>,
    read_only: bool,
    protected_paths: &[String],
) -> Result<IsolationGuard, String> {
    isolate_role_with_codex_home(request, execution_root, cache, read_only, protected_paths, None)
}

pub(crate) fn isolate_role_with_codex_home(
    request: &mut ExecutionRequest,
    execution_root: &Path,
    cache: Option<&Path>,
    read_only: bool,
    protected_paths: &[String],
    codex_home: Option<&Path>,
) -> Result<IsolationGuard, String> {
    isolate(
        request,
        execution_root,
        cache,
        read_only,
        protected_paths,
        false,
        None,
        codex_home,
    )
}

pub(crate) fn isolate_check(
    request: &mut ExecutionRequest,
    execution_root: &Path,
    cache: Option<&Path>,
    protected_paths: &[String],
    read_only_source: bool,
) -> Result<IsolationGuard, String> {
    // Receipts and frozen scripts belong to the coordinator. Only scratch is
    // writable by a check; mounting the receipt directory writable lets a
    // candidate redirect the parent's later log writes with a symlink.
    let scratch = execution_root.join("scratch");
    std::fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;
    isolate(request, &scratch, cache, read_only_source, protected_paths, true, None, None)
}

pub(crate) fn isolate_design_role(
    request: &mut ExecutionRequest,
    execution_root: &Path,
    writable_design: Option<&Path>,
    protected_paths: &[String],
    codex_home: Option<&Path>,
) -> Result<IsolationGuard, String> {
    if !cfg!(any(target_os = "linux", target_os = "macos")) {
        return Err("界面设计需要能够限制源码写入范围的角色隔离".into());
    }
    isolate(request, execution_root, None, true, protected_paths, false, writable_design, codex_home)
}

// AM-CONTRACT CSD-03: 显式 Codex 状态目录替代默认目录，保留既有源码和 Git 隔离。
#[allow(clippy::too_many_arguments)]
fn isolate(
    request: &mut ExecutionRequest,
    execution_root: &Path,
    cache: Option<&Path>,
    read_only: bool,
    protected_paths: &[String],
    offline: bool,
    writable_design: Option<&Path>,
    codex_home: Option<&Path>,
) -> Result<IsolationGuard, String> {
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let _ = (offline, writable_design, codex_home);
    #[cfg(windows)]
    {
        let _ = (execution_root, cache);
        windows::protect(&request.cwd, read_only, protected_paths)
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let mut roots = BTreeSet::from([canonical(execution_root)?]);
        if let Some(cache) = cache {
            roots.insert(canonical(cache)?);
        }
        if !read_only {
            roots.insert(canonical(&request.cwd)?);
        }
        if let Some(design) = writable_design {
            roots.insert(canonical(design)?);
        }
        if let Some(home) = std::env::home_dir() {
            for name in [".codex", ".claude"].into_iter()
                .filter(|name| !offline && (*name != ".codex" || codex_home.is_none())) {
                let path = home.join(name);
                if path.is_dir() {
                    roots.insert(canonical(&path)?);
                }
            }
        }
        if let Some(home) = codex_home {
            roots.insert(canonical(home)?);
        }
        let mut protected = protected_roots(&request.cwd, protected_paths)?;
        if offline {
            for entry in std::fs::read_dir(execution_root).map_err(|error| error.to_string())? {
                let path = entry.map_err(|error| error.to_string())?.path();
                if path.extension().is_some_and(|extension| extension == "sh") && path.is_file() {
                    protected.insert(canonical(&path)?);
                }
            }
        }
        #[cfg(target_os = "linux")]
        linux(request, &roots, &protected, offline)?;
        #[cfg(target_os = "macos")]
        macos(request, &roots, &protected, offline)?;
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let _ = (request, execution_root, cache, read_only, protected_paths);
    #[cfg(not(windows))]
    Ok(IsolationGuard::default())
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn protected_roots(workspace: &Path, paths: &[String]) -> Result<BTreeSet<PathBuf>, String> {
    let workspace = canonical(workspace)?;
    let marker = workspace.join(".git");
    let mut protected = BTreeSet::from([marker.clone(), canonical(&marker)?]);
    for path in paths {
        let relative = Path::new(path);
        if path.is_empty()
            || path.contains('\0')
            || relative.is_absolute()
            || relative.components().any(|part| {
                matches!(
                    part,
                    std::path::Component::ParentDir | std::path::Component::Prefix(_)
                )
            })
        {
            return Err("保护范围须使用项目内的相对路径".into());
        }
        let path = workspace.join(relative);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                // Mount the resolved target: Bubblewrap cannot bind over a
                // symlink destination. Other symlinks to this target then see
                // the same read-only mount.
                protected.insert(canonical(&path)?);
                #[cfg(windows)]
                protected.insert(path);
            }
            // Absent paths remain covered by candidate diff validation. Do not
            // create placeholder files in the user's candidate or freeze its
            // entire parent directory just to make a mount target.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!("无法读取角色保护路径 {}：{error}", path.display()));
            }
        }
    }
    Ok(protected)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn canonical(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|error| format!("无法准备角色隔离路径 {}：{error}", path.display()))
}

#[cfg(target_os = "linux")]
pub(crate) fn bubblewrap() -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let system = PathBuf::from("/usr/bin/bwrap");
    let bundled = std::env::var_os("AUTO_MONITOR_PRIVATE_BWRAP").map(PathBuf::from);
    std::iter::once(system).chain(bundled).find(|path| {
        path.is_absolute()
            && path.metadata().is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
    })
}

#[cfg(target_os = "linux")]
fn linux(
    request: &mut ExecutionRequest,
    writable: &BTreeSet<PathBuf>,
    protected: &BTreeSet<PathBuf>,
    offline: bool,
) -> Result<(), String> {
    let program = bubblewrap().ok_or("原生角色隔离需要 Bubblewrap，请准备后恢复")?;
    let mut args: Vec<OsString> = [
        "--die-with-parent",
        "--unshare-pid",
        "--ro-bind",
        "/",
        "/",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    if offline {
        args.push("--unshare-net".into());
    }
    // Agent sandboxes may initialize their own mount registry at a fixed /tmp
    // path even when TMPDIR points to the turn directory. Give each role a
    // private temporary filesystem instead of exposing the host's read-only
    // /tmp. Preserve required host paths below /tmp as read-only mounts, then
    // grant only the execution/cache/worktree writes selected above.
    args.extend(["--tmpfs".into(), "/tmp".into()]);
    for root in temporary_read_roots(request, writable, protected)? {
        args.extend([
            "--ro-bind".into(),
            root.as_os_str().into(),
            root.as_os_str().into(),
        ]);
    }
    for root in writable {
        args.extend([
            "--bind".into(),
            root.as_os_str().into(),
            root.as_os_str().into(),
        ]);
    }
    for path in protected {
        args.extend([
            "--ro-bind".into(),
            path.as_os_str().into(),
            path.as_os_str().into(),
        ]);
    }
    args.extend([
        "--chdir".into(),
        request.cwd.as_os_str().into(),
        "--".into(),
        request.program.as_os_str().into(),
    ]);
    args.append(&mut request.args);
    request.program = program;
    request.args = args;
    Ok(())
}

#[cfg(target_os = "linux")]
fn temporary_read_roots(
    request: &ExecutionRequest,
    writable: &BTreeSet<PathBuf>,
    protected: &BTreeSet<PathBuf>,
) -> Result<BTreeSet<PathBuf>, String> {
    let temporary = canonical(Path::new("/tmp"))?;
    let mut roots = BTreeSet::new();
    let mut preserve = |path: &Path| {
        if let Ok(path) = path.canonicalize() {
            if let Ok(relative) = path.strip_prefix(&temporary) {
                if let Some(first) = relative.components().next() {
                    roots.insert(temporary.join(first));
                }
            }
        }
    };
    preserve(&request.cwd);
    preserve(&request.program);
    for argument in &request.args {
        preserve(Path::new(argument));
    }
    let environment = |key: &str| {
        request
            .environment
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
            .or_else(|| std::env::var_os(key))
    };
    if let Some(paths) = environment("PATH") {
        for path in std::env::split_paths(&paths) {
            preserve(&path);
        }
    }
    for path in writable.iter().chain(protected) {
        preserve(path);
    }
    // Keep host display sockets usable for browser checks without granting
    // writes to unrelated host temporary files.
    preserve(Path::new("/tmp/.X11-unix"));
    // AM-CONTRACT NCT-02: 在 Linux 私有 /tmp 中保留已登记的工具链目录。
    for key in ["XAUTHORITY", "TMPDIR", "TEMP", "TMP", "CARGO_HOME", "RUSTUP_HOME"] {
        if let Some(value) = environment(key) {
            preserve(Path::new(&value));
        }
    }
    if let Some(address) = environment("DBUS_SESSION_BUS_ADDRESS") {
        for entry in address.to_string_lossy().split(';') {
            if let Some(path) = entry.strip_prefix("unix:path=") {
                preserve(Path::new(path.split(',').next().unwrap_or(path)));
            }
        }
    }
    Ok(roots)
}

#[cfg(any(target_os = "macos", test))]
fn macos_arguments(writable: &BTreeSet<PathBuf>, protected: &BTreeSet<PathBuf>) -> Vec<OsString> {
    // Path parameters stay separate from the profile grammar, including quotes
    // and non-ASCII bytes in filenames.
    let mut definitions = Vec::new();
    let mut policy =
        String::from("(version 1)\n(allow default)\n(deny file-write* file-link (require-all\n");
    for (index, path) in writable.iter().enumerate() {
        let name = format!("WRITE_{index}");
        policy.push_str(&format!("(require-not (subpath (param \"{name}\")))\n"));
        let mut value = OsString::from(format!("{name}="));
        value.push(path);
        definitions.extend([OsString::from("-D"), value]);
    }
    for path in ["/dev/null", "/dev/tty"] {
        policy.push_str(&format!("(require-not (literal \"{path}\"))\n"));
    }
    policy.push_str("))\n");
    for (index, path) in protected.iter().enumerate() {
        let name = format!("PROTECT_{index}");
        policy.push_str(&format!(
            "(deny file-write* (subpath (param \"{name}\")))\n"
        ));
        policy.push_str(&format!("(deny file-link (subpath (param \"{name}\")))\n"));
        let mut value = OsString::from(format!("{name}="));
        value.push(path);
        definitions.extend([OsString::from("-D"), value]);
    }
    for index in 0..writable.len() {
        policy.push_str(&format!(
            "(deny file-write-unlink (literal (param \"WRITE_{index}\")))\n"
        ));
    }
    // These commands can modify a file through an already read-only descriptor.
    policy.push_str("(deny system-fcntl (fcntl-command 80 110))\n");
    let mut args = vec![OsString::from("-p"), policy.into()];
    args.extend(definitions);
    args
}

#[cfg(target_os = "macos")]
fn macos(
    request: &mut ExecutionRequest,
    writable: &BTreeSet<PathBuf>,
    protected: &BTreeSet<PathBuf>,
    offline: bool,
) -> Result<(), String> {
    let program = Path::new("/usr/bin/sandbox-exec");
    if !program.is_file() {
        return Err("macOS 角色隔离需要 /usr/bin/sandbox-exec，请准备后恢复".into());
    }
    let mut args = macos_arguments(writable, protected);
    if offline {
        args[1].push("(deny network*)\n");
    }
    args.extend([OsString::from("--"), request.program.as_os_str().into()]);
    args.append(&mut request.args);
    request.program = program.into();
    request.args = args;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_scope_matches_components_and_project_root() {
        assert!(path_is_protected("tests/case.rs", "./tests/"));
        assert!(path_is_protected("./tests/case.rs", "tests"));
        assert!(path_is_protected("src/main.rs", "."));
        assert!(path_is_protected("tests", "tests"));
        assert!(!path_is_protected("tests-extra/case.rs", "tests"));
        assert!(!path_is_protected("src/tests.rs", "tests"));
        #[cfg(windows)]
        {
            assert!(path_is_protected("Tests/case.rs", "tests"));
            assert!(!path_is_protected("straße/file.rs", "strasse"));
        }
    }

    #[test]
    fn seatbelt_paths_are_parameters_and_protected_roots_are_explicit() {
        let writable = BTreeSet::from([
            PathBuf::from("/tmp/中文 \"quoted\" (root)"),
            PathBuf::from("/tmp/cache"),
        ]);
        let protected = BTreeSet::from([PathBuf::from("/tmp/worktree/.git")]);
        let args = macos_arguments(&writable, &protected);
        let profile = args[1].to_str().unwrap();
        assert!(profile.contains("(require-not (subpath (param \"WRITE_0\")))"));
        assert!(profile.contains("(deny file-write* (subpath (param \"PROTECT_0\")))"));
        assert!(profile.contains("(deny file-write-unlink (literal (param \"WRITE_0\")))"));
        assert!(profile.contains("(deny system-fcntl (fcntl-command 80 110))"));
        assert!(!profile.contains("quoted"));
        assert_eq!(args[2], "-D");
        assert!(args.iter().any(|arg| arg == "WRITE_0=/tmp/cache"));
        assert!(args
            .iter()
            .any(|arg| arg == "WRITE_1=/tmp/中文 \"quoted\" (root)"));
    }
}
