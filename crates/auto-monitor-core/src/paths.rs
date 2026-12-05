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
