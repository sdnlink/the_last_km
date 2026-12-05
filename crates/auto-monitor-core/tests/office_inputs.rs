use auto_monitor_core::attachments::extract;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn archive(extension: &str, entries: &[(&str, &str)]) -> (Fixture, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "native-office-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    let path = root.join(format!("requirements.{extension}"));
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, text) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    (Fixture(root), path)
}
#[test]
fn word_paragraphs_and_entities_are_extracted_without_an_external_runtime() {
    let (_root, path) = archive(
        "docx",
        &[(
            "word/document.xml",
            r#"<w:document xmlns:w="urn:word"><w:p><w:r><w:t>创建 A&amp;B 任务</w:t></w:r></w:p><w:p><w:r><w:t>暂停与恢复</w:t></w:r></w:p></w:document>"#,
        )],
    );
    let text = extract(&path).unwrap();
    assert!(text.contains("创建 A&B 任务\n暂停与恢复"), "{text}");
}
#[test]
fn spreadsheets_resolve_shared_strings_and_numeric_cells() {
    let (_root, path) = archive(
        "xlsx",
        &[
            (
                "xl/sharedStrings.xml",
                r#"<sst><si><t>要求</t></si><si><t>恢复检查点</t></si></sst>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData><row><c r="A1" t="s"><v>0</v></c><c r="B1"><v>20</v></c></row><row><c r="A2" t="s"><v>1</v></c></row></sheetData></worksheet>"#,
            ),
        ],
    );
    let text = extract(&path).unwrap();
    assert!(text.contains("要求\t20\n恢复检查点"), "{text}");
}
#[test]
fn office_external_entities_are_rejected() {
    let (_root, path) = archive(
        "docx",
        &[(
            "word/document.xml",
            r#"<!DOCTYPE doc [<!ENTITY external SYSTEM "file:///etc/passwd">]><doc><p><t>&external;</t></p></doc>"#,
        )],
    );
    assert!(extract(&path).unwrap_err().contains("外部实体"));
}
