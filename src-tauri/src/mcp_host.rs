//! Locating / staging / inspecting the standalone MCP binary.
//!
//! The MCP server is a separate executable (`xin-mcp`) shipped as a Tauri sidecar.
//! The app keeps a runnable copy under the per-user data dir so a long-lived MCP
//! process never locks the installed binary (and therefore never blocks updates).
//!
//! Refreshing that copy uses an **atomic replace** (copy to a temp sibling, rename the
//! old file aside, rename the new one into place). Windows refuses to overwrite or
//! delete a running executable, but it does allow renaming it, so a running session
//! keeps its old image while the next session picks up the new file. That is the same
//! trick dbx's installer uses (`[IO.File]::Replace`), and it removes the old
//! "副本暂未更新" window without a launcher or versioned file zoo.
//!
//! Version reporting is self-certifying: `xin-mcp --version` (handled before
//! `Core::load`, so it has no side effects), with a `.version` marker written next to
//! the binary as a fast path. Probing an old binary closes stdin and kills it after
//! 3 s, so it can never hang the UI.
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_CACHE_TTL: Duration = Duration::from_secs(30);

#[cfg(windows)]
fn data_root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(target_os = "macos")]
fn data_root() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join("Library").join("Application Support")
}

#[cfg(all(unix, not(target_os = "macos")))]
fn data_root() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|h| h.join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

/// App data directory (`%LOCALAPPDATA%\xin` by default). `XIN_DATA_DIR` overrides it
/// so tests and drills never touch the real config, staging dir or MCP copies.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XIN_DATA_DIR") {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    data_root().join("xin")
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "xin-mcp.exe"
    } else {
        "xin-mcp"
    }
}

/// The sidecar shipped next to the main executable (Tauri `externalBin`).
pub fn sidecar_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(exe_name())))
}

/// Stable path used in agent configs; survives app updates.
pub fn staged_path() -> PathBuf {
    data_dir().join("mcp").join("run").join(exe_name())
}

/// `<exe>.version`, e.g. `xin-mcp.exe.version`.
fn marker_for(exe: &Path) -> PathBuf {
    let name = exe
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| exe_name().to_string());
    exe.with_file_name(format!("{name}.version"))
}

/// Write the version marker next to `exe`. Best effort: install dirs may be read-only.
///
/// The marker records the binary's size and mtime, so a file replaced behind our back
/// invalidates it and the caller falls back to a `--version` probe. (mtime alone is not
/// enough: `fs::copy` preserves the source timestamp, and a future timestamp would make
/// the fresh marker look older than the binary.)
pub fn write_version_marker(exe: &Path, version: &str) {
    let Ok(meta) = std::fs::metadata(exe) else {
        return;
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let payload = json!({ "version": version, "size": meta.len(), "mtime": mtime });
    if let Some(parent) = exe.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(marker_for(exe), payload.to_string());
}

/// Strict-ish semver token: `1.2.3`, `1.2.3-beta.1`, optional leading `v`.
/// Build metadata (`+abc`) is dropped because it is not part of the release version.
fn valid_version(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 64 {
        return None;
    }
    let t = t.strip_prefix('v').unwrap_or(t);
    let t = t.split('+').next().unwrap_or(t);
    let main = t.split('-').next().unwrap_or(t);
    let parts: Vec<&str> = main.split('.').collect();
    if parts.len() != 3 || !parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    if t.chars().any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))) {
        return None;
    }
    Some(t.to_string())
}

fn read_version_marker(exe: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(marker_for(exe)).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let version = valid_version(v.get("version")?.as_str()?)?;
    let meta = std::fs::metadata(exe).ok()?;
    if v.get("size")?.as_u64()? != meta.len() {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    if v.get("mtime")?.as_u64()? != mtime {
        return None;
    }
    Some(version)
}

/// Parse `xin-mcp 1.2.3` (or a bare `1.2.3`) from a probe.
fn parse_version_output(out: &str) -> Option<String> {
    let line = out.lines().find(|l| !l.trim().is_empty())?.trim();
    let rest = line
        .strip_prefix("xin-mcp ")
        .or_else(|| line.strip_prefix("xin-mcp\t"))
        .unwrap_or(line);
    valid_version(rest)
}

/// Run `<exe> --version` with stdin closed; kill it after `PROBE_TIMEOUT`.
/// Old binaries do not understand `--version` and would start the stdio server.
fn probe_version(exe: &Path) -> Result<String, String> {
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("无法启动版本探测：{e}"))?;
    let deadline = Instant::now() + PROBE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                use std::io::Read;
                let mut out = String::new();
                if let Some(mut so) = child.stdout.take() {
                    let _ = so.read_to_string(&mut out);
                }
                if !status.success() {
                    return Err(format!("探测退出码 {}", status.code().unwrap_or(-1)));
                }
                return parse_version_output(&out).ok_or_else(|| "无法解析 --version 输出".to_string());
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("探测超时（3s）".to_string());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

type ProbeKey = (String, u64, u128);
static PROBE_CACHE: OnceLock<Mutex<HashMap<ProbeKey, (Instant, Result<String, String>)>>> =
    OnceLock::new();

fn cache_key(exe: &Path) -> ProbeKey {
    let meta = std::fs::metadata(exe).ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    (exe.to_string_lossy().to_string(), len, mtime)
}

/// Version of one binary: marker first (no process spawn), then a cached probe.
pub fn version_report(exe: &Path) -> Value {
    let path = exe.to_string_lossy().to_string();
    if !exe.exists() {
        return json!({ "path": path, "version": Value::Null, "source": "missing" });
    }
    if let Some(v) = read_version_marker(exe) {
        return json!({ "path": path, "version": v, "source": "marker" });
    }
    let key = cache_key(exe);
    let cache = PROBE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(g) = cache.lock() {
        if let Some((at, result)) = g.get(&key) {
            if at.elapsed() < PROBE_CACHE_TTL {
                return with_result(path, result);
            }
        }
    }
    let result = probe_version(exe);
    if let Ok(mut g) = cache.lock() {
        g.insert(key, (Instant::now(), result.clone()));
    }
    with_result(path, &result)
}

fn with_result(path: String, result: &Result<String, String>) -> Value {
    match result {
        Ok(v) => json!({ "path": path, "version": v, "source": "probe" }),
        Err(e) => json!({ "path": path, "version": Value::Null, "source": "unknown", "error": e }),
    }
}

#[cfg(windows)]
fn process_image_path(pid: u32) -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 32768];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size);
        let _ = CloseHandle(handle);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

/// Running `xin-mcp` / dev-copy processes, with the version of each image file.
#[cfg(windows)]
fn running_mcp_processes() -> Vec<Value> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = String::from_utf16_lossy(&entry.szExeFile)
                .trim_end_matches('\0')
                .to_ascii_lowercase();
            let named = name == "xin-mcp.exe" || name.starts_with("dev-");
            if named {
                if let Some(path) = process_image_path(entry.th32ProcessID) {
                    let lower = path.to_ascii_lowercase();
                    let ours = name == "xin-mcp.exe"
                        || lower.contains("\\xin-mcp\\run\\")
                        || lower.contains("\\xin\\mcp\\run\\");
                    if ours {
                        let mut rec = version_report(Path::new(&path));
                        if let Some(obj) = rec.as_object_mut() {
                            obj.insert("pid".into(), json!(entry.th32ProcessID));
                        }
                        out.push(rec);
                    }
                }
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

#[cfg(not(windows))]
fn running_mcp_processes() -> Vec<Value> {
    Vec::new()
}

/// Everything the settings page needs to explain "which MCP is running".
pub fn mcp_status() -> Value {
    let staged = staged_path();
    let installed = sidecar_path().unwrap_or_else(|| staged.clone());
    json!({
        "app": { "version": env!("CARGO_PKG_VERSION"), "build": build_id() },
        "staged": version_report(&staged),
        "installed": version_report(&installed),
        "running": running_mcp_processes(),
        "note": "MCP 更新不需要重启：正在运行的会话保持旧版本，新会话自动使用暂存副本。",
    })
}

#[derive(Serialize, Clone)]
pub struct McpLaunch {
    pub path: String,
    pub args: Vec<String>,
    pub staged: bool,
    pub legacy: bool,
    pub note: String,
}

fn legacy(note: String) -> McpLaunch {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "xin.exe".into());
    McpLaunch {
        path: exe,
        args: vec!["--mcp".into()],
        staged: false,
        legacy: true,
        note,
    }
}

fn staged_launch(dst: PathBuf, note: String) -> McpLaunch {
    McpLaunch {
        path: dst.to_string_lossy().to_string(),
        args: vec![],
        staged: true,
        legacy: false,
        note,
    }
}

fn up_to_date(src: &Path, dst: &Path) -> bool {
    let (Ok(a), Ok(b)) = (std::fs::metadata(src), std::fs::metadata(dst)) else {
        return false;
    };
    if a.len() != b.len() {
        return false;
    }
    match (a.modified(), b.modified()) {
        (Ok(x), Ok(y)) => y >= x,
        _ => false,
    }
}

fn sibling(dst: &Path, tag: &str) -> PathBuf {
    let name = dst
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| exe_name().to_string());
    dst.with_file_name(format!(".{name}.{}.{tag}", std::process::id()))
}

/// Remove temp/renamed-aside files left by an earlier replace. A file still held by a
/// running session cannot be deleted yet; it is retried on the next boot.
fn cleanup_leftovers(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let ours = name.contains(".new") || name.contains(".old") || (name.contains("~rf") && name.ends_with(".tmp"));
        if ours {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Replace `dst` with `src` even when `dst` is currently running.
///
/// 1. copy `src` to a temp file **next to** `dst` (same volume),
/// 2. rename `dst` aside (allowed for a running image; deletion is not),
/// 3. rename the temp file into place,
/// 4. best-effort delete the aside copy.
///
/// Any failure rolls the old file back, so `dst` is never missing.
pub fn replace_file_atomic(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建目录 {}：{e}", parent.display()))?;
    }
    let tmp = sibling(dst, "new");
    std::fs::copy(src, &tmp).map_err(|e| format!("无法写入临时副本 {}：{e}", tmp.display()))?;
    let old = sibling(dst, "old");
    let had_old = dst.exists();
    if had_old {
        std::fs::rename(dst, &old).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("无法让出旧文件（可能被占用）：{e}")
        })?;
    }
    match std::fs::rename(&tmp, dst) {
        Ok(()) => {
            if had_old {
                // Still held by a running process? Then it stays until the next boot.
                let _ = std::fs::remove_file(&old);
            }
            Ok(())
        }
        Err(e) => {
            if had_old {
                let _ = std::fs::rename(&old, dst);
            }
            let _ = std::fs::remove_file(&tmp);
            Err(format!("替换失败：{e}"))
        }
    }
}

/// Resolve the MCP command and refresh the runnable copy when possible.
pub fn stage_mcp() -> McpLaunch {
    let Some(src) = sidecar_path().filter(|p| p.exists()) else {
        return legacy(
            "未找到 xin-mcp 独立二进制（开发期先 `cargo build --bin xin-mcp`；打包后应随 sidecar 分发）"
                .into(),
        );
    };
    let version = env!("CARGO_PKG_VERSION");
    // Keep the install dir's marker fresh too; ignored when the dir is read-only.
    write_version_marker(&src, version);
    let dst = staged_path();
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
        cleanup_leftovers(parent);
    }
    if up_to_date(&src, &dst) {
        write_version_marker(&dst, version);
        return staged_launch(dst, String::new());
    }
    match replace_file_atomic(&src, &dst) {
        Ok(()) => {
            write_version_marker(&dst, version);
            staged_launch(dst, String::new())
        }
        Err(e) => {
            if dst.exists() {
                // The old copy still runs; the next boot / settings visit retries.
                staged_launch(dst, format!("运行副本暂未更新（下次启动自动重试）：{e}"))
            } else {
                legacy(format!("无法暂存 xin-mcp（{e}），回退到 xin.exe --mcp"))
            }
        }
    }
}

/// JSON payload shared by the Tauri command and the web bridge.
pub fn app_paths_value() -> Value {
    let launch = stage_mcp();
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "xin.exe".into());
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_default();
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let mcp_version = read_version_marker(Path::new(&launch.path)).unwrap_or_default();
    json!({
        "exe": exe,
        "mcp_exe": launch.path,
        "mcp_args": launch.args,
        "mcp_staged": launch.staged,
        "mcp_legacy": launch.legacy,
        "mcp_note": launch.note,
        "mcp_version": mcp_version,
        "build": build_id(),
        "version": env!("CARGO_PKG_VERSION"),
        "home": home,
        "appdata": appdata,
    })
}

pub fn build_id() -> &'static str {
    option_env!("XIN_BUILD_ID").unwrap_or("dev")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xin-mcp-host-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn version_tokens_are_strict() {
        assert_eq!(valid_version("1.2.3").as_deref(), Some("1.2.3"));
        assert_eq!(valid_version(" v0.1.0 ").as_deref(), Some("0.1.0"));
        assert_eq!(valid_version("1.2.3-beta.1").as_deref(), Some("1.2.3-beta.1"));
        assert_eq!(valid_version("1.2.3+abc").as_deref(), Some("1.2.3"));
        assert!(valid_version("1.2").is_none());
        assert!(valid_version("").is_none());
        assert!(valid_version("1.2.3; rm").is_none());
    }

    #[test]
    fn probe_output_parsing() {
        assert_eq!(parse_version_output("xin-mcp 1.4.0\n").as_deref(), Some("1.4.0"));
        assert_eq!(parse_version_output("\r\nxin-mcp 0.1.0+build\r\n").as_deref(), Some("0.1.0"));
        assert_eq!(parse_version_output("0.2.0\n").as_deref(), Some("0.2.0"));
        assert!(parse_version_output("hello\n").is_none());
    }

    #[test]
    fn marker_roundtrip_and_staleness() {
        let dir = tmpdir("marker");
        let exe = dir.join("xin-mcp.exe");
        std::fs::write(&exe, b"x").unwrap();
        assert!(read_version_marker(&exe).is_none());
        write_version_marker(&exe, "1.2.3");
        assert_eq!(read_version_marker(&exe).as_deref(), Some("1.2.3"));
        // Touch the binary after the marker: the marker must be ignored.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&exe, b"xy").unwrap();
        assert!(read_version_marker(&exe).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_replace_keeps_content_and_cleans_up() {
        let dir = tmpdir("replace");
        let src = dir.join("src.exe");
        let dst = dir.join("dst.exe");
        std::fs::write(&src, b"new-bytes").unwrap();
        std::fs::write(&dst, b"old").unwrap();
        replace_file_atomic(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"new-bytes");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".old"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_replace_creates_missing_destination() {
        let dir = tmpdir("replace-new");
        let src = dir.join("src.exe");
        let dst = dir.join("run").join("dst.exe");
        std::fs::write(&src, b"bytes").unwrap();
        replace_file_atomic(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn atomic_replace_reports_locked_destination_and_keeps_it() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tmpdir("replace-locked");
        let src = dir.join("src.exe");
        let dst = dir.join("dst.exe");
        std::fs::write(&src, b"new").unwrap();
        std::fs::write(&dst, b"old").unwrap();
        // Share mode 0: simulate a handle that refuses rename/delete (antivirus, etc.).
        let guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&dst)
            .unwrap();
        let err = replace_file_atomic(&src, &dst).unwrap_err();
        assert!(err.contains("让出旧文件"), "{err}");
        drop(guard);
        assert_eq!(std::fs::read(&dst).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
