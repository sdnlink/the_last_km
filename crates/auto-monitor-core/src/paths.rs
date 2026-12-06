//! Native platform data locations. Explicit command-line paths take precedence.
use std::{env, path::PathBuf};

pub fn data_dir() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("AUTO_MONITOR_DATA_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    #[cfg(windows)]
    let root = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let root =
        env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let root = env::var_os("XDG_DATA_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")));
    root.map(|path| path.join("auto-monitor"))
        .ok_or_else(|| "无法确定数据目录，请指定 --data-dir".into())
}

/// Git for Windows and DriveInfo expect a drive/UNC path, not Rust's verbatim prefix.
pub(crate) fn external_path(path: &std::path::Path) -> PathBuf {
    #[cfg(windows)]
    {
        return PathBuf::from(external_argument(&path.to_string_lossy()));
    }
    #[cfg(not(windows))]
    {
        path.into()
    }
}
pub(crate) fn external_argument(value: &str) -> String {
    #[cfg(windows)]
    {
        if let Some(rest) = value.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{}", rest);
        }
        if let Some(rest) = value.strip_prefix(r"\\?\") {
            return rest.into();
        }
    }
    value.into()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn git_paths_keep_drive_and_unc_roots_without_verbatim_prefix() {
        assert_eq!(
            external_argument(r"\\?\C:\项目\checkout"),
            r"C:\项目\checkout"
        );
        assert_eq!(
            external_argument(r"\\?\UNC\server\share\checkout"),
            r"\\server\share\checkout"
        );
        assert_eq!(external_argument("HEAD:app.txt"), "HEAD:app.txt");
    }
}
