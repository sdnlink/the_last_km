// AM-CONTRACT F11: 输入UTF8源码字节与文件名；返回Result内的注释前后缀及固定字节偏移；保护BOM、完整shebang和语言声明；未知语法或非法布局返回Err(String)；不修改源码；验收：FIX1
// AM-CONTRACT F12: 输入源码字节与文件名；返回Result内的摘要及真实头部契约行Vec；只移除固定点连续合法契约块，其余字节及插入偏移绑定摘要；非法分隔符、续行或注释边界返回Err；无副作用；验收：FIX1
// AM-CONTRACT F13: 输入源码字节、文件名、函数编号及正文；返回Result内规范单行注释；拒绝空内容、嵌入换行、续行、终止符或编码注入；无I/O及源码写入；验收：FIX1
//! Exact source preservation around a bounded contract-comment header.
use serde_json::Value;
use std::path::Path;

fn layout(source: &[u8], name: &str) -> Result<(String, String, usize), String> {
    let text = std::str::from_utf8(source).map_err(|e| e.to_string())?;
    let extension = Path::new(name).extension().and_then(|v| v.to_str()).map(|s| format!(".{}", s.to_lowercase())).unwrap_or_default();
    let contract: Value = serde_json::from_str(crate::development_sequence::CONTRACT).expect("built-in contract");
    let styles = contract["comment_styles"].as_array().expect("built-in comment styles");
    let bom = usize::from(source.starts_with(&[0xef, 0xbb, 0xbf])) * 3;
    let first = text[bom..].split('\n').next().unwrap_or("");
    let mut selected = styles.iter().find(|style| style["extensions"].as_array().unwrap().iter().any(|value| value.as_str() == Some(extension.as_str())));
    if selected.is_none() && extension.is_empty() && first.starts_with("#!") {
        let words = shlex::split(&first[2..]).ok_or("源码 shebang 的解释器参数格式无效")?;
        let mut words = words.iter();
        let mut command = words.next().map(|s| Path::new(s).file_name().unwrap_or_default().to_string_lossy().to_lowercase()).unwrap_or_default();
        if command == "env" {
            let mut argument = words.next();
            if argument.is_some_and(|s| s == "-S") { argument = words.next(); }
            while argument.is_some_and(|s| s.contains('=') && !s.starts_with('-')) { argument = words.next(); }
            command = argument.map(|s| Path::new(s).file_name().unwrap_or_default().to_string_lossy().to_lowercase()).unwrap_or_default();
        }
        let interpreter = command.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        if contract["hash_interpreters"].as_array().unwrap().iter().any(|value| value.as_str() == Some(interpreter)) {
            selected = styles.iter().find(|style| style["prefix"] == "#");
        }
    }
    let style = selected.ok_or_else(|| format!("源码契约不支持该注释语法，请在框架阶段准备已支持的源码：{name}"))?;
    let mut offset = bom;
    if first.starts_with("#!") && !first.starts_with("#![") {
        offset = bom + text[bom..].find('\n').ok_or("源码 shebang 须为完整换行行")? + 1;
    }
    if [".py", ".pyi", ".rb"].contains(&extension.as_str()) {
        let coding = regex::Regex::new(r"^[ \t\x0c]*#.*?coding[:=][ \t]*[-_.a-zA-Z0-9]+").unwrap();
        let mut position = bom;
        for line in text[bom..].split_inclusive('\n').take(2) {
            position += line.len();
            if coding.is_match(line) {
                if !line.ends_with('\n') { return Err("源码编码声明须为完整换行行".into()); }
                offset = position;
            }
            if !(line.trim_start().starts_with('#') || line.trim().is_empty()) { break; }
        }
    }
    if let Some(opening) = style["opening"].as_str() {
        let opening_line = text[offset..].split('\n').next().unwrap_or("").trim();
        let valid = if opening == "<?php" { opening_line == opening } else { opening_line.starts_with("<?xml ") && opening_line.ends_with("?>") };
        if !valid { return Err("源码语言声明须独立成完整首行".into()); }
        offset += text[offset..].find('\n').ok_or("源码语言声明须独立成完整首行")? + 1;
    }
    Ok((style["prefix"].as_str().unwrap().into(), style["suffix"].as_str().unwrap().into(), offset))
}

pub(crate) fn inspect_contracts(source: &[u8], name: &str) -> Result<(String, Vec<String>), String> {
    let (prefix, suffix, offset) = layout(source, name)?;
    let text = std::str::from_utf8(source).map_err(|e| e.to_string())?;
    let start = format!("{prefix} AM-CONTRACT ");
    let mut position = offset;
    let mut lines = vec![];
    let coding = regex::Regex::new(r"coding[:=]\s*[-_.a-zA-Z0-9]+").unwrap();
    while text[position..].starts_with(&start) {
        let end = position + text[position..].find('\n').ok_or("契约注释须以换行结束")?;
        let line = text[position..end].strip_suffix('\r').unwrap_or(&text[position..end]);
        if !suffix.is_empty() && !line.ends_with(&suffix) { return Err("契约注释终止符不完整".into()); }
        let payload = &line[prefix.len() + 1..line.len() - suffix.len()];
        if payload.contains(['\0', '\r', '\n', '\u{85}', '\u{2028}', '\u{2029}'])
            || payload.trim_end().ends_with(['\\']) || payload.trim_end().ends_with("??/")
            || !suffix.is_empty() && payload.contains(suffix.trim())
            || prefix == "<!--" && payload.contains("--")
            || Path::new(name).extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("php")) && payload.contains("?>")
            || prefix == "#" && coding.is_match(payload)
        { return Err("契约注释不能包含换行、续行、注释终止符或编码声明".into()); }
        lines.push(line.into());
        position = end + 1;
    }
    let mut normalized = format!("{offset}\0").into_bytes();
    normalized.extend_from_slice(&source[..offset]);
    normalized.extend_from_slice(&source[position..]);
    Ok((crate::execution_evidence::digest(&normalized), lines))
}

pub(crate) fn marker(source: &[u8], name: &str, identifier: &str, comment: &str) -> Result<String, String> {
    let (prefix, suffix, offset) = layout(source, name)?;
    if identifier.trim().is_empty() || comment.trim().is_empty() { return Err("函数契约编号和正文不能为空".into()); }
    let result = format!("{prefix} AM-CONTRACT {identifier}: {comment}{suffix}");
    let mut candidate = source[..offset].to_vec();
    candidate.extend_from_slice(result.as_bytes()); candidate.push(b'\n'); candidate.extend_from_slice(&source[offset..]);
    if !inspect_contracts(&candidate, name)?.1.contains(&result) { return Err("契约注释不能占用语言声明或跨越多行".into()); }
    Ok(result)
}

#[cfg(test)]
#[path = "source_contracts_tests.rs"]
mod tests;
