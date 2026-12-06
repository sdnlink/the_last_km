//! Bounded host observations. CPU is measured between snapshots, never fabricated.
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[derive(Clone)]
struct Sample {
    at: Instant,
    value: Value,
    cpu: Option<(u64, u64)>,
    processes: BTreeMap<String, f64>,
}
static SAMPLES: OnceLock<Mutex<BTreeMap<std::path::PathBuf, Sample>>> = OnceLock::new();
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub(crate) fn register(directory: &Path) -> Result<(), String> {
    let processes = platform(directory)?;
    let me = processes["processes"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["pid"] == std::process::id()));
    crate::storage::save_json(
        &directory.join("native-resource-owner.json"),
        &json!({"pid":std::process::id(),"identity":me.map(|r|&r["identity"]),"at":now()}),
    )
    .map_err(|e| e.to_string())
}
pub fn snapshot(directory: &Path) -> Result<Value, String> {
    let key = directory.canonicalize().map_err(|e| e.to_string())?;
    let mut cache = SAMPLES
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "资源采样锁损坏")?;
    let previous = cache.get(&key);
    if let Some(old) = previous {
        if old.at.elapsed() < Duration::from_secs(2) {
            return Ok(old.value.clone());
        }
    }
    let start = Instant::now();
    let mut value = platform(&key)?;
    let mut processes = value["processes"].as_array().cloned().unwrap_or_default();
    let owner = fs::read(key.join("native-resource-owner.json"))
        .ok()
        .filter(|v| v.len() < 4096)
        .and_then(|v| serde_json::from_slice::<Value>(&v).ok());
    let root = owner
        .as_ref()
        .and_then(|o| {
            processes
                .iter()
                .find(|p| p["pid"] == o["pid"] && p["identity"] == o["identity"])
        })
        .map(|p| p["pid"].clone())
        .unwrap_or(json!(std::process::id()));
    let mut ids = BTreeSet::from([root.as_u64().unwrap_or(0)]);
    loop {
        let n = ids.len();
        for p in &processes {
            if ids.contains(&p["parent_pid"].as_u64().unwrap_or(0)) {
                ids.insert(p["pid"].as_u64().unwrap_or(0));
            }
        }
        if n == ids.len() {
            break;
        }
    }
    processes.retain(|p| ids.contains(&p["pid"].as_u64().unwrap_or(0)));
    processes.sort_by_key(|p| p["pid"].as_u64());
    let seconds = previous.map(|old| old.at.elapsed().as_secs_f64());
    let mut ticks = BTreeMap::new();
    let mut total_cpu = 0.0;
    let mut complete_cpu = true;
    let mut measured_cpu = 0;
    for p in &mut processes {
        let id = p["identity"].as_str().unwrap_or("").to_owned();
        let current = p["cpu_seconds"].as_f64();
        let cpu = current.and_then(|t| {
            previous
                .and_then(|s| s.processes.get(&id))
                .zip(seconds)
                .map(|(old, elapsed)| ((t - old).max(0.0) / elapsed * 100.0).max(0.0))
        });
        if let Some(t) = current {
            ticks.insert(id, t);
        }
        if let Some(cpu) = cpu {
            p["cpu_percent"] = json!(cpu);
            total_cpu += cpu;
            measured_cpu += 1;
        } else {
            p["cpu_percent"] = Value::Null;
            complete_cpu = false;
        }
    }
    let cpu = value["cpu_ticks"]
        .as_array()
        .and_then(|v| Some((v.first()?.as_u64()?, v.get(1)?.as_u64()?)));
    value["system_cpu_percent"] = cpu
        .and_then(|(total, idle)| {
            previous.and_then(|s| s.cpu).and_then(|(old, old_idle)| {
                let dt = total.checked_sub(old)?;
                let di = idle.checked_sub(old_idle)?;
                if dt == 0 {
                    None
                } else {
                    Some(json!((1.0 - di.min(dt) as f64 / dt as f64) * 100.0))
                }
            })
        })
        .unwrap_or_else(|| value["system_cpu_percent"].clone());
    let storage = crate::native_quota::measure(std::slice::from_ref(&key));
    value["data_bytes"] = storage["bytes"].clone();
    value["data_storage"] = storage;
    value["process_rss_bytes"] = processes
        .iter()
        .find(|p| p["pid"] == root)
        .map(|p| p["rss_bytes"].clone())
        .unwrap_or(Value::Null);
    value["tree_rss_bytes"] = json!(processes
        .iter()
        .filter_map(|p| p["rss_bytes"].as_u64())
        .sum::<u64>());
    value["tree_cpu_complete"] = json!(complete_cpu);
    value["tree_cpu_percent"] = if measured_cpu > 0 {
        json!(total_cpu)
    } else {
        Value::Null
    };
    value["pid"] = root;
    value["processes"] = json!(processes);
    value["observed_at"] = json!(now());
    value["scope"] = json!("owned_process_tree");
    value["external_daemons_included"] = json!(false);
    value["platform"] = json!(std::env::consts::OS);
    value["cpu_sampling_seconds"] = json!(seconds);
    value["sampling_ms"] = json!(start.elapsed().as_millis());
    value.as_object_mut().unwrap().remove("cpu_ticks");
    if cache.len() >= 64 {
        cache.retain(|_, v| v.at.elapsed() < Duration::from_secs(120));
        if cache.len() >= 64 {
            cache.clear();
        }
    }
    cache.insert(
        key,
        Sample {
            at: Instant::now(),
            value: value.clone(),
            cpu,
            processes: ticks,
        },
    );
    Ok(value)
}
#[cfg(target_os = "linux")]
fn process(path: &Path, hz: f64, page: u64) -> Option<Value> {
    let stat = fs::read_to_string(path.join("stat")).ok()?;
    let (pid, rest) = stat.split_once(" (")?;
    let (name, rest) = rest.rsplit_once(") ")?;
    let v: Vec<_> = rest.split_whitespace().collect();
    let id: u64 = pid.parse().ok()?;
    let parent: u64 = v.get(1)?.parse().ok()?;
    let start: u64 = v.get(19)?.parse().ok()?;
    let user: u64 = v.get(11)?.parse().ok()?;
    let system: u64 = v.get(12)?.parse().ok()?;
    let rss: u64 = v.get(21)?.parse::<i64>().ok()?.max(0) as u64;
    Some(
        json!({"pid":id,"parent_pid":parent,"identity":format!("{id}:{start}"),"name":name,"rss_bytes":rss.saturating_mul(page),"cpu_seconds":user.saturating_add(system) as f64/hz}),
    )
}
#[cfg(target_os = "linux")]
fn platform(directory: &Path) -> Result<Value, String> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};
    let mut value = json!({"processes":[],"system_memory":null,"load_average":null,"disk":null,"cpu_ticks":null,"system_cpu_percent":null,"errors":[]});
    let mut errors = Vec::new();
    // sysconf returns positive sizes on supported Linux hosts.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
    let mut processes = Vec::new();
    let started = Instant::now();
    for entry in fs::read_dir("/proc")
        .map_err(|e| e.to_string())?
        .take(100001)
    {
        if started.elapsed() > Duration::from_secs(1) || processes.len() >= 100000 {
            errors.push("进程扫描达到上限".to_owned());
            break;
        }
        let Ok(entry) = entry else {
            continue;
        };
        if entry
            .file_name()
            .to_string_lossy()
            .bytes()
            .all(|b| b.is_ascii_digit())
        {
            if let Some(p) = process(&entry.path(), hz, page) {
                processes.push(p);
            }
        }
    }
    value["processes"] = json!(processes);
    if let Ok(info) = fs::read_to_string("/proc/meminfo") {
        let mut memory = serde_json::Map::new();
        for line in info.lines() {
            if let Some((key, rest)) = line.split_once(':') {
                if ["MemTotal", "MemAvailable", "SwapTotal", "SwapFree"].contains(&key) {
                    if let Some(n) = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<u64>().ok())
                    {
                        memory.insert(key.into(), json!(n.saturating_mul(1024)));
                    }
                }
            }
        }
        value["system_memory"] = json!(memory);
    }
    if let Ok(text) = fs::read_to_string("/proc/stat") {
        if let Some(line) = text.lines().find(|l| l.starts_with("cpu ")) {
            let v: Vec<u64> = line
                .split_whitespace()
                .skip(1)
                .take(8)
                .filter_map(|x| x.parse().ok())
                .collect();
            if v.len() >= 4 {
                value["cpu_ticks"] =
                    json!([v.iter().sum::<u64>(), v[3] + v.get(4).copied().unwrap_or(0)]);
            }
        }
    }
    if let Ok(load) = fs::read_to_string("/proc/loadavg") {
        value["load_average"] = json!(load
            .split_whitespace()
            .take(3)
            .filter_map(|x| x.parse::<f64>().ok())
            .collect::<Vec<_>>());
    }
    let path = CString::new(directory.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let mut info = MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), info.as_mut_ptr()) } == 0 {
        let info = unsafe { info.assume_init() };
        value["disk"] = json!({"total_bytes":info.f_blocks.saturating_mul(info.f_frsize),"available_bytes":info.f_bavail.saturating_mul(info.f_frsize)});
    } else {
        errors.push(std::io::Error::last_os_error().to_string());
    }
    value["errors"] = json!(errors);
    Ok(value)
}
#[cfg(not(target_os = "linux"))]
fn command(
    program: &str,
    args: Vec<std::ffi::OsString>,
    directory: &Path,
) -> Result<String, String> {
    let result = crate::execution::run_with_limits(
        &crate::execution::ExecutionRequest {
            program: program.into(),
            args,
            cwd: directory.into(),
            environment: vec![(
                "AUTO_MONITOR_RESOURCE_PATH".into(),
                crate::paths::external_path(directory).as_os_str().into(),
            )],
        },
        crate::execution::ExecutionOptions::from(crate::execution::ExecutionTimeouts {
            turn_timeout: Duration::from_secs(8),
            idle_timeout: Duration::from_secs(8),
        })
        .with_output_limit(4 * 1024 * 1024),
        |_| {},
    )
    .map_err(|e| e.to_string())?;
    if !result.status.success() || result.interruption.is_some() {
        return Err(format!(
            "系统资源命令失败或达到时间/输出上限：{}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    String::from_utf8(result.stdout).map_err(|e| e.to_string())
}
#[cfg(target_os = "windows")]
fn platform(directory: &Path) -> Result<Value, String> {
    let script = r#"$ErrorActionPreference='Stop';[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false);$rows=@(Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID } | ForEach-Object { @{pid=[long]$_.ProcessId;parent_pid=[long]$_.ParentProcessId;identity=([string]$_.ProcessId+':'+[string]$_.CreationDate.Ticks);name=$_.Name;rss_bytes=[long]$_.WorkingSetSize;cpu_seconds=([double]$_.KernelModeTime+[double]$_.UserModeTime)/10000000} });$os=Get-CimInstance Win32_OperatingSystem;$disk=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($env:AUTO_MONITOR_RESOURCE_PATH));@{processes=$rows;system_memory=@{MemTotal=[long]$os.TotalVisibleMemorySize*1024;MemAvailable=[long]$os.FreePhysicalMemory*1024};disk=@{total_bytes=$disk.TotalSize;available_bytes=$disk.AvailableFreeSpace};system_cpu_percent=(Get-CimInstance Win32_Processor|Measure-Object LoadPercentage -Average).Average;errors=@()}|ConvertTo-Json -Depth 5 -Compress"#;
    match command(
        "powershell.exe",
        vec![
            "-NoLogo".into(),
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-Command".into(),
            script.into(),
        ],
        directory,
    )
    .and_then(|text| {
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
    }) {
        Ok(value) => Ok(value),
        Err(error) => Ok(json!({"processes":[],"errors":[error]})),
    }
}
#[cfg(target_os = "macos")]
fn platform(directory: &Path) -> Result<Value, String> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};
    let mut value = json!({"processes":[],"errors":[],"disk":null,"system_memory":null});
    let mut errors = Vec::new();
    let mut cpu = MaybeUninit::<libc::host_cpu_load_info>::uninit();
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
    #[allow(deprecated)]
    let host = unsafe { libc::mach_host_self() };
    if unsafe {
        libc::host_statistics(
            host,
            libc::HOST_CPU_LOAD_INFO,
            cpu.as_mut_ptr().cast(),
            &mut count,
        )
    } == 0
    {
        let ticks = unsafe { cpu.assume_init() }.cpu_ticks;
        value["cpu_ticks"] = json!([
            ticks.iter().map(|n| *n as u64).sum::<u64>(),
            ticks[libc::CPU_STATE_IDLE as usize] as u64
        ]);
    }
    #[allow(deprecated)]
    unsafe {
        extern "C" {
            fn mach_port_deallocate(task: u32, name: u32) -> i32;
        }
        mach_port_deallocate(libc::mach_task_self(), host);
    }

    match command(
        "/bin/sh",
        vec![
            "-c".into(),
            "printf 'sampler=%s\n' $$; exec /bin/ps -axo pid=,ppid=,lstart=,rss=,time=,comm="
                .into(),
        ],
        directory,
    ) {
        Ok(text) => {
            let mut rows = Vec::new();
            let sampler = text
                .lines()
                .next()
                .and_then(|s| s.strip_prefix("sampler="))
                .and_then(|s| s.parse::<u64>().ok());
            for line in text.lines() {
                let v: Vec<_> = line.split_whitespace().collect();
                if v.len() < 10 {
                    continue;
                }
                let (Ok(pid), Ok(parent), Ok(rss)) = (
                    v[0].parse::<u64>(),
                    v[1].parse::<u64>(),
                    v[7].parse::<u64>(),
                ) else {
                    continue;
                };
                if Some(pid) == sampler {
                    continue;
                }
                let time: Vec<_> = v[8].split(':').collect();
                let cpu = time
                    .iter()
                    .try_fold(0.0, |n, x| x.parse::<f64>().ok().map(|v| n * 60.0 + v));
                rows.push(json!({"pid":pid,"parent_pid":parent,"identity":format!("{pid}:{}",v[2..7].join(" ")),"name":std::path::Path::new(&v[9..].join(" ")).file_name(),"rss_bytes":rss*1024,"cpu_seconds":cpu}));
            }
            value["processes"] = json!(rows);
        }
        Err(e) => errors.push(e),
    }
    let total = command(
        "/usr/sbin/sysctl",
        vec!["-n".into(), "hw.memsize".into()],
        directory,
    )
    .ok()
    .and_then(|s| s.trim().parse::<u64>().ok());
    let available = command("/usr/bin/vm_stat", vec![], directory)
        .ok()
        .and_then(|s| {
            let page = s
                .lines()
                .next()?
                .split("page size of ")
                .nth(1)?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?;
            let pages = s
                .lines()
                .filter(|l| {
                    l.starts_with("Pages free:")
                        || l.starts_with("Pages inactive:")
                        || l.starts_with("Pages speculative:")
                })
                .filter_map(|l| {
                    l.split_once(':')?
                        .1
                        .trim()
                        .trim_end_matches('.')
                        .parse::<u64>()
                        .ok()
                })
                .sum::<u64>();
            Some(pages * page)
        });
    value["system_memory"] = json!({"MemTotal":total,"MemAvailable":available});
    let path = CString::new(directory.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let mut info = MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), info.as_mut_ptr()) } == 0 {
        let info = unsafe { info.assume_init() };
        value["disk"] = json!({"total_bytes":(info.f_blocks as u64).saturating_mul(info.f_frsize as u64),"available_bytes":(info.f_bavail as u64).saturating_mul(info.f_frsize as u64)});
    }
    value["errors"] = json!(errors);
    Ok(value)
}
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn platform(_: &Path) -> Result<Value, String> {
    Ok(json!({"processes":[],"errors":["此平台尚无系统资源采集器"]}))
}

pub(crate) fn process_identity(directory: &Path, pid: u32) -> Result<Option<String>, String> {
    let value = platform(directory)?;
    if value["errors"].as_array().is_some_and(|v| !v.is_empty()) {
        return Err("无法完整核对原守护进程，保留现场".into());
    }
    Ok(value["processes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["pid"] == pid)
        .and_then(|p| p["identity"].as_str())
        .map(str::to_owned))
}
