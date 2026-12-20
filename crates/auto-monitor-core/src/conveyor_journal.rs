// AM-CONTRACT FLOW-28: 只读访问孤立历史目录。 验收 FLOW4。
// AM-CONTRACT CV-12: 按连续编号重放完整原始信封并识别重复、日志损坏。
// AM-CONTRACT CV-13: 锁内读取稳定消息日志，重建状态及队列。
use super::{Destination, Message, Role, Status, Verdict};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufRead, BufReader, ErrorKind},
    path::Path,
};

#[derive(Deserialize)]
struct Entry {
    version: u8,
    actor: Role,
    raw: String,
    #[serde(default)]
    escalation: Option<String>,
}

fn replay(directory: &Path) -> Result<(Status, BTreeMap<String, Entry>), String> {
    let jsonl = directory.join("messages.jsonl");
    if jsonl.try_exists().map_err(|error| error.to_string())? {
        return replay_jsonl(&jsonl).map(|(state, entries, _)| (state, entries));
    }
    let mut files = Vec::new();
    for file in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let path = file.map_err(|error| error.to_string())?.path();
        if path.extension().is_some_and(|ext| ext == "json") {
            files.push(path);
        }
    }
    files.sort_unstable();
    let mut state = Status::default();
    let mut entries = BTreeMap::new();
    for (index, path) in files.into_iter().enumerate() {
        let name = format!("{:020}.json", index + 1);
        if path.file_name().is_none_or(|value| value != name.as_str()) {
            return Err(format!(
                "日志序号缺失或非法，应为 {name}，实际为 {}",
                path.display()
            ));
        }
        let mut replay_entry = || -> Result<(String, Entry), String> {
            let file = File::open(&path).map_err(|error| error.to_string())?;
            let entry: Entry = serde_json::from_reader(file).map_err(|error| error.to_string())?;
            if entry.version != 1 {
                return Err("不支持的日志版本".into());
            }
            let report = super::message(&entry.raw)?;
            if entries.contains_key(&report.msg_id) {
                return Err("重复的 msg_id".into());
            }
            apply_entry(&mut state, &report, &entry)?;
            Ok((report.msg_id, entry))
        };
        let (id, entry) = replay_entry().map_err(|error| format!("{}：{error}", path.display()))?;
        entries.insert(id, entry);
    }
    Ok((state, entries))
}

// AM-CONTRACT STRICT2: 只重放以换行提交的日志行，返回最后一个完整消息的字节边界。
fn replay_jsonl(path: &Path) -> Result<(Status, BTreeMap<String, Entry>, u64), String> {
    let mut reader = BufReader::new(File::open(path).map_err(|error| error.to_string())?);
    let mut state = Status::default();
    let mut entries = BTreeMap::new();
    let mut committed = 0;
    let mut line = Vec::new();
    loop {
        line.clear();
        let length = reader
            .read_until(b'\n', &mut line)
            .map_err(|error| error.to_string())?;
        if line.last() != Some(&b'\n') {
            break;
        }
        let number = entries.len() + 1;
        let error = |detail: String| format!("{}:{number}：{detail}", path.display());
        let entry: Entry = serde_json::from_slice(&line).map_err(|err| error(err.to_string()))?;
        let report = super::message(&entry.raw).map_err(error)?;
        if entry.version != 1
            || report.schema_version != Some(1)
            || entries.contains_key(&report.msg_id)
        {
            return Err(error("日志版本无效或 msg_id 重复".into()));
        }
        apply_entry(&mut state, &report, &entry).map_err(error)?;
        entries.insert(report.msg_id, entry);
        committed += length as u64;
    }
    Ok((state, entries, committed))
}

// AM-CONTRACT STRICT2: 用同一转换消费实际落盘的发送方决定，重放不重新评估上限。
fn apply_entry(state: &mut Status, report: &Message, entry: &Entry) -> Result<(), String> {
    if entry.escalation.is_some() {
        let mut escalated = report.clone();
        escalated.verdict = Verdict::Escalate;
        escalated.to = Destination(Some(Role::Referee));
        super::apply(state, &escalated, entry.actor)?;
    } else {
        super::apply(state, report, entry.actor)?;
    }
    state.count_rejection(report);
    Ok(())
}

pub(super) fn read(directory: &Path) -> Result<Status, String> {
    if !directory.try_exists().map_err(|error| error.to_string())? {
        return Ok(Status::default());
    }
    let _lock = match File::open(directory.join(".lock")) {
        Ok(file) => {
            file.lock_shared().map_err(|error| error.to_string())?;
            Some(file)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error.to_string()),
    };
    replay(directory).map(|(state, _)| state)
}
