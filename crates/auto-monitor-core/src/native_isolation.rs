//! Filesystem boundaries for directly launched role processes.
use crate::execution::ExecutionRequest;
use std::path::Path;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
use std::{collections::BTreeSet, ffi::OsString, path::PathBuf};

pub(crate) fn path_is_protected(file: &str, protected: &str) -> bool {
    let mut target = Path::new(file)
        .components()
        .filter(|part| !matches!(part, std::path::Component::CurDir));
    Path::new(protected)
        .components()
        .filter(|part| !matches!(part, std::path::Component::CurDir))
        .all(|part| target.next() == Some(part))
}

/// The role can write its execution directory and shared toolchain cache.
/// Implementation turns also get their worktree, with its Git marker and
/// existing configured protected paths mounted read-only.
pub fn isolate_role(
    request: &mut ExecutionRequest,
    execution_root: &Path,
    cache: Option<&Path>,
    read_only: bool,
    protected_paths: &[String],
) -> Result<(), String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let mut roots = BTreeSet::from([canonical(execution_root)?]);
        if let Some(cache) = cache {
            roots.insert(canonical(cache)?);
        }
        if !read_only {
            roots.insert(canonical(&request.cwd)?);
        }
        if let Some(home) = std::env::home_dir() {
            for name in [".codex", ".claude"] {
                let path = home.join(name);
                if path.is_dir() {
                    roots.insert(canonical(&path)?);
                }
            }
        }
        let protected = protected_roots(&request.cwd, protected_paths)?;
        #[cfg(target_os = "linux")]
        linux(request, &roots, &protected)?;
        #[cfg(target_os = "macos")]
        macos(request, &roots, &protected)?;
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let _ = (request, execution_root, cache, read_only, protected_paths);
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn protected_roots(workspace: &Path, paths: &[String]) -> Result<BTreeSet<PathBuf>, String> {
    let workspace = canonical(workspace)?;
    let marker = workspace.join(".git");
    let mut protected = BTreeSet::from([marker.clone(), canonical(&marker)?]);
    for path in paths {
        let relative = Path::new(path);
        if path.is_empty()
            || path.contains('\0')
            || relative.is_absolute()
            || relative
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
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

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn canonical(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|error| format!("无法准备角色隔离路径 {}：{error}", path.display()))
}

#[cfg(target_os = "linux")]
fn linux(
    request: &mut ExecutionRequest,
    writable: &BTreeSet<PathBuf>,
    protected: &BTreeSet<PathBuf>,
) -> Result<(), String> {
    let program = Path::new("/usr/bin/bwrap");
    if !program.is_file() {
        return Err("原生角色隔离需要 Bubblewrap；请准备后恢复".into());
    }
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
    request.program = program.into();
    request.args = args;
    Ok(())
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
) -> Result<(), String> {
    let program = Path::new("/usr/bin/sandbox-exec");
    if !program.is_file() {
        return Err("macOS 角色隔离需要 /usr/bin/sandbox-exec，请准备后恢复".into());
    }
    let mut args = macos_arguments(writable, protected);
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
