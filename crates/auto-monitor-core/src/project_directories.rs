//! A bounded, incremental index for the folder picker.
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, ReadDir},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const MAX_PATHS: usize = 100_000;
const MAX_ROOTS: usize = 4;
const MAX_RESULTS: usize = 60;

struct Index {
    started: Instant,
    pending: VecDeque<PathBuf>,
    reading: Option<ReadDir>,
    directories: Vec<(String, PathBuf)>,
}

fn folded(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

impl Index {
    fn new(root: &Path) -> Self {
        Self {
            started: Instant::now(),
            pending: VecDeque::from([root.to_path_buf()]),
            reading: None,
            directories: vec![(
                folded(&crate::paths::external_path(root).to_string_lossy()),
                root.to_path_buf(),
            )],
        }
    }

    fn scan(&mut self) {
        let end = Instant::now() + Duration::from_millis(80);
        for _ in 0..2048 {
            if Instant::now() >= end || self.directories.len() >= MAX_PATHS {
                break;
            }
            if self.reading.is_none() {
                let Some(next) = self.pending.pop_front() else {
                    break;
                };
                self.reading = fs::read_dir(next).ok();
            }
            let entry = self.reading.as_mut().and_then(Iterator::next);
            let Some(entry) = entry else {
                self.reading = None;
                continue;
            };
            let Ok(entry) = entry else { continue };
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let name = entry.file_name();
            if [
                ".git",
                "node_modules",
                "target",
                "__pycache__",
                ".worker-cache",
            ]
            .iter()
            .any(|skip| name == *skip)
            {
                continue;
            }
            let path = entry.path();
            self.directories.push((
                folded(&crate::paths::external_path(&path).to_string_lossy()),
                path.clone(),
            ));
            self.pending.push_back(path);
        }
    }
}

pub(crate) fn search(payload: &Value) -> Result<Value, String> {
    let root = payload["path"]
        .as_str()
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or("搜索范围须为绝对目录")?
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !root.is_dir() {
        return Err("请选择要搜索的目录".into());
    }
    let query = payload["query"]
        .as_str()
        .filter(|query| !query.trim().is_empty() && query.len() <= 512)
        .ok_or("请输入 1–512 字节的目录名或路径片段")?;
    static INDEXES: OnceLock<Mutex<BTreeMap<PathBuf, Index>>> = OnceLock::new();
    let mut indexes = INDEXES
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "无法读取目录索引")?;
    if payload["refresh"] == true {
        indexes.remove(&root);
    }
    if !indexes.contains_key(&root) && indexes.len() >= MAX_ROOTS {
        if let Some(first) = indexes
            .iter()
            .min_by_key(|(_, entry)| entry.started)
            .map(|(root, _)| root.clone())
        {
            indexes.remove(&first);
        }
    }
    let index = indexes
        .entry(root.clone())
        .or_insert_with(|| Index::new(&root));
    index.scan();
    let query = folded(query.trim());
    let words: Vec<_> = query.split_whitespace().collect();
    let mut hits: Vec<_> = index
        .directories
        .iter()
        .filter_map(|(normalized, path)| {
            if !words.iter().all(|word| normalized.contains(word)) {
                return None;
            }
            let name = normalized.rsplit('/').next().unwrap_or(normalized);
            let rank = if name == query {
                0
            } else if name.starts_with(&query) {
                1
            } else if name.contains(&query) {
                2
            } else {
                3
            };
            Some((rank, name, normalized, path))
        })
        .collect();
    if hits.len() > MAX_RESULTS {
        hits.select_nth_unstable(MAX_RESULTS);
        hits.truncate(MAX_RESULTS);
    }
    hits.sort_unstable();
    let limit = index.directories.len() >= MAX_PATHS;
    Ok(
        json!({"root":root,"indexing": !limit && (index.reading.is_some() || !index.pending.is_empty()),
        "limited":limit,"indexed":index.directories.len(),"directories":hits.into_iter()
            .map(|(_, _, _, path)|json!({"name":path.file_name().map(|name|name.to_string_lossy()),"path":crate::paths::external_path(path)})).collect::<Vec<_>>() }),
    )
}

pub(crate) fn open(path: &Path) -> Result<(), String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("无法打开目录：{error}"))?;
    if !path.is_dir() {
        return Err("任务目录已不存在".into());
    }
    #[cfg(target_os = "linux")]
    let mut command = crate::execution::background_command("xdg-open");
    #[cfg(target_os = "macos")]
    let mut command = crate::execution::background_command("open");
    #[cfg(windows)]
    let mut command = crate::execution::background_command("explorer.exe");
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    return Err("当前平台不支持打开文件管理器".into());
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    {
        crate::execution::restore_desktop_environment(&mut command);
        let mut child = command
            .arg(crate::paths::external_path(&path))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|error| format!("无法启动文件管理器：{error}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}
