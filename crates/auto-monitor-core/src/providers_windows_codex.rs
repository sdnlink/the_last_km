//! Locate the Store application's CLI without launching its desktop UI or changing package ACLs.
use super::is_executable;
#[cfg(windows)]
use super::DiscoveryOptions;
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

fn component(path: &Path, name: &str) -> bool {
    path.file_name()
        .is_some_and(|part| part.to_string_lossy().eq_ignore_ascii_case(name))
}
fn app_alias(path: &Path) -> bool {
    path.parent().is_some_and(|parent| {
        component(parent, "WindowsApps")
            && parent.parent().is_some_and(|p| component(p, "Microsoft"))
    })
}
fn packaged(path: &Path) -> bool {
    path.ancestors().any(|parent| {
        parent.file_name().is_some_and(|name| {
            name.to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("openai.codex_")
        })
    })
}

/// A desktop EXE/WindowsApps execution alias is not a headless CLI.
pub(super) fn normalize(path: &Path) -> Option<PathBuf> {
    if app_alias(path) {
        return None;
    }
    if component(path, "codex.exe") || component(path, "ChatGPT.exe") {
        if let Some(parent) = path.parent() {
            for relative in ["resources/codex.exe", "resources/bin/codex.exe"] {
                let cli = parent.join(relative);
                if is_executable(&cli) {
                    return Some(cli);
                }
            }
        }
        if component(path, "ChatGPT.exe")
            || packaged(path) && path.parent().is_some_and(|p| component(p, "app"))
        {
            return None;
        }
    }
    is_executable(path).then(|| path.to_path_buf())
}

fn cached(local: &Path) -> Option<PathBuf> {
    let bin = local.join("OpenAI/Codex/bin");
    let mut paths = vec![bin.join("codex.exe")];
    paths.extend(
        fs::read_dir(&bin)
            .ok()
            .into_iter()
            .flatten()
            .take(128)
            .filter_map(Result::ok)
            .filter(|entry| {
                entry.file_type().is_ok_and(|kind| kind.is_dir())
                    && !entry.file_name().to_string_lossy().starts_with('.')
            })
            .map(|entry| entry.path().join("codex.exe")),
    );
    paths.retain(|path| is_executable(path));
    paths.sort_by_cached_key(|path| {
        std::cmp::Reverse((
            fs::metadata(path)
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH),
            path.clone(),
        ))
    });
    paths.into_iter().find_map(|path| normalize(&path))
}

fn bundled(roots: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    roots.into_iter().find_map(|root| {
        [
            "app/resources/codex.exe",
            "app/resources/bin/codex.exe",
            "resources/codex.exe",
            "bin/codex.exe",
        ]
        .iter()
        .find_map(|name| normalize(&root.join(name)))
    })
}

#[cfg(windows)]
pub(super) fn discover(options: &DiscoveryOptions) -> Option<PathBuf> {
    let home = options.home_directory.as_ref()?;
    // Explicit test/embedded homes must not discover unrelated real-user packages.
    let system_home = std::env::home_dir().as_ref() == Some(home);
    if system_home {
        if let Some(path) = std::env::var_os("CODEX_CLI_PATH")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            if let Some(cli) = normalize(&path) {
                return Some(cli);
            }
        }
    }
    let local = if system_home {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        None
    }
    .unwrap_or_else(|| home.join("AppData/Local"));
    cached(&local).or_else(|| system_home.then(|| bundled(registered_roots())).flatten())
}

#[cfg(windows)]
pub(super) fn resolve_explicit(path: &Path) -> Option<PathBuf> {
    normalize(path).or_else(|| {
        let known_cache = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .is_some_and(|local| path.starts_with(local.join("OpenAI/Codex/bin")));
        ((component(path, "codex.exe") || component(path, "ChatGPT.exe"))
            && (app_alias(path) || packaged(path) || known_cache))
            .then(|| discover(&DiscoveryOptions::from_environment()))
            .flatten()
    })
}

#[cfg(windows)]
fn registered_roots() -> Vec<PathBuf> {
    let mut names = package_names("OpenAI.Codex_2p2nqsd0c76g0");
    names.sort_by_cached_key(|name| std::cmp::Reverse(package_version(name)));
    names
        .into_iter()
        .filter_map(|name| package_path(&name))
        .collect()
}
#[cfg(windows)]
fn package_version(name: &str) -> Vec<u32> {
    name.split('_')
        .nth(1)
        .unwrap_or("")
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

#[cfg(windows)]
fn package_names(family: &str) -> Vec<String> {
    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
        Storage::Packaging::Appx::GetPackagesByPackageFamily,
    };
    let family: Vec<u16> = family.encode_utf16().chain(Some(0)).collect();
    let (mut count, mut length) = (0, 0);
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            std::ptr::null_mut(),
            &mut length,
            std::ptr::null_mut(),
        )
    };
    if status != ERROR_INSUFFICIENT_BUFFER
        || count == 0
        || count > 64
        || length == 0
        || length > 65536
    {
        return vec![];
    }
    for _ in 0..2 {
        let mut names = vec![std::ptr::null_mut(); count as usize];
        let mut buffer = vec![0u16; length as usize];
        let status = unsafe {
            GetPackagesByPackageFamily(
                family.as_ptr(),
                &mut count,
                names.as_mut_ptr(),
                &mut length,
                buffer.as_mut_ptr(),
            )
        };
        if status == ERROR_INSUFFICIENT_BUFFER {
            if count > 64 || length > 65536 {
                return vec![];
            }
            continue;
        }
        if status != ERROR_SUCCESS {
            return vec![];
        }
        let base = buffer.as_ptr() as usize;
        let end = base + buffer.len() * 2;
        return names
            .into_iter()
            .take(count as usize)
            .filter_map(|pointer| {
                let pointer = pointer as usize;
                if pointer < base || pointer >= end || (pointer - base) % 2 != 0 {
                    return None;
                }
                let start = (pointer - base) / 2;
                let length = buffer[start..].iter().position(|v| *v == 0)?;
                String::from_utf16(&buffer[start..start + length]).ok()
            })
            .collect();
    }
    vec![]
}

#[cfg(windows)]
fn package_path(name: &str) -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
        Storage::Packaging::Appx::GetPackagePathByFullName,
    };
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut length = 0;
    let status =
        unsafe { GetPackagePathByFullName(name.as_ptr(), &mut length, std::ptr::null_mut()) };
    if status != ERROR_INSUFFICIENT_BUFFER || length == 0 || length > 32768 {
        return None;
    }
    let mut buffer = vec![0u16; length as usize];
    if unsafe { GetPackagePathByFullName(name.as_ptr(), &mut length, buffer.as_mut_ptr()) }
        != ERROR_SUCCESS
    {
        return None;
    }
    let end = buffer.iter().position(|v| *v == 0)?;
    Some(PathBuf::from(OsString::from_wide(&buffer[..end])))
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "store-codex-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn executable(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"offline discovery must not execute this").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    #[test]
    fn cached_cli_is_discovered_without_path_and_staging_copies_are_ignored() {
        let root = Fixture::new();
        let bin = root.0.join("OpenAI/Codex/bin");
        let old = bin.join("old/codex.exe");
        let current = bin.join("current/codex.exe");
        let staging = bin.join(".staging-next/codex.exe");
        for (path, seconds) in [(&old, 1), (&current, 2), (&staging, 3)] {
            executable(path);
            fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(
                    fs::FileTimes::new()
                        .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(seconds)),
                )
                .unwrap();
        }
        assert_eq!(cached(&root.0), Some(current));
    }
    #[test]
    fn store_desktop_executable_resolves_to_the_bundled_cli_and_never_to_an_app_alias() {
        let root = Fixture::new();
        let app = root
            .0
            .join("商店 程序/OpenAI.Codex_26.1201.1.0_x64__2p2nqsd0c76g0/app");
        let gui = app.join("Codex.exe");
        let cli = app.join("resources/codex.exe");
        executable(&gui);
        executable(&cli);
        assert_eq!(normalize(&gui), Some(cli.clone()));
        assert_eq!(normalize(&app.join("ChatGPT.exe")), Some(cli.clone()));
        assert_eq!(
            bundled([app.parent().unwrap().to_path_buf()]),
            Some(cli.clone())
        );
        let alias = root.0.join("Microsoft/WindowsApps/codex.exe");
        executable(&alias);
        assert_eq!(normalize(&alias), None);
        fs::remove_file(cli).unwrap();
        assert_eq!(normalize(&gui), None);
    }
    #[cfg(windows)]
    #[test]
    fn native_package_query_handles_a_missing_family_and_discovery_respects_explicit_homes() {
        assert!(package_names("AutoMonitor.Nonexistent_0000000000000").is_empty());
        let root = Fixture::new();
        let cli = root
            .0
            .join("AppData/Local/OpenAI/Codex/bin/complete/codex.exe");
        executable(&cli);
        assert_eq!(
            discover(&DiscoveryOptions {
                home_directory: Some(root.0.clone()),
                ..Default::default()
            }),
            Some(cli)
        );
        assert!(
            package_version("OpenAI.Codex_26.12.1.0_x64__publisher")
                > package_version("OpenAI.Codex_26.9.1.0_x64__publisher")
        );
    }
}
