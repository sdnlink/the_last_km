//! A bounded aggregate stream. Per-role reports and declared evidence remain separate.
use super::*;
use std::io::{self, Read, Seek, SeekFrom, Write};
pub(crate) struct LogFile {
    file: File,
    path: PathBuf,
    cap: u64,
}
fn metadata_path(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        "{}.retained.json",
        path.file_name().unwrap_or_default().to_string_lossy()
    ))
}
pub(super) fn dropped(path: &Path) -> Result<u64, String> {
    let sidecar = metadata_path(path);
    safe(&sidecar)?;
    if !sidecar.exists() {
        return Ok(0);
    }
    let value: Value = read_json(&sidecar)?;
    if value["version"] != 1 {
        return Err("日志裁剪记录版本无效".into());
    }
    value["discarded_bytes"]
        .as_u64()
        .ok_or("日志裁剪记录缺少有效字节数".into())
}
pub(super) fn set_dropped(path: &Path, total: u64) -> Result<(), String> {
    let meta = metadata_path(path);
    safe(&meta)?;
    save_json(
        &meta,
        &json!({"version":1,"discarded_bytes":total,"at":now()}),
    )
    .map_err(message)
}
pub(super) fn mark_dropped(path: &Path, removed: u64) -> Result<(), String> {
    set_dropped(path, dropped(path)?.saturating_add(removed))
}
impl LogFile {
    pub(crate) fn create(path: PathBuf, cap_mb: u64) -> Result<Self, String> {
        safe(&path)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(message)?;
        Ok(Self {
            file,
            path,
            cap: cap_mb * 1024 * 1024,
        })
    }
    pub(crate) fn sync_all(&mut self) -> io::Result<()> {
        self.trim(true)?;
        self.file.sync_all()
    }
    fn trim(&mut self, force: bool) -> io::Result<()> {
        let size = self.file.metadata()?.len();
        let slack = self.cap.min(1024 * 1024);
        if self.cap == 0 || size <= self.cap || !force && size <= self.cap.saturating_add(slack) {
            return Ok(());
        }
        let mut read = size - self.cap;
        let mut write = 0u64;
        let mut remaining = self.cap;
        let mut buffer = [0u8; 65536];
        while remaining > 0 {
            let n = remaining.min(buffer.len() as u64) as usize;
            self.file.seek(SeekFrom::Start(read))?;
            self.file.read_exact(&mut buffer[..n])?;
            self.file.seek(SeekFrom::Start(write))?;
            self.file.write_all(&buffer[..n])?;
            read += n as u64;
            write += n as u64;
            remaining -= n as u64;
        }
        self.file.set_len(self.cap)?;
        self.file.seek(SeekFrom::End(0))?;
        mark_dropped(&self.path, size - self.cap).map_err(io::Error::other)
    }
}
impl Write for LogFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.file.write_all(bytes)?;
        self.trim(false)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
