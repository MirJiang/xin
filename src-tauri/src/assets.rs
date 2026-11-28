//! 本地资源服务：把"已接入的外部文件"只读地喂给 webview。
//!
//! 为什么不用 `convertFileSrc`（asset 协议）：Tauri 的 asset 协议要在
//! `tauri.conf.json` 里额外开 `app.security.assetProtocol` 并配 scope，
//! 而且拿不到 Range 分段（视频拖动、PDF 分页都难受）。
//!
//! 这里用一条更可控的通道：
//! - 只听 `127.0.0.1` 的随机端口；
//! - 每次启动生成一次随机 token，URL 带 `?t=`；
//! - 只认 **id**，不认路径（路径 → 文件由 `ext.rs` 在接入时登记进来）；
//! - 支持 `Range`，大文件边读边发，不整块读进内存。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};

/// 已授权的 id → 真实路径
fn grants() -> &'static Mutex<HashMap<i64, PathBuf>> {
    static G: OnceLock<Mutex<HashMap<i64, PathBuf>>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn grant(id: i64, path: PathBuf) {
    if let Ok(mut m) = grants().lock() {
        m.insert(id, path);
    }
}

pub fn revoke(id: i64) {
    if let Ok(mut m) = grants().lock() {
        m.remove(&id);
    }
}

fn granted_path(id: i64) -> Option<PathBuf> {
    grants().lock().ok()?.get(&id).cloned()
}

/// 当前工作区根目录（附件/封面走 `/attach/<相对路径>`）。
/// 由 `Core::open_workspace` 写入，所以换工作区后自动跟着变。
fn workspace_cell() -> &'static Mutex<Option<PathBuf>> {
    static W: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    W.get_or_init(|| Mutex::new(None))
}

pub fn set_workspace(root: PathBuf) {
    if let Ok(mut w) = workspace_cell().lock() {
        *w = Some(root);
    }
}

fn workspace_root() -> Option<PathBuf> {
    workspace_cell().lock().ok()?.clone()
}

/// 工作区相对路径 → 绝对路径；拒绝 `..`、绝对路径和盘符，避免穿越。
fn resolve_workspace_rel(rel: &str) -> Option<PathBuf> {
    let rel = rel.replace('\\', "/");
    let rel = rel.trim_start_matches('/');
    if rel.is_empty() || rel.contains(':') {
        return None;
    }
    if rel.split('/').any(|seg| seg.is_empty() || seg == ".." || seg == ".") {
        return None;
    }
    let root = workspace_root()?;
    Some(root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)))
}

struct Info {
    base: String,
    token: String,
}

fn info_cell() -> &'static OnceLock<Info> {
    static I: OnceLock<Info> = OnceLock::new();
    &I
}

/// 启动一次（幂等）。返回 `(base, token)`，前端拿它拼 URL。
pub fn start() -> Option<(String, String)> {
    let cell = info_cell();
    if let Some(i) = cell.get() {
        return Some((i.base.clone(), i.token.clone()));
    }
    let listener = match TcpListener::bind(("127.0.0.1", 0)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[assets] 无法监听本地端口：{e}");
            return None;
        }
    };
    let port = listener.local_addr().ok()?.port();
    let token = random_token();
    let info = Info { base: format!("http://127.0.0.1:{port}"), token: token.clone() };
    let out = (info.base.clone(), info.token.clone());
    // set 可能因为并发失败，但拿到的一定是同一份
    let _ = cell.set(info);
    std::thread::Builder::new()
        .name("xin-assets".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let _ = handle(stream);
                });
            }
        })
        .ok();
    Some(out)
}

pub fn current() -> Option<(String, String)> {
    info_cell().get().map(|i| (i.base.clone(), i.token.clone()))
}

fn random_token() -> String {
    let mut h = Sha256::new();
    h.update(std::process::id().to_le_bytes());
    if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        h.update(d.as_nanos().to_le_bytes());
    }
    h.update(format!("{:p}", &h).as_bytes());
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    hex[..32].to_string()
}

const CORS: &str = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Expose-Headers: Content-Range, Content-Length, Accept-Ranges\r\n";

fn mime_of(path: &PathBuf) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "aac" => "audio/aac",
        "txt" | "md" | "markdown" | "log" | "json" | "csv" | "tsv" | "ini" | "toml" | "yaml"
        | "yml" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b[i]);
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// `bytes=0-` / `bytes=100-200` / `bytes=-500` → 闭区间 [start, end]
fn parse_range(header: &str, total: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() {
        let n: u64 = b.trim().parse().ok()?;
        if n == 0 || total == 0 {
            return None;
        }
        let n = n.min(total);
        return Some((total - n, total - 1));
    }
    let start: u64 = a.trim().parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if b.trim().is_empty() {
        total - 1
    } else {
        b.trim().parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn respond(
    sock: &mut TcpStream,
    status: &str,
    extra: &str,
    content_type: &str,
    len: u64,
) -> std::io::Result<()> {
    write!(
        sock,
        "HTTP/1.1 {status}\r\n{CORS}Content-Type: {content_type}\r\nCache-Control: no-store\r\nAccept-Ranges: bytes\r\n{extra}Content-Length: {len}\r\nConnection: close\r\n\r\n"
    )
}

fn handle(mut sock: TcpStream) -> std::io::Result<()> {
    sock.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
    let mut reader = BufReader::new(sock.try_clone()?);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut range: Option<String> = None;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("range:") {
            range = Some(v.trim().to_string());
        }
    }

    if method == "OPTIONS" {
        write!(sock, "HTTP/1.1 204 No Content\r\n{CORS}Content-Length: 0\r\nConnection: close\r\n\r\n")?;
        return Ok(());
    }
    if method != "GET" && method != "HEAD" {
        respond(&mut sock, "405 Method Not Allowed", "", "text/plain", 0)?;
        return Ok(());
    }

    // target: /ext/<id>?t=<token>
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };
    let mut token = String::new();
    for kv in query.split('&') {
        if let Some(v) = kv.strip_prefix("t=") {
            token = url_decode(v);
        }
    }
    let expect = current().map(|(_, t)| t).unwrap_or_default();
    if expect.is_empty() || token != expect {
        respond(&mut sock, "403 Forbidden", "", "text/plain", 0)?;
        return Ok(());
    }

    let id = path.strip_prefix("/ext/").and_then(|s| s.parse::<i64>().ok());
    let file = match id.and_then(granted_path) {
        Some(p) => p,
        None => {
            // 附件/封面：工作区相对路径（旧实现走 convertFileSrc，桌面端没配 assetProtocol 是坏的，
            // 这里统一改成同一条 loopback 通道）
            if let Some(rel) = path.strip_prefix("/attach/") {
                match resolve_workspace_rel(&url_decode(rel)) {
                    Some(p) => p,
                    None => {
                        respond(&mut sock, "403 Forbidden", "", "text/plain", 0)?;
                        return Ok(());
                    }
                }
            } else {
                respond(&mut sock, "404 Not Found", "", "text/plain", 0)?;
                return Ok(());
            }
        }
    };
    serve_file(&mut sock, &file, range.as_deref(), method == "HEAD")?;
    Ok(())
}

/// 按 Range 分段发送一个文件（图片/音频/视频/PDF 共用）。
fn serve_file(
    sock: &mut TcpStream,
    file: &PathBuf,
    range: Option<&str>,
    head_only: bool,
) -> std::io::Result<()> {
    let meta = match std::fs::metadata(file) {
        Ok(m) if m.is_file() => m,
        _ => {
            respond(sock, "404 Not Found", "", "text/plain", 0)?;
            return Ok(());
        }
    };
    let total = meta.len();
    let mime = mime_of(file);
    let (start, end) = match range.and_then(|r| parse_range(r, total)) {
        Some((s, e)) => (s, e),
        None => (0, total.saturating_sub(1)),
    };
    let len = if total == 0 { 0 } else { end - start + 1 };
    let partial = range.is_some() && total > 0;
    let status = if partial { "206 Partial Content" } else { "200 OK" };
    let extra = if partial {
        format!("Content-Range: bytes {start}-{end}/{total}\r\n")
    } else {
        String::new()
    };
    respond(sock, status, &extra, mime, len)?;
    if head_only || len == 0 {
        return Ok(());
    }
    let mut f = std::fs::File::open(file)?;
    f.seek(SeekFrom::Start(start))?;
    let mut remaining = len;
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let want = buf.len().min(remaining as usize);
        let n = f.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        sock.write_all(&buf[..n])?;
        remaining -= n as u64;
    }
    sock.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_forms() {
        assert_eq!(parse_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=10-20", 100), Some((10, 20)));
        assert_eq!(parse_range("bytes=-30", 100), Some((70, 99)));
        assert_eq!(parse_range("bytes=90-1000", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("bytes=20-10", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
    }

    #[test]
    fn token_is_stable_and_randomish() {
        let a = random_token();
        let b = random_token();
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }

    #[test]
    fn mime_by_extension() {
        assert_eq!(mime_of(&PathBuf::from("a.PNG")), "image/png");
        assert_eq!(mime_of(&PathBuf::from("a.pdf")), "application/pdf");
        assert_eq!(mime_of(&PathBuf::from("a.bin")), "application/octet-stream");
    }

    #[test]
    fn workspace_rel_rejects_traversal() {
        set_workspace(PathBuf::from(r"C:\ws"));
        assert!(resolve_workspace_rel("attach/a.png").is_some());
        assert!(resolve_workspace_rel("attach/2026/10/a.png").is_some());
        assert!(resolve_workspace_rel("../secret.txt").is_none());
        assert!(resolve_workspace_rel("attach/../../secret.txt").is_none());
        assert!(resolve_workspace_rel(r"attach\..\..\x.png").is_none());
        assert!(resolve_workspace_rel("/etc/passwd").is_some()); // 前导 / 被裁掉，仍落在工作区内
        assert!(resolve_workspace_rel("C:/Windows/win.ini").is_none());
        assert!(resolve_workspace_rel("").is_none());
    }
}
