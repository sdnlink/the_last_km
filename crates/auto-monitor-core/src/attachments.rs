//! Content-addressed requirement inputs; extraction never executes document macros.
use crate::execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts};
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
// Read the supported Office parts and report unreadable ZIP metadata.
fn office_text(path: &Path, extension: &str) -> Result<String, String> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(fs::File::open(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut total = 0u64;
    let mut parts = std::collections::BTreeMap::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index).map_err(|e| e.to_string())?;
        total = total.saturating_add(file.size());
        if total > 32 * 1024 * 1024 {
            return Err("文档解压后超过 32 MiB".into());
        }
        let name = file.name().map_err(|e| e.to_string())?.into_owned();
        let relevant = match extension {
            "docx" => {
                name == "word/document.xml"
                    || (name.starts_with("word/header") || name.starts_with("word/footer"))
                        && name.ends_with(".xml")
            }
            "pptx" => name.starts_with("ppt/slides/slide") && name.ends_with(".xml"),
            _ => {
                name == "xl/sharedStrings.xml"
                    || name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml")
            }
        };
        if relevant {
            let mut text = String::new();
            file.take(32 * 1024 * 1024 + 1)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            if text.len() > 32 * 1024 * 1024 {
                return Err("文档实际解压内容超限".into());
            }
            parts.insert(name, text);
        }
    }
    if parts.is_empty() {
        return Err("文档未包含可识别的 Office 正文".into());
    }
    let mut shared = Vec::new();
    if let Some(xml) = parts.get("xl/sharedStrings.xml") {
        shared = parse_office_xml(xml, &[], true)?;
    }
    let mut output = String::new();
    for (name, xml) in &parts {
        if name == "xl/sharedStrings.xml" {
            continue;
        }
        output.push_str(name);
        output.push('\n');
        output.push_str(&parse_office_xml(xml, &shared, false)?.join("\n"));
        output.push('\n');
        if output.len() > 256 * 1024 {
            break;
        }
    }
    Ok(output.chars().take(64 * 1024).collect())
}
fn parse_office_xml(
    xml: &str,
    shared: &[String],
    shared_document: bool,
) -> Result<Vec<String>, String> {
    use quick_xml::{events::Event, Reader};
    let mut reader = Reader::from_str(xml);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut reading = false;
    let mut shared_cell = false;
    let mut cell = String::new();
    let mut in_cell = false;
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(event) => match event.local_name().as_ref() {
                "t" | "v" => reading = true,
                "c" => {
                    in_cell = true;
                    cell.clear();
                    shared_cell = false;
                    for attr in event.attributes() {
                        let attr = attr.map_err(|e| e.to_string())?;
                        if attr.key.as_ref() == "t" && attr.value.as_ref() == "s" {
                            shared_cell = true;
                        }
                    }
                }
                _ => {}
            },
            Event::Text(text) if reading => {
                let decoded = text.xml10_content();
                let text = quick_xml::escape::unescape(&decoded).map_err(|e| e.to_string())?;
                if in_cell {
                    cell.push_str(&text);
                } else {
                    current.push_str(&text);
                }
            }
            Event::GeneralRef(reference) if reading => {
                let name: &str = reference.as_ref();
                let escaped = format!("&{name};");
                let text = quick_xml::escape::unescape(&escaped).map_err(|e| e.to_string())?;
                if in_cell {
                    cell.push_str(&text);
                } else {
                    current.push_str(&text);
                }
            }
            Event::End(event) => match event.local_name().as_ref() {
                "t" | "v" => reading = false,
                "c" => {
                    if !current.is_empty() {
                        current.push('\t');
                    }
                    if shared_cell {
                        let index = cell
                            .parse::<usize>()
                            .map_err(|_| "工作表的共享字符串编号无效")?;
                        current.push_str(shared.get(index).ok_or("工作表共享字符串编号越界")?);
                    } else {
                        current.push_str(&cell);
                    }
                    in_cell = false;
                }
                "p" | "row" => {
                    if !current.is_empty() {
                        lines.push(std::mem::take(&mut current));
                    }
                }
                "si" if shared_document => {
                    lines.push(std::mem::take(&mut current));
                }
                _ => {}
            },
            Event::DocType(_) => return Err("Office XML 不允许文档类型和外部实体".into()),
            Event::Eof => break,
            _ => {}
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    Ok(lines)
}

pub fn upload(directory: &Path, input: &Value) -> Result<Value, String> {
    let name = input["name"]
        .as_str()
        .filter(|v| {
            !v.is_empty()
                && v.len() <= 255
                && !v.contains(['/', '\\', '\0'])
                && *v != "."
                && *v != ".."
        })
        .ok_or("附件名称无效")?;
    let encoded = input["base64"]
        .as_str()
        .filter(|s| s.len() <= 14 * 1024 * 1024)
        .ok_or("附件内容为空或超过 10 MiB")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| "附件 base64 编码无效")?;
    if bytes.is_empty() || bytes.len() > 10 * 1024 * 1024 {
        return Err("附件须为 1 字节到 10 MiB".into());
    }
    let extension = Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ![
        "txt", "md", "json", "csv", "log", "pdf", "docx", "xlsx", "pptx", "png", "jpg", "jpeg",
        "webp",
    ]
    .contains(&extension.as_str())
    {
        return Err("支持图片、PDF、Office 和文本附件".into());
    }
    let valid = match extension.as_str() {
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
        "webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        "pdf" => bytes.starts_with(b"%PDF-"),
        "docx" | "xlsx" | "pptx" => bytes.starts_with(b"PK\x03\x04"),
        _ => std::str::from_utf8(&bytes).is_ok(),
    };
    if !valid {
        return Err("附件实际内容与文件类型不匹配，文本须使用 UTF-8".into());
    }
    let hash = hash(&bytes);
    let id = format!("{hash}.{extension}");
    let root = directory.join("attachments");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let path = root.join(&id);
    if path.is_symlink() {
        return Err("附件目录存在无效链接".into());
    }
    if !path.exists() {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
    }
    Ok(json!({"id":id,"name":name,"bytes":bytes.len(),"sha256":hash}))
}
pub fn resolve(directory: &Path, id: &str) -> Result<PathBuf, String> {
    let (hash, extension) = id.split_once('.').ok_or("附件编号无效")?;
    if hash.len() != 64
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        || extension.is_empty()
        || !extension.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err("附件编号无效".into());
    }
    let path = directory.join("attachments").join(id);
    if path.is_symlink() {
        return Err("附件不可为符号链接".into());
    }
    let bytes = fs::read(&path).map_err(|e| e.to_string())?;
    if self::hash(&bytes) != hash {
        return Err("附件原始内容已变化".into());
    }
    Ok(path)
}
pub fn extract(path: &Path) -> Result<String, String> {
    let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("");
    if ["txt", "md", "json", "csv", "log"].contains(&ext) {
        let text = String::from_utf8(fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|_| "文本附件不是 UTF-8")?;
        return Ok(text.chars().take(64 * 1024).collect());
    }
    if ["docx", "xlsx", "pptx"].contains(&ext) {
        return office_text(path, ext);
    }
    if ext != "pdf" {
        return Ok(String::new());
    }
    let program = "pdftotext";
    let args = vec![path.to_string_lossy().into_owned(), "-".into()];
    let request = ExecutionRequest {
        program: program.into(),
        args: args.into_iter().map(Into::into).collect(),
        cwd: path.parent().unwrap().into(),
        environment: vec![],
    };
    let stop = || false;
    let result = run_with_limits(
        &request,
        ExecutionTimeouts {
            turn_timeout: Duration::from_secs(20),
            idle_timeout: Duration::from_secs(10),
        }
        .with_stop_request(&stop)
        .with_output_limit(1024 * 1024),
        |_| {},
    )
    .map_err(|e| e.to_string())?;
    if !result.status.success() || result.interruption.is_some() {
        return Err(format!(
            "文档提取失败：{}，原始附件仍保留",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    let text = String::from_utf8_lossy(&result.stdout);
    let mut output = String::new();
    let mut tag = false;
    for ch in text.chars() {
        match ch {
            '<' if ext != "pdf" => {
                tag = true;
                output.push(' ');
            }
            '>' if ext != "pdf" => tag = false,
            _ if !tag => output.push(ch),
            _ => {}
        }
    }
    Ok(output.chars().take(64 * 1024).collect())
}
