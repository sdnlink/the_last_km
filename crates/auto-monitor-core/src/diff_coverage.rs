use super::{err, git_output};
use crate::workflow_contract::{DiffCoverage, Requirement};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    ops::Range,
    path::{Component, Path},
};

const MAX_DETAIL_ROWS: usize = 40;

pub(super) type ChangedLines = BTreeMap<String, Vec<Range<u64>>>;
pub(super) type LineHits = BTreeMap<String, BTreeMap<u64, bool>>;

pub(super) fn changed_lines(
    workspace: &Path,
    base: &str,
    candidate: &str,
    requirements: &[Requirement],
    additional_paths: &[String],
) -> Result<ChangedLines, String> {
    let paths: BTreeSet<&str> = requirements
        .iter()
        .filter_map(|row| row.diff_coverage.as_ref())
        .flat_map(|rule| rule.paths.iter().map(String::as_str))
        .chain(additional_paths.iter().map(String::as_str))
        .collect();
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let files = git_output(
        workspace,
        &[
            "diff",
            "--name-status",
            "-z",
            "--find-renames",
            "--diff-filter=AMRT",
            base,
            candidate,
            "--",
        ],
    )?;
    let mut lines = BTreeMap::new();
    let mut entries = files.split_terminator('\0');
    while let Some(status) = entries.next() {
        let old = entries.next().ok_or("Git 未返回完整的改动文件记录")?;
        let file = if status.starts_with('R') {
            entries.next().ok_or("Git 未返回重命名后的文件路径")?
        } else {
            old
        };
        if !paths.iter().any(|path| within(file, path)) {
            continue;
        }
        let mut args = vec![
            "--literal-pathspecs",
            "diff",
            "--unified=0",
            "--inter-hunk-context=0",
            "--diff-algorithm=myers",
            "--no-indent-heuristic",
            "--find-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            base,
            candidate,
            "--",
            old,
        ];
        if file != old {
            args.push(file);
        }
        let patch = git_output(workspace, &args)?;
        let mut ranges = Vec::new();
        for line in patch.lines().filter(|line| line.starts_with("@@ ")) {
            let range =
                parse_hunk(line).ok_or_else(|| format!("Git 未返回有效的候选行范围：{file}"))?;
            if !range.is_empty() {
                ranges.push(range);
            }
        }
        if !ranges.is_empty() {
            lines.insert(file.to_owned(), ranges);
        }
    }
    Ok(lines)
}

fn parse_hunk(header: &str) -> Option<Range<u64>> {
    let added = header
        .strip_prefix("@@ ")?
        .split_ascii_whitespace()
        .nth(1)?
        .strip_prefix('+')?;
    let (start, length) = added.split_once(',').unwrap_or((added, "1"));
    let start: u64 = start.parse().ok()?;
    let count: u64 = length.parse().ok()?;
    Some(start..start.checked_add(count)?)
}

fn within(file: &str, path: &str) -> bool {
    file == path
        || file
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('/'))
}

// AM-CONTRACT NCC-05: 读取控制器采集的报告，核对来源和原文件摘要。
pub(super) fn read_report(
    output: &Value,
    checkout: &Path,
    changed: &ChangedLines,
    max_bytes: usize,
) -> Result<LineHits, String> {
    if output["passed"] != true {
        return Err("覆盖率检查命令失败或输出超限".into());
    }
    let provenance = &output["coverage_provenance"];
    if !matches!(provenance["kind"].as_str(), Some("coordinator_llvm" | "coordinator_node" | "coordinator_python" | "coordinator_browser")) {
        return Err(output["coverage_error"]
            .as_str()
            .unwrap_or("缺少受控采集来源，不能信任 stdout 自报覆盖率")
            .into());
    }
    if let Some(reason) = provenance["error"].as_str() {
        return Err(reason.into());
    }
    let path = provenance["report"]
        .as_str()
        .ok_or("缺少控制器采集的 LCOV")?;
    if crate::execution_evidence::file_hash(Path::new(path))? != provenance["report_sha256"] {
        return Err("控制器覆盖率报告摘要不符".into());
    }
    let mut report = String::new();
    File::open(path)
        .map_err(err)?
        .take(max_bytes as u64 + 1)
        .read_to_string(&mut report)
        .map_err(err)?;
    if report.len() > max_bytes {
        return Err("LCOV 标准输出超过配置的输出上限".into());
    }
    parse_report(&report, checkout, changed)
}

fn source_path(path: &str, checkout: &Path) -> Option<String> {
    let path = Path::new(path);
    let relative = if path.is_absolute() {
        path.strip_prefix(checkout).ok()?
    } else {
        path
    };
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

fn parse_report(report: &str, checkout: &Path, changed: &ChangedLines) -> Result<LineHits, String> {
    let mut result = BTreeMap::new();
    let mut file = None;
    let mut in_record = false;
    let mut records = 0;
    for line in report.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            if in_record {
                return Err("LCOV 文件记录缺少 end_of_record".into());
            }
            in_record = true;
            file = source_path(path, checkout).filter(|source| changed.contains_key(source));
        } else if line == "end_of_record" && in_record {
            file = None;
            in_record = false;
            records += 1;
        } else if let Some(data) = line.strip_prefix("DA:") {
            if !in_record {
                return Err("LCOV 行命中记录缺少所属文件".into());
            }
            let Some(file) = &file else { continue };
            let mut fields = data.split(',');
            let line = fields
                .next()
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|line| *line > 0);
            let hits = fields.next().and_then(|value| value.parse::<u64>().ok());
            let (line, hits) = line
                .zip(hits)
                .ok_or_else(|| format!("LCOV 行命中记录无效：{file}"))?;
            let covered = result
                .entry(file.clone())
                .or_insert_with(BTreeMap::new)
                .entry(line)
                .or_insert(false);
            *covered |= hits > 0;
        }
    }
    if in_record || records == 0 {
        return Err("缺少完整的 LCOV 文件记录".into());
    }
    Ok(result)
}

pub(super) fn evaluate(
    requirement_id: &str,
    rule: &DiffCoverage,
    changed: &ChangedLines,
    report: &Result<LineHits, String>,
    stdout: &Value,
) -> Value {
    let mut result = json!({
        "check_id": format!("diff-coverage:{requirement_id}"),
        "ref_requirement": requirement_id,
        "coverage_check_id": rule.check_id,
        "minimum_percent": rule.minimum_percent,
        "lcov_stdout": stdout,
    });
    let files: Vec<_> = changed
        .iter()
        .filter(|(file, _)| rule.paths.iter().any(|path| within(file, path)))
        .collect();
    if files.is_empty() {
        result["passed"] = json!(true);
        result["detail"] = json!("本轮在冻结的覆盖范围内没有新增或修改行");
        return result;
    }
    let hits = match report {
        Ok(hits) => hits,
        Err(reason) => {
            result["passed"] = json!(false);
            result["detail"] = json!(reason);
            return result;
        }
    };
    let mut total = 0u64;
    let mut covered = 0u64;
    let mut missing = 0usize;
    let mut unreported = Vec::new();
    let mut uncovered = Vec::new();
    for (file, ranges) in files {
        let Some(hits) = hits.get(file.as_str()) else {
            missing += 1;
            if unreported.len() < MAX_DETAIL_ROWS {
                unreported.push(file);
            }
            continue;
        };
        for range in ranges {
            for (&line, &hit) in hits.range(range.clone()) {
                total += 1;
                if hit {
                    covered += 1;
                } else if uncovered.len() < MAX_DETAIL_ROWS {
                    uncovered.push(json!({"path":file,"line":line}));
                }
            }
        }
    }
    let passed =
        missing == 0 && total > 0 && covered * 100 >= total * u64::from(rule.minimum_percent);
    let detail = if missing > 0 {
        format!("LCOV 缺少 {missing} 个改动文件的行覆盖记录")
    } else if total == 0 {
        "冻结范围内有改动，LCOV 未标出任何改动行的可执行记录".into()
    } else {
        format!(
            "新增和修改的可执行行覆盖 {covered}/{total}，要求至少 {}%",
            rule.minimum_percent
        )
    };
    result["passed"] = json!(passed);
    result["detail"] = json!(detail);
    result["changed_executable_lines"] = json!(total);
    result["covered_lines"] = json!(covered);
    result["unreported_file_count"] = json!(missing);
    result["unreported_files"] = json!(unreported);
    result["uncovered_lines"] = json!(uncovered);
    result
}
