//! Convert measured browser intervals to the existing candidate line report.
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    path: String,
    source: String,
    ranges: Vec<Range>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "camelCase")]
struct Range {
    start_offset: usize,
    end_offset: usize,
    count: u64,
}

// AM-CONTRACT BCV-02: 核对候选源码及浏览器 UTF-16 区间，再生成仓库相对路径的 LCOV。
pub(super) fn convert(raw: &str, checkout: &Path) -> Result<String, String> {
    let samples: Vec<Sample> = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    let root = checkout.canonicalize().map_err(|error| error.to_string())?;
    let mut files = BTreeMap::<String, (String, Vec<Option<bool>>)>::new();
    for mut sample in samples {
        let relative = Path::new(&sample.path);
        if relative.as_os_str().is_empty()
            || sample.path.contains(['\\', '\n', '\r', '\0'])
            || !relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err("浏览器覆盖源码须使用候选内相对路径".into());
        }
        let file = root.join(relative);
        if !file.is_file()
            || file.canonicalize().map_err(|error| error.to_string())? != file
            || fs::read(&file).map_err(|error| error.to_string())? != sample.source.as_bytes()
        {
            return Err(format!("浏览器加载的源码与候选不同：{}", sample.path));
        }
        let source: Vec<u16> = sample.source.encode_utf16().collect();
        let mut trace = vec![None; source.len()];
        sample.ranges.sort_by_key(|range| {
            std::cmp::Reverse(range.end_offset.saturating_sub(range.start_offset))
        });
        for range in sample.ranges {
            if range.start_offset >= range.end_offset || range.end_offset > source.len() {
                return Err(format!("浏览器覆盖区间无效：{}", sample.path));
            }
            trace[range.start_offset..range.end_offset].fill(Some(range.count > 0));
        }
        let (_, merged) = files
            .entry(sample.path)
            .or_insert_with(|| (sample.source, vec![None; trace.len()]));
        for (current, hit) in merged.iter_mut().zip(trace) {
            if let Some(hit) = hit {
                *current = Some(current.unwrap_or(false) || hit);
            }
        }
    }
    let mut lcov = String::new();
    use std::fmt::Write;
    for (path, (source, trace)) in files {
        let mut offset = 0;
        let mut lines = Vec::new();
        for (index, line) in source.split_inclusive('\n').enumerate() {
            let size = line.encode_utf16().count();
            let observations = line
                .encode_utf16()
                .zip(&trace[offset..offset + size])
                .filter_map(|(unit, hit)| {
                    (!char::from_u32(u32::from(unit)).is_some_and(char::is_whitespace))
                        .then_some(*hit)
                        .flatten()
                });
            offset += size;
            let mut observations = observations.peekable();
            if observations.peek().is_some() {
                let hit = observations.all(|covered| covered);
                lines.push((index + 1, hit));
            }
        }
        if lines.is_empty() {
            continue;
        }
        writeln!(lcov, "SF:{path}").unwrap();
        for (line, hit) in lines {
            writeln!(lcov, "DA:{line},{}", u8::from(hit)).unwrap();
        }
        lcov.push_str("end_of_record\n");
    }
    if lcov.is_empty() {
        return Err("缺少包含源码行的实际浏览器覆盖记录".into());
    }
    Ok(lcov)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_workflow::project_pipeline::edge_tests::Project;
    use serde_json::json;

    #[test]
    fn merges_intervals_and_rejects_invalid_or_unbound_sources() {
        let project = Project::new();
        let source = "😀xy\nuvw\n";
        fs::write(project.0.join("app.js"), source).unwrap();
        let sample = |path, text, ranges| json!({"path":path,"source":text,"ranges":ranges});
        let broad = json!({"startOffset":0,"endOffset":9,"count":1});
        let missed = json!({"startOffset":2,"endOffset":3,"count":0});
        let hit = json!({"startOffset":2,"endOffset":3,"count":1});
        let first = sample("app.js", source, vec![broad.clone(), missed]);
        let second = sample("app.js", source, vec![hit]);
        let report = convert(&json!([first.clone()]).to_string(), &project.0).unwrap();
        assert_eq!(report, "SF:app.js\nDA:1,0\nDA:2,1\nend_of_record\n");
        let report = convert(&json!([first, second]).to_string(), &project.0).unwrap();
        assert_eq!(report, "SF:app.js\nDA:1,1\nDA:2,1\nend_of_record\n");
        for (record, error) in [
            (sample("../app.js", source, vec![broad.clone()]), "相对路径"),
            (sample("app.js", "other", vec![broad]), "源码与候选不同"),
            (
                sample(
                    "app.js",
                    source,
                    vec![json!({"startOffset":3,"endOffset":12,"count":1})],
                ),
                "区间无效",
            ),
            (sample("app.js", source, vec![]), "缺少包含源码行"),
        ] {
            assert!(convert(&json!([record]).to_string(), &project.0)
                .unwrap_err()
                .contains(error));
        }
    }
}
