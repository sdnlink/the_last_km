use auto_monitor_core::native_preview::{project_root, start};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::Path,
};
fn get(url: &str, path: &str, host: Option<&str>) -> String {
    let authority = url.trim_start_matches("http://").trim_end_matches('/');
    let mut stream = TcpStream::connect(authority).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
        host.unwrap_or(authority)
    )
    .unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    out
}
#[test]
fn preview_serves_project_on_separate_origin_and_rejects_traversal_and_bad_host() {
    let root = std::env::temp_dir().join(format!("native-preview-{}", std::process::id()));
    fs::create_dir_all(root.join("web")).unwrap();
    fs::write(root.join("web/index.html"), "<h1>actual preview</h1>").unwrap();
    fs::write(root.join("secret.json"), "private").unwrap();
    let preview = start(&project_root(&root, "web").unwrap()).unwrap();
    assert!(get(&preview.url, "/", None).ends_with("<h1>actual preview</h1>"));
    assert!(get(&preview.url, "/%2e%2e/secret.json", None).starts_with("HTTP/1.1 403"));
    assert!(get(&preview.url, "/", Some("evil.invalid")).starts_with("HTTP/1.1 403"));
    assert!(project_root(&root, "../").is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("secret.json"), root.join("web/escape.json")).unwrap();
        assert!(get(&preview.url, "/escape.json", None).starts_with("HTTP/1.1 404"));
    }
    let address = preview
        .url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_owned();
    drop(preview);
    assert!(TcpStream::connect(address).is_err());
    fs::remove_dir_all(Path::new(&root)).unwrap();
}
