//! External Guardian owns service replacement and recovery; the service never replaces itself.
use crate::{
    execution_evidence::{digest, file_hash},
    native_activation,
    storage::save_json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceUpgrade {
    pub guardian_dir: PathBuf,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub health_address: SocketAddr,
    pub timeout_seconds: u64,
}
struct SubmitLock(fs::File);
impl Drop for SubmitLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
impl ServiceUpgrade {
    pub fn validate(&self) -> Result<(), String> {
        if !self.guardian_dir.is_absolute()
            || !self.source.is_absolute()
            || !self.destination.is_absolute()
            || !self.health_address.ip().is_loopback()
            || self.health_address.port() == 0
            || !(1..=120).contains(&self.timeout_seconds)
        {
            return Err("服务升级须使用绝对路径、本机回环健康地址和 1–120 秒启动超时".into());
        }
        Ok(())
    }
    /// Submit once. Repeating this call returns the saved operation instead of restarting again.
    pub fn submit(&self, run: &Path) -> Result<Value, String> {
        self.validate()?;
        let directory = self
            .guardian_dir
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let run = crate::paths::external_path(&run.canonicalize().map_err(|e| e.to_string())?);
        let payload = json!({"source":self.source,"destination":self.destination});
        let prepared = native_activation::preflight(&run, &payload)?;
        let request = json!({"run":run,"payload":payload,"sha256":prepared["sha256"],"health_address":self.health_address,"timeout_seconds":self.timeout_seconds});
        let id = digest(request.to_string().as_bytes());
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("upgrade-submit.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| "另一项服务升级请求正在提交")?;
        let _lease = SubmitLock(lock);
        let root = directory.join("upgrades");
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let path = root.join(format!("{id}.json"));
        if path.exists() {
            let saved = read(&path)?;
            if saved["request"] != request || saved["id"] != id {
                return Err("服务升级检查点绑定不一致".into());
            }
            if !terminal(&saved) {
                if let Some(active) = active(&directory)? {
                    if active["id"] != id && !terminal(&active) {
                        return Err("另一次服务升级尚未结束".into());
                    }
                }
                save_json(&directory.join("guardian-upgrade.json"), &json!({"id":id}))
                    .map_err(|e| e.to_string())?;
            }
            return Ok(saved);
        }
        // The launch command and process are controlled by this existing Guardian, not by role output.
        let guard = read(&directory.join("guardian.json"))?;
        if guard["status"] != "running" {
            return Err("目标 Guardian 尚未运行，原程序和源码保留".into());
        }
        let held = fs::OpenOptions::new()
            .write(true)
            .open(directory.join("guardian.lock"))
            .map_err(|e| e.to_string())?;
        if held.try_lock().is_ok() {
            return Err("目标 Guardian 已退出，不能提交自动重启".into());
        }
        if guard["controller_program"] == json!(self.destination) {
            return Err("不能在服务升级中替换仍在运行的 Guardian 程序本身".into());
        }
        if guard["program"] != json!(self.destination) {
            return Err("激活目标不匹配 Guardian 的实际程序路径".into());
        }
        if let Some(active) = active(&directory)? {
            if !terminal(&active) {
                return Err("目标 Guardian 已有尚未结束的升级请求".into());
            }
        }
        let saved = json!({"id":id,"request":request,"phase":"queued","created_at":now()});
        save_json(&path, &saved).map_err(|e| e.to_string())?;
        save_json(&directory.join("guardian-upgrade.json"), &json!({"id":id}))
            .map_err(|e| e.to_string())?;
        Ok(saved)
    }
    pub fn result(&self, id: &str) -> Result<Value, String> {
        valid_id(id)?;
        let record = read(
            &self
                .guardian_dir
                .join("upgrades")
                .join(format!("{id}.json")),
        )?;
        if record["id"] != id
            || digest(record["request"].to_string().as_bytes()) != id
            || record["request"]["payload"]
                != json!({"source":self.source,"destination":self.destination})
            || record["request"]["health_address"] != json!(self.health_address)
            || record["request"]["timeout_seconds"] != self.timeout_seconds
        {
            return Err("服务升级回执与原请求绑定不一致，已保留现场".into());
        }
        Ok(record)
    }
}
pub(crate) fn terminal(record: &Value) -> bool {
    matches!(
        record["phase"].as_str(),
        Some("ready" | "rolled_back" | "recovery_failed" | "stopped")
    )
}
fn valid_id(id: &str) -> Result<(), String> {
    if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("服务升级编号无效".into());
    }
    Ok(())
}
pub(crate) fn active(directory: &Path) -> Result<Option<Value>, String> {
    let pointer = directory.join("guardian-upgrade.json");
    if !pointer.exists() {
        return Ok(None);
    }
    let value = read(&pointer)?;
    let id = value["id"].as_str().ok_or("服务升级指针缺少编号")?;
    valid_id(id)?;
    let saved = read(&directory.join("upgrades").join(format!("{id}.json")))?;
    if saved["id"] != id || digest(saved["request"].to_string().as_bytes()) != id {
        return Err("服务升级记录编号不一致".into());
    }
    Ok(Some(saved))
}
pub(crate) fn phase(directory: &Path, record: &mut Value, phase: &str) -> Result<(), String> {
    let id = record["id"].as_str().ok_or("服务升级记录缺少编号")?;
    valid_id(id)?;
    let path = directory.join("upgrades").join(format!("{id}.json"));
    record["phase"] = json!(phase);
    record["updated_at"] = json!(now());
    save_json(&path, record).map_err(|e| e.to_string())
}
pub(crate) fn install(directory: &Path, record: &mut Value, program: &Path) -> Result<(), String> {
    if record["request"]["payload"]["destination"] != json!(program) {
        return Err("升级请求与守护程序路径不一致".into());
    }
    let run = PathBuf::from(
        record["request"]["run"]
            .as_str()
            .ok_or("升级请求缺少任务路径")?,
    );
    phase(directory, record, "installing")?;
    native_activation::activate_expected(
        &run,
        &record["request"]["payload"],
        Some(record["request"]["sha256"].as_str().ok_or("升级摘要缺失")?),
    )?;
    phase(directory, record, "probing")
}
pub(crate) fn restore(directory: &Path, record: &mut Value) -> Result<(), String> {
    phase(directory, record, "rolling_back")?;
    let run = PathBuf::from(
        record["request"]["run"]
            .as_str()
            .ok_or("升级请求缺少任务路径")?,
    );
    // Installation might have failed before creating its journal; in that case the old file is intact.
    if run.join("activation.json").exists() {
        let activation = read(&run.join("activation.json"))?;
        if activation["destination"] != record["request"]["payload"]["destination"]
            || activation["sha256"] != record["request"]["sha256"]
        {
            return Err("任务激活记录属于其他目标或产物，自动恢复已保留现场".into());
        }
        native_activation::rollback(&run)?;
    }
    phase(directory, record, "rollback_probing")
}
pub(crate) fn diagnostics(
    directory: &Path,
    record: &mut Value,
    instance: &str,
) -> Result<
    (
        crate::native_retention::LogFile,
        crate::native_retention::LogFile,
    ),
    String,
> {
    let id = record["id"].as_str().ok_or("升级编号缺失")?;
    let stdout = directory
        .join("upgrades")
        .join(format!("{id}-{instance}.stdout"));
    let stderr = directory
        .join("upgrades")
        .join(format!("{id}-{instance}.stderr"));
    let outputs = (
        crate::native_retention::LogFile::create(stdout.clone(), 1)?,
        crate::native_retention::LogFile::create(stderr.clone(), 1)?,
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&stdout, &stderr] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())?;
        }
    }
    let stage = record["phase"].as_str().ok_or("升级阶段缺失")?.to_owned();
    if record["diagnostics"].is_null() {
        record["diagnostics"] = json!([]);
    }
    record["diagnostics"]
        .as_array_mut()
        .ok_or("升级诊断记录无效")?
        .push(json!({"instance":instance,"phase":stage,"stdout":stdout,"stderr":stderr}));
    phase(directory, record, &stage)?;
    Ok(outputs)
}
/// Healthy means the exact child answers HTTP after opening the original Session and listener.
pub(crate) fn healthy(record: &Value, pid: u32, instance: &str) -> bool {
    let Some(address) = record["request"]["health_address"]
        .as_str()
        .and_then(|v| v.parse::<SocketAddr>().ok())
    else {
        return false;
    };
    if !address.ip().is_loopback() || address.port() == 0 {
        return false;
    }
    let result = (|| -> Result<bool, Box<dyn std::error::Error>> {
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(150))?;
        stream.set_read_timeout(Some(Duration::from_millis(150)))?;
        stream.set_write_timeout(Some(Duration::from_millis(150)))?;
        write!(
            stream,
            "GET /api/health HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
        )?;
        let mut bytes = Vec::new();
        Read::by_ref(&mut stream)
            .take(8192)
            .read_to_end(&mut bytes)?;
        let text = String::from_utf8(bytes)?;
        let Some((header, body)) = text.split_once("\r\n\r\n") else {
            return Ok(false);
        };
        if !header.starts_with("HTTP/1.1 200 ") {
            return Ok(false);
        }
        let value: Value = serde_json::from_str(body)?;
        Ok(value["pid"] == pid && value["instance"] == instance && value["status"] == "ready")
    })();
    result.unwrap_or(false)
}
pub(crate) fn instance(directory: &Path) -> String {
    digest(
        format!(
            "{}:{}:{:?}",
            directory.display(),
            std::process::id(),
            std::time::SystemTime::now()
        )
        .as_bytes(),
    )
}
pub(crate) fn verify_installed(record: &Value, program: &Path) -> Result<(), String> {
    if file_hash(program)? != record["request"]["sha256"].as_str().ok_or("升级摘要缺失")? {
        return Err("健康检查后目标程序发生变化".into());
    }
    Ok(())
}
pub(crate) fn timeout(record: &Value) -> Duration {
    Duration::from_secs(
        record["request"]["timeout_seconds"]
            .as_u64()
            .unwrap_or(30)
            .clamp(1, 120),
    )
}
fn read(path: &Path) -> Result<Value, String> {
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Polling is bounded; once submitted, Guardian retains rollback ownership even if this caller exits.
pub fn wait(
    config: &ServiceUpgrade,
    record: Value,
    stop: impl Fn() -> bool,
    timeout: Duration,
) -> Result<Value, String> {
    let id = record["id"].as_str().ok_or("升级编号缺失")?;
    let start = Instant::now();
    loop {
        let record = config.result(id)?;
        if terminal(&record) || stop() || start.elapsed() >= timeout {
            return Ok(record);
        }
        let lock = fs::OpenOptions::new()
            .write(true)
            .open(config.guardian_dir.join("guardian.lock"))
            .map_err(|e| e.to_string())?;
        if lock.try_lock().is_ok() {
            return Err("Guardian 已退出，已保留原升级请求；恢复守护后沿原记录继续".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn health_response_from_another_instance_or_pid_is_not_readiness() {
        for (pid, instance, expected) in [
            (17, "current", true),
            (18, "current", false),
            (17, "previous", false),
        ] {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = server.local_addr().unwrap();
            let thread = std::thread::spawn(move || {
                let (mut stream, _) = server.accept().unwrap();
                stream.set_nonblocking(false).unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                assert!(request.starts_with(b"GET /api/health "));
                let body = json!({"status":"ready","pid":pid,"instance":instance}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            });
            assert_eq!(
                healthy(
                    &json!({"request":{"health_address":address}}),
                    17,
                    "current"
                ),
                expected
            );
            thread.join().unwrap();
        }
    }
}
