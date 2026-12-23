// AM-CONTRACT WINDOW_JSON: 窗口尺寸持久化。输入沿签名，保留普通逻辑尺寸与最大化状态，关闭和退出原子保存，损坏回默认并报告错误，不影响任务生命周期。验收WINDOW1、WINDOW2
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::Task;

static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Errors that can occur while saving or loading a task snapshot.
#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    Json(serde_json::Error),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "task snapshot I/O error: {error}"),
            Self::Json(error) => write!(formatter, "task snapshot JSON error: {error}"),
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
        }
    }
}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

/// Save a task as a UTF-8 JSON snapshot, replacing the destination.
pub fn save_task(path: impl AsRef<Path>, task: &Task) -> Result<(), StorageError> {
    save_json(path.as_ref(), task)
}

pub fn save_json(path: &Path, value: &impl serde::Serialize) -> Result<(), StorageError> {
    save_with(path, |file| {
        serde_json::to_writer(&mut *file, value)?;
        file.write_all(b"\n")?;
        Ok(())
    })
}

// AM-CONTRACT FRZ-03: 同步并原子替换私有文本，写入失败时保留原文件。
pub(crate) fn save_text(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    save_with(path, |file| Ok(file.write_all(bytes)?))
}

fn save_with(path: &Path, write: impl FnOnce(&mut File) -> Result<(), StorageError>) -> Result<(), StorageError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary_path = temporary_path(parent, &file_name);
    let result = write_snapshot(&temporary_path, path, write);
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

fn write_snapshot(
    temporary_path: &Path,
    destination: &Path,
    write: impl FnOnce(&mut File) -> Result<(), StorageError>,
) -> Result<(), StorageError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(temporary_path)?;
    write(&mut file)?;
    file.sync_all()?;
    drop(file);
    replace_snapshot(temporary_path, destination)?;
    Ok(())
}

fn temporary_path(parent: &Path, file_name: &str) -> PathBuf {
    let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{file_name}-{}-{sequence}.tmp",
        std::process::id()
    ))
}

/// Load a task snapshot from a JSON file.
pub fn load_task(path: impl AsRef<Path>) -> Result<Task, StorageError> {
    let file = File::open(path)?;
    Ok(serde_json::from_reader(file)?)
}

#[cfg(test)]
thread_local! {
    pub static FAIL_REPLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn replace_snapshot(source: &Path, destination: &Path) -> io::Result<()> {
    // Test-only syscall argument fault: the synced source is a regular file.
    // Looking up a child of it forces the real OS replacement to fail (ENOTDIR).
    #[cfg(test)]
    let fault_source = source.join("not-a-directory");
    #[cfg(test)]
    let source = if FAIL_REPLACE.with(|flag| flag.get()) {
        fault_source.as_path()
    } else {
        source
    };
    #[cfg(not(windows))]
    {
        fs::rename(source, destination)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MoveFileExW(source: *const u16, destination: *const u16, flags: u32) -> i32;
        }
        let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let destination: Vec<u16> = destination
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        // A scanner or reader may briefly deny delete sharing on Windows.
        // Retry only replacement, never the business operation or model call.
        // Keep the synced source and original destination intact throughout.
        let started = std::time::Instant::now();
        let mut delay = 5u64;
        loop {
            // MOVEFILE_REPLACE_EXISTING; never delete the old snapshot first.
            if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 1) } != 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if !matches!(error.raw_os_error(), Some(5 | 32 | 33))
                || started.elapsed() >= std::time::Duration::from_millis(750)
            {
                return Err(error);
            }
            std::thread::sleep(std::time::Duration::from_millis(delay));
            delay = (delay * 2).min(40);
        }
    }
}
