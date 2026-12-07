//! Static project previews use a separate loopback origin, never the console origin.
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
pub struct Preview {
    pub url: String,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
pub fn open(url: &str) -> Result<(), String> {
    if !url.starts_with("http://127.0.0.1:") || !url.ends_with('/') {
        return Err("预览地址不是已登记的回环地址".into());
    }
    #[cfg(target_os = "linux")]
    let mut command = crate::execution::background_command("xdg-open");
    #[cfg(target_os = "macos")]
    let mut command = crate::execution::background_command("open");
    #[cfg(windows)]
    let mut command = {
        let mut command = crate::execution::background_command("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    crate::execution::restore_desktop_environment(&mut command);
    let mut child = command
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("无法打开系统浏览器：{e}"))?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
pub fn start(root: &Path) -> Result<Preview, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if !root.is_dir() {
        return Err("预览目录不存在".into());
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let authority = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .to_string();
    let url = format!("http://{authority}/");
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let thread = thread::spawn(move || {
        while !stopping.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = serve(&mut stream, &root, &authority);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(25))
                }
                Err(_) => break,
            }
        }
    });
    Ok(Preview {
        url,
        stop,
        thread: Some(thread),
    })
}
fn serve(stream: &mut TcpStream, root: &Path, authority: &str) -> Result<(), String> {
    // BSD/macOS accepted sockets can inherit the listener's nonblocking mode.
    // Read timeouts apply only after explicitly restoring blocking reads.
    stream.set_nonblocking(false).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let count = stream.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            return Ok(());
        }
        bytes.extend_from_slice(&buffer[..count]);
        if bytes.windows(4).any(|part| part == b"\r\n\r\n") {
            break;
        }
        if bytes.len() > 8192 {
            return response(stream, 431, "text/plain", b"request headers too large");
        }
    }
    let request = String::from_utf8(bytes).map_err(|_| "请求不是 UTF-8")?;
    let mut lines = request.lines();
    let mut first = lines.next().unwrap_or("").split_whitespace();
    if first.next() != Some("GET") {
        return response(stream, 405, "text/plain", b"GET only");
    }
    let target = first.next().unwrap_or("").split('?').next().unwrap_or("");
    let host = lines.find_map(|line| {
        line.split_once(':')
            .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
            .map(|(_, value)| value.trim())
    });
    if host != Some(authority) {
        return response(stream, 403, "text/plain", b"invalid preview host");
    }
    let path = decode(target)?;
    if !path.starts_with('/')
        || path.contains(['\\', '\0'])
        || path.split('/').any(|part| part.starts_with('.'))
    {
        return response(stream, 403, "text/plain", b"path denied");
    }
    let mut file = root.join(path.trim_start_matches('/'));
    if file.is_dir() {
        file = file.join("index.html");
    }
    let canonical = match file.canonicalize() {
        Ok(path) if path.starts_with(root) && path.is_file() => path,
        _ => return response(stream, 404, "text/plain", b"not found"),
    };
    let kind = match canonical
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => return response(stream, 403, "text/plain", b"file type denied"),
    };
    if fs::metadata(&canonical).map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024 {
        return response(stream, 413, "text/plain", b"preview asset exceeds 16 MiB");
    }
    response(
        stream,
        200,
        kind,
        &fs::read(canonical).map_err(|e| e.to_string())?,
    )
}
fn response(stream: &mut TcpStream, status: u16, kind: &str, body: &[u8]) -> Result<(), String> {
    write!(stream,"HTTP/1.1 {status} Preview\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n\r\n",body.len()).and_then(|_|stream.write_all(body)).map_err(|e|e.to_string())
}
fn decode(value: &str) -> Result<String, String> {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let encoded = bytes.get(index + 1..index + 3).ok_or("URL 编码无效")?;
            let number = std::str::from_utf8(encoded)
                .ok()
                .and_then(|s| u8::from_str_radix(s, 16).ok())
                .ok_or("URL 编码无效")?;
            out.push(number);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "URL 编码无效".into())
}
pub fn project_root(project: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative = Path::new(relative);
    if relative.is_absolute()
        || relative
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("预览目录须为项目内相对路径".into());
    }
    let project = project.canonicalize().map_err(|e| e.to_string())?;
    let root = project
        .join(relative)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !root.starts_with(project) {
        return Err("预览目录越出当前项目".into());
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_nonblocking_socket_receives_fragmented_headers() {
        let root = std::env::temp_dir().join(format!(
            "preview-fragments-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("index.html"), "fragmented preview").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let mut client = TcpStream::connect(&authority).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let (ready, connected) = std::sync::mpsc::channel();
        let source = root.canonicalize().unwrap();
        let host = authority.clone();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket.set_nonblocking(true).unwrap();
            ready.send(()).unwrap();
            serve(&mut socket, &source, &host)
        });
        connected.recv_timeout(Duration::from_secs(3)).unwrap();
        client.write_all(b"GET / HTTP/1.1\r\n").unwrap();
        thread::sleep(Duration::from_millis(100));
        let written = client.write_all(format!("Host: {authority}\r\n\r\n").as_bytes());
        let mut response = String::new();
        let received = client.read_to_string(&mut response);
        let served = server.join().unwrap();
        fs::remove_dir_all(root).unwrap();
        written.unwrap();
        received.unwrap();
        served.unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        assert!(response.ends_with("fragmented preview"));
    }
}
