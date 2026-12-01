//! Signed self-update for the portable Windows build.
//!
//! Manifest (JSON):
//! {
//!   "version": "0.2.0",
//!   "notes": "…",
//!   "url": "https://…/xin-0.2.0.zip",
//!   "sha256": "<64 hex>",
//!   "size": 12345678,
//!   "signature": "<base64 ed25519 over payload>"
//! }
//!
//! Payload: `xin-update-v1\n{version}\n{sha256}\n{size}\n{url}`.
//! The archive must contain exactly `xin.exe` and `xin-mcp.exe` at its root.
//!
//! Safety: signature is verified before download; HTTPS (or loopback HTTP for
//! development) is required; the archive is hash/size checked; extraction refuses
//! path traversal and unknown entries; applying refuses non-writable install dirs
//! and `target/debug|release` unless XIN_UPDATE_ALLOW_DEV=1.
//!
//! Flow is two-step: `update_download` stages a verified package while the app keeps
//! running, then `update_install` spawns the helper and quits; the helper replaces the
//! binaries, relaunches them and rolls back if the new version never reports healthy.
use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use futures_util::StreamExt;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;
use zip::ZipArchive;

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub signature: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub notes: String,
    pub endpoint: String,
    pub size: u64,
}

#[derive(Serialize, Clone, Debug)]
pub struct StagedUpdate {
    pub version: String,
    pub dir: String,
    pub files: Vec<String>,
    pub size: u64,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Runtime env wins (dev/portable), then the endpoint baked into the build.
pub fn endpoint() -> Option<String> {
    std::env::var("XIN_UPDATE_ENDPOINT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| option_env!("XIN_UPDATE_ENDPOINT").map(|s| s.to_string()))
        .filter(|s| !s.trim().is_empty())
}

/// Debug builds may use a runtime key for local testing. Release builds only trust
/// the key compiled into the binary, so a stray environment variable cannot widen it.
pub fn public_key_b64() -> Option<String> {
    let runtime = if cfg!(debug_assertions) {
        std::env::var("XIN_UPDATE_PUBKEY").ok()
    } else {
        None
    };
    runtime
        .filter(|s| !s.trim().is_empty())
        .or_else(|| option_env!("XIN_UPDATE_PUBKEY").map(|s| s.to_string()))
        .filter(|s| !s.trim().is_empty())
}

fn decode_b64(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .map_err(|e| format!("base64 解码失败：{e}"))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn payload_for(m: &Manifest) -> String {
    format!("xin-update-v1\n{}\n{}\n{}\n{}", m.version, m.sha256, m.size, m.url)
}

pub fn version_is_newer(latest: &str, current: &str) -> Result<bool, String> {
    let a = Version::parse(latest).map_err(|e| format!("更新版本号无效：{e}"))?;
    let b = Version::parse(current).map_err(|e| format!("当前版本号无效：{e}"))?;
    Ok(a > b)
}

fn allow_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("更新 URL 无效：{e}"))?;
    match parsed.scheme() {
        "https" => Ok(()),
        "http" => {
            let host = parsed.host_str().unwrap_or("");
            if matches!(host, "127.0.0.1" | "localhost" | "::1") {
                Ok(())
            } else {
                Err("更新源必须使用 HTTPS（仅 localhost 允许 HTTP 调试）".into())
            }
        }
        other => Err(format!("不支持的更新协议：{other}")),
    }
}

fn validate_manifest(m: &Manifest) -> Result<(), String> {
    if m.version.trim().is_empty() || m.url.trim().is_empty() {
        return Err("更新清单缺少 version/url".into());
    }
    if m.sha256.len() != 64 || !m.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("更新清单 sha256 无效".into());
    }
    if m.size == 0 || m.size > MAX_ARCHIVE_BYTES {
        return Err("更新包大小超出限制".into());
    }
    allow_url(&m.url)
}

pub fn verify_manifest(m: &Manifest, public_key_b64: &str) -> Result<(), String> {
    validate_manifest(m)?;
    let key_bytes = decode_b64(public_key_b64)?;
    let key_arr: [u8; 32] = key_bytes
        .try_into()
        .map_err(|_| "更新公钥必须是 32 字节 Ed25519 公钥".to_string())?;
    let key = VerifyingKey::from_bytes(&key_arr).map_err(|e| format!("更新公钥无效：{e}"))?;
    let sig_bytes = decode_b64(&m.signature)?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| "更新签名必须是 64 字节".to_string())?;
    let sig = Signature::from_bytes(&sig_arr);
    key.verify(payload_for(m).as_bytes(), &sig)
        .map_err(|_| "更新签名校验失败".to_string())
}

/// Verify a manifest file with the **same code path the app uses**. The release-side
/// checker must not be a second implementation: a Python/Node verifier can drift from
/// `payload_for` and then "verify" something the client will reject.
pub fn verify_manifest_file(path: &Path, public_key_b64: Option<&str>) -> Result<String, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("读取清单失败：{e}"))?;
    let m: Manifest = serde_json::from_str(&raw).map_err(|e| format!("更新清单 JSON 无效：{e}"))?;
    let key = public_key_b64.ok_or("未提供公钥（--pubkey，或在构建时注入 XIN_UPDATE_PUBKEY）")?;
    verify_manifest(&m, key)?;
    let short = m.sha256.get(..12).unwrap_or(&m.sha256);
    Ok(format!(
        "ok {} sha256={}… size={} url={}",
        m.version, short, m.size, m.url
    ))
}


async fn fetch_manifest(endpoint: &str) -> Result<Manifest, String> {
    allow_url(endpoint)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(endpoint)
        .send()
        .await
        .map_err(|e| format!("获取更新清单失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("更新清单 HTTP {}", resp.status()));
    }
    if resp.content_length().unwrap_or(0) > MAX_MANIFEST_BYTES {
        return Err("更新清单过大".into());
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("更新清单过大".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("更新清单 JSON 无效：{e}"))
}

pub async fn check(endpoint: &str, public_key_b64: &str) -> Result<UpdateInfo, String> {
    let manifest = fetch_manifest(endpoint).await?;
    verify_manifest(&manifest, public_key_b64)?;
    let available = version_is_newer(&manifest.version, current_version())?;
    Ok(UpdateInfo {
        current: current_version().to_string(),
        latest: manifest.version,
        available,
        notes: manifest.notes,
        endpoint: endpoint.to_string(),
        size: manifest.size,
    })
}

fn stage_root() -> PathBuf {
    crate::mcp_host::data_dir().join("updates")
}

fn pending_path() -> PathBuf {
    stage_root().join("pending.json")
}

fn healthy_path() -> PathBuf {
    stage_root().join("healthy.json")
}

/// Called by the freshly started app after its UI boots. The updater helper waits for
/// this marker; if it never appears (or the process dies), the helper rolls back.
///
/// This is startup-only by design. Do not add post-boot watchdogs or periodic checks;
/// see docs/更新器-非目标清单.md (frozen non-goals) before changing this area.
pub fn mark_healthy() -> Result<bool, String> {
    if std::env::var("XIN_UPDATE_NO_HEALTHY").as_deref() == Ok("1") {
        return Ok(false); // test hook: simulate a version that boots but never reports
    }
    let raw = match std::fs::read_to_string(pending_path()) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let version = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| v.get("version").and_then(|x| x.as_str()).map(|s| s.to_string()))
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let obj = serde_json::json!({
        "version": version,
        "time": now,
        "pid": std::process::id()
    });
    let path = healthy_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&path, serde_json::to_string(&obj).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(true)
}

/// How long the helper waits for a healthy marker before rolling back. Test hook:
/// XIN_UPDATE_HEALTHY_TIMEOUT can shorten it in local drills.
///
/// No periodic update checks are scheduled here; update checks stay startup/manual.
pub fn healthy_timeout_secs() -> u64 {
    std::env::var("XIN_UPDATE_HEALTHY_TIMEOUT")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60)
        .clamp(5, 300)
}

#[cfg(test)]
fn extract_package(bytes: &[u8], version: &str) -> Result<StagedUpdate, String> {
    extract_into(bytes, version, &stage_root())
}

fn extract_into(bytes: &[u8], version: &str, root: &Path) -> Result<StagedUpdate, String> {
    let dir = root.join(version);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("更新包不是有效 zip：{e}"))?;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let file_name = name.rsplit('/').next().unwrap_or("");
        let allowed = matches!(file_name, "xin.exe" | "xin-mcp.exe") && !name.contains("..");
        if !allowed {
            return Err(format!("更新包包含不允许的文件：{name}"));
        }
        let out = dir.join(file_name);
        let tmp = out.with_extension("part");
        let mut buf = Vec::new();
        entry
            .by_ref()
            .take(MAX_ARCHIVE_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        if buf.is_empty() || buf.len() as u64 > MAX_ARCHIVE_BYTES {
            return Err(format!("更新文件大小异常：{name}"));
        }
        std::fs::write(&tmp, &buf).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
        files.push(file_name.to_string());
    }
    for required in ["xin.exe", "xin-mcp.exe"] {
        if !files.iter().any(|f| f == required) {
            return Err(format!("更新包缺少 {required}"));
        }
    }
    Ok(StagedUpdate {
        version: version.to_string(),
        dir: dir.to_string_lossy().to_string(),
        files,
        size: bytes.len() as u64,
    })
}

/// Download + verify + unpack the new version. `on_progress(downloaded, total)` is called
/// while bytes arrive so the UI can show a real progress bar; `total` falls back to the
/// signed manifest size when the server sends no Content-Length.
pub async fn download_and_stage_with<F: FnMut(u64, u64)>(
    endpoint: &str,
    public_key_b64: &str,
    on_progress: F,
) -> Result<StagedUpdate, String> {
    download_and_stage_into(endpoint, public_key_b64, stage_root(), on_progress).await
}

/// Same as [`download_and_stage_with`], but into an explicit staging root. Tests and
/// drills use this instead of mutating `XIN_DATA_DIR` (a process-wide env var) while
/// other tests are running.
async fn download_and_stage_into<F: FnMut(u64, u64)>(
    endpoint: &str,
    public_key_b64: &str,
    root: PathBuf,
    mut on_progress: F,
) -> Result<StagedUpdate, String> {
    let manifest = fetch_manifest(endpoint).await?;
    verify_manifest(&manifest, public_key_b64)?;
    if !version_is_newer(&manifest.version, current_version())? {
        return Err(format!("当前已是最新版本（{}）", current_version()));
    }
    allow_url(&manifest.url)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(&manifest.url)
        .send()
        .await
        .map_err(|e| format!("下载更新失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载更新 HTTP {}", resp.status()));
    }
    let total = resp.content_length().unwrap_or(manifest.size);
    if total > MAX_ARCHIVE_BYTES {
        return Err("更新包过大".into());
    }
    let mut bytes: Vec<u8> = Vec::with_capacity(manifest.size.min(MAX_ARCHIVE_BYTES) as usize);
    on_progress(0, total.max(manifest.size));
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("下载更新失败：{e}"))?;
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
            return Err("更新包过大".into());
        }
        on_progress(bytes.len() as u64, total);
    }
    if bytes.len() as u64 != manifest.size {
        return Err(format!(
            "更新包大小不一致（期望 {}，实际 {}）",
            manifest.size,
            bytes.len()
        ));
    }
    let digest = sha256_hex(&bytes);
    if digest != manifest.sha256.to_lowercase() {
        return Err("更新包 SHA-256 校验失败".into());
    }
    extract_into(&bytes, &manifest.version, &root)
}

pub async fn download_and_stage(
    endpoint: &str,
    public_key_b64: &str,
) -> Result<StagedUpdate, String> {
    download_and_stage_with(endpoint, public_key_b64, |_, _| {}).await
}

/// A package that a previous `update_download` already verified and unpacked.
///
/// The version string arrives from the frontend, so it is restricted to version-ish
/// characters: no path separators, drive letters or `..`, which keeps the lookup inside
/// the per-version staging directory.
pub fn staged_update(version: &str) -> Option<StagedUpdate> {
    if version.is_empty()
        || version.len() > 64
        || !version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
    {
        return None;
    }
    let dir = stage_root().join(version);
    let mut size = 0u64;
    for file in ["xin.exe", "xin-mcp.exe"] {
        let meta = std::fs::metadata(dir.join(file)).ok()?;
        if !meta.is_file() || meta.len() == 0 {
            return None;
        }
        size += meta.len();
    }
    Some(StagedUpdate {
        version: version.to_string(),
        dir: dir.to_string_lossy().to_string(),
        files: vec!["xin.exe".into(), "xin-mcp.exe".into()],
        size,
    })
}

/// Result written by the PowerShell helper after the previous install attempt.
pub fn last_result() -> Option<serde_json::Value> {
    let path = stage_root().join("last-result.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let raw = raw.trim_start_matches('\u{feff}');
    serde_json::from_str(raw).ok()
}

/// Directory containing the running GUI exe. Refuses build-output dirs and read-only
/// locations; the helper can only replace files it can write.
pub fn install_dir() -> Result<PathBuf, String> {    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe
        .parent()
        .ok_or("无法定位安装目录")?
        .to_path_buf();
    let path = dir.to_string_lossy().replace('/', "\\").to_lowercase();
    if path.contains("\\program files") {
        return Err(
            "当前安装在 Program Files，无法自更新；请用安装器或手动替换（安装器会把程序放到用户可写目录）"
                .into(),
        );
    }
    if (path.contains("\\target\\debug") || path.contains("\\target\\release"))
        && std::env::var("XIN_UPDATE_ALLOW_DEV").as_deref() != Ok("1")
    {
        return Err("开发构建不执行自动替换（设置 XIN_UPDATE_ALLOW_DEV=1 可测试）".into());
    }
    let probe = dir.join(".xin-update-write-test");
    std::fs::write(&probe, b"ok").map_err(|e| format!("安装目录不可写：{e}"))?;
    let _ = std::fs::remove_file(&probe);
    Ok(dir)
}

#[cfg(windows)]
fn powershell_script() -> &'static str {
    r#"param([int]$WaitPid,[string]$Src,[string]$Dst,[string]$Version,[string]$Result,[string]$Pending,[string]$Healthy,[int]$TimeoutSec)
$ErrorActionPreference = "Continue"
$log = Join-Path $env:LOCALAPPDATA "xin\updates\apply.log"
New-Item -ItemType Directory -Force -Path (Split-Path $log) | Out-Null
function Log($m) {
  $line = ("{0} {1}`r`n" -f (Get-Date -Format o), $m)
  try { [System.IO.File]::AppendAllText($log, $line, (New-Object System.Text.UTF8Encoding($false))) } catch { }
}
function Write-Result($ok, $err) {
  $obj = [ordered]@{ ok = $ok; version = $Version; error = $err; time = (Get-Date).ToString("o") }
  try {
    $json = $obj | ConvertTo-Json
    [System.IO.File]::WriteAllText($Result, $json, (New-Object System.Text.UTF8Encoding($false)))
  } catch { Log "result write failed: $_" }
}
function Restore-Backups {
  foreach ($f in @("xin.exe", "xin-mcp.exe")) {
    $d = Join-Path $Dst $f
    $bak = "$d.bak"
    if (Test-Path -LiteralPath $bak) {
      $restore = "$d.restore"
      try {
        Copy-Item -LiteralPath $bak -Destination $restore -Force -ErrorAction Stop
        if (Test-Path -LiteralPath $d) {
          try { [System.IO.File]::Replace($restore, $d, [NullString]::Value) }
          catch {
            Remove-Item -LiteralPath $d -Force -ErrorAction Stop
            Move-Item -LiteralPath $restore -Destination $d -Force -ErrorAction Stop
          }
        } else {
          Move-Item -LiteralPath $restore -Destination $d -Force -ErrorAction Stop
        }
        Log "restored $f"
      } catch { Log "restore failed $f : $_" }
    }
  }
}
function Remove-ReplacedTempFiles {
  # File.Replace renames a running/locked image to "<name>~RF<hex>.TMP"; the handle
  # drops when the old process exits, so leftovers are retried on the next update.
  try {
    Get-ChildItem -LiteralPath $Dst -Force -ErrorAction Stop | Where-Object {
      !$_.PSIsContainer -and $_.Name -match '~RF[0-9a-f]+\.TMP$'
    } | ForEach-Object {
      try { $_.Attributes = $_.Attributes -band (-bnot [IO.FileAttributes]::ReadOnly) } catch { }
      try { [IO.File]::Delete($_.FullName) } catch { }
    }
  } catch { }
}
Log "waiting for pid $WaitPid"
for ($i = 0; $i -lt 240; $i++) {
  if (-not (Get-Process -Id $WaitPid -ErrorAction SilentlyContinue)) { break }
  Start-Sleep -Milliseconds 500
}
Start-Sleep -Milliseconds 500

$pendObj = [ordered]@{ version = $Version; time = (Get-Date).ToString("o"); pid = $PID }
try { [System.IO.File]::WriteAllText($Pending, ($pendObj | ConvertTo-Json), (New-Object System.Text.UTF8Encoding($false))) } catch { Log "pending write failed: $_" }
Remove-Item -LiteralPath $Healthy -Force -ErrorAction SilentlyContinue

$failed = $null
foreach ($f in @("xin.exe", "xin-mcp.exe")) {
  $s = Join-Path $Src $f
  $d = Join-Path $Dst $f
  $bak = "$d.bak"
  $tmp = "$d.update"
  if (-not (Test-Path -LiteralPath $s)) { $failed = "missing $f"; break }
  try {
    Copy-Item -LiteralPath $s -Destination $tmp -Force -ErrorAction Stop
    if (Test-Path -LiteralPath $d) {
      # Atomic swap. Unlike Copy-Item/Remove-Item it also works when the file is a
      # running image (Windows lets you rename it aside but not delete it), and it
      # writes the .bak copy in the same step.
      try { (Get-Item -LiteralPath $d).Attributes = 'Normal' } catch { }
      Remove-Item -LiteralPath $bak -Force -ErrorAction SilentlyContinue
      [System.IO.File]::Replace($tmp, $d, $bak)
    } else {
      Move-Item -LiteralPath $tmp -Destination $d -Force -ErrorAction Stop
    }
    Log "installed $f"
  } catch {
    $failed = "install $f : $_"
    break
  }
}

if (-not $failed) {
  try {
    $p = Start-Process -FilePath (Join-Path $Dst "xin.exe") -PassThru -ErrorAction Stop
    $healthyOk = $false
    for ($i = 0; $i -lt $TimeoutSec; $i++) {
      if ($p.HasExited) { break }
      if (Test-Path -LiteralPath $Healthy) { $healthyOk = $true; break }
      Start-Sleep -Seconds 1
    }
    if (-not $healthyOk) {
      try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch { }
      throw "new version did not become healthy within ${TimeoutSec}s"
    }
    Log "started new version (healthy)"
    Remove-Item -LiteralPath $Pending, $Healthy -Force -ErrorAction SilentlyContinue
  } catch {
    $failed = "restart failed: $_"
  }
}

if ($failed) {
  Log "FAILED: $failed"
  Restore-Backups
  Remove-Item -LiteralPath $Pending, $Healthy -Force -ErrorAction SilentlyContinue
  Write-Result $false $failed
  try { Start-Process -FilePath (Join-Path $Dst "xin.exe") | Out-Null; Log "rolled back and restarted old version" } catch { Log "rollback restart failed: $_" }
} else {
  Write-Result $true $null
}
Remove-ReplacedTempFiles
Log "done"
Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue
"#
}

#[cfg(windows)]
pub fn spawn_apply(staged: &StagedUpdate, install_dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let script = Path::new(&staged.dir).join("apply-update.ps1");
    std::fs::write(&script, powershell_script()).map_err(|e| e.to_string())?;
    let result_path = stage_root().join("last-result.json");
    let pending = pending_path();
    let healthy = healthy_path();
    if let Some(parent) = result_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.arg("-NoProfile")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-WindowStyle")
        .arg("Hidden")
        .arg("-File")
        .arg(&script)
        .arg("-WaitPid")
        .arg(std::process::id().to_string())
        .arg("-Src")
        .arg(&staged.dir)
        .arg("-Dst")
        .arg(install_dir)
        .arg("-Version")
        .arg(&staged.version)
        .arg("-Result")
        .arg(&result_path)
        .arg("-Pending")
        .arg(&pending)
        .arg("-Healthy")
        .arg(&healthy)
        .arg("-TimeoutSec")
        .arg(healthy_timeout_secs().to_string());
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    cmd.spawn().map_err(|e| format!("无法启动更新助手：{e}"))?;
    Ok(())
}

#[cfg(not(windows))]
pub fn spawn_apply(_staged: &StagedUpdate, _install_dir: &Path) -> Result<(), String> {
    Err("当前平台暂不支持自动替换（仅 Windows 便携版）".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::io::Write;

    fn keypair() -> ([u8; 32], [u8; 64]) {
        use ed25519_dalek::{Signer, SigningKey};
        let seed = [7u8; 32];
        let sk = SigningKey::from_bytes(&seed);
        let public = sk.verifying_key().to_bytes();
        let mut m = Manifest {
            version: "0.2.0".into(),
            notes: "notes".into(),
            url: "https://example.com/xin-0.2.0.zip".into(),
            sha256: "a".repeat(64),
            size: 123,
            signature: String::new(),
        };
        let sig = sk.sign(payload_for(&m).as_bytes());
        m.signature = base64::engine::general_purpose::STANDARD.encode(sig.to_bytes());
        (public, sig.to_bytes())
    }

    #[test]
    fn staged_update_requires_both_files_and_a_safe_version() {
        let dir = stage_root().join("0.9.9-staged-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(staged_update("0.9.9-staged-test").is_none());
        std::fs::write(dir.join("xin.exe"), b"x").unwrap();
        assert!(staged_update("0.9.9-staged-test").is_none());
        std::fs::write(dir.join("xin-mcp.exe"), b"yy").unwrap();
        let staged = staged_update("0.9.9-staged-test").expect("staged");
        assert_eq!(staged.files.len(), 2);
        assert_eq!(staged.size, 3);
        // Version strings from the UI must never escape the staging root.
        assert!(staged_update("../0.9.9-staged-test").is_none());
        assert!(staged_update("..\\0.9.9-staged-test").is_none());
        assert!(staged_update("").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn version_compare() {
        assert!(version_is_newer("0.2.0", "0.1.0").unwrap());
        assert!(!version_is_newer("0.1.0", "0.1.0").unwrap());
        assert!(version_is_newer("0.1.1", "0.1.0").unwrap());
        assert!(version_is_newer("bad", "0.1.0").is_err());
    }

    #[test]
    fn signature_verifies_and_tamper_fails() {
        let (public, _) = keypair();
        let mut m = Manifest {
            version: "0.2.0".into(),
            notes: "notes".into(),
            url: "https://example.com/xin-0.2.0.zip".into(),
            sha256: "a".repeat(64),
            size: 123,
            signature: String::new(),
        };
        let sk = {
            use ed25519_dalek::{Signer, SigningKey};
            let sk = SigningKey::from_bytes(&[7u8; 32]);
            m.signature = base64::engine::general_purpose::STANDARD
                .encode(sk.sign(payload_for(&m).as_bytes()).to_bytes());
            sk
        };
        let _ = sk;
        let public_b64 = base64::engine::general_purpose::STANDARD.encode(public);
        verify_manifest(&m, &public_b64).unwrap();
        m.size += 1; // signed payload covers version/sha/size/url, not notes
        assert!(verify_manifest(&m, &public_b64).is_err());
    }

    #[test]
    fn sha_and_payload_are_stable() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let m = Manifest {
            version: "0.2.0".into(),
            notes: String::new(),
            url: "https://example.com/a.zip".into(),
            sha256: "a".repeat(64),
            size: 12,
            signature: String::new(),
        };
        assert_eq!(
            payload_for(&m),
            format!("xin-update-v1\n0.2.0\n{}\n12\nhttps://example.com/a.zip", "a".repeat(64))
        );
    }

    #[test]
    fn last_result_reads_utf8_bom() {
        let dir = stage_root();
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("last-result.json");
        let json = r#"{"ok":false,"version":"0.2.0","error":"boom","time":"x"}"#;
        std::fs::write(&path, format!("\u{feff}{json}")).unwrap();
        let v = last_result().expect("result");
        assert_eq!(v["ok"], false);
        assert_eq!(v["version"], "0.2.0");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn healthy_marker_requires_pending() {
        let dir = stage_root();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::remove_file(pending_path());
        let _ = std::fs::remove_file(healthy_path());
        assert_eq!(mark_healthy().unwrap(), false);
        std::fs::write(pending_path(), r#"{"version":"0.2.0","time":"x","pid":1}"#).unwrap();
        assert_eq!(mark_healthy().unwrap(), true);
        assert!(healthy_path().exists());
        let _ = std::fs::remove_file(pending_path());
        let _ = std::fs::remove_file(healthy_path());
    }

    fn zip_with(files: &[(&str, &[u8])]) -> Vec<u8> {
        use zip::write::SimpleFileOptions;
        let mut out = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut out);
            for (name, body) in files {
                w.start_file(*name, SimpleFileOptions::default()).unwrap();
                w.write_all(body).unwrap();
            }
            w.finish().unwrap();
        }
        out.into_inner()
    }

    #[test]
    fn extract_requires_both_files() {
        let bytes = zip_with(&[("xin.exe", b"x")]);
        let err = extract_package(&bytes, "0.9.9-test").unwrap_err();
        assert!(err.contains("xin-mcp.exe"), "{err}");
    }

    #[test]
    fn extract_rejects_traversal() {
        let bytes = zip_with(&[("xin.exe", b"x"), ("xin-mcp.exe", b"y"), ("../evil.exe", b"z")]);
        let err = extract_package(&bytes, "0.9.9-traversal").unwrap_err();
        assert!(err.contains("不允许"), "{err}");
    }

    #[test]
    fn extracts_the_two_expected_files() {
        let bytes = zip_with(&[("xin.exe", b"x"), ("xin-mcp.exe", b"y")]);
        let staged = extract_package(&bytes, "0.9.9-ok").unwrap();
        assert_eq!(staged.files.len(), 2);
        assert!(Path::new(&staged.dir).join("xin.exe").exists());
        assert!(Path::new(&staged.dir).join("xin-mcp.exe").exists());
        let _ = std::fs::remove_dir_all(&staged.dir);
    }

    /// Loopback HTTP server used by the end-to-end update test. It is deliberately
    /// tiny: two GET routes, `Connection: close`, no external crates.
    struct TestServer {
        base: String,
        addr: std::net::SocketAddr,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = std::net::TcpStream::connect(self.addr); // wake the accept loop
        }
    }

    impl TestServer {
        fn new(build: impl FnOnce(&str) -> std::collections::HashMap<String, Vec<u8>>) -> Self {
            use std::sync::atomic::{AtomicBool, Ordering};
            use std::sync::Arc;
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let base = format!("http://{addr}");
            let routes = build(&base);
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(mut stream) = stream else { continue };
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    let (status, body) = match routes.get(path) {
                        Some(b) => ("200 OK", b.clone()),
                        None => ("404 Not Found", Vec::new()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                }
            });
            Self { base, addr, stop }
        }
    }

    fn signed(mut m: Manifest, sk: &ed25519_dalek::SigningKey) -> Manifest {
        use ed25519_dalek::Signer;
        m.signature = base64::engine::general_purpose::STANDARD
            .encode(sk.sign(payload_for(&m).as_bytes()).to_bytes());
        m
    }

    #[tokio::test]
    async fn e2e_signed_manifest_over_loopback_http() {
        use ed25519_dalek::SigningKey;
        let sk = SigningKey::from_bytes(&[9u8; 32]);
        let pub_b64 = base64::engine::general_purpose::STANDARD.encode(sk.verifying_key().to_bytes());
        let zip = zip_with(&[("xin.exe", b"gui-binary"), ("xin-mcp.exe", b"mcp-binary")]);
        let sha = sha256_hex(&zip);
        let size = zip.len() as u64;
        let zip_for_routes = zip.clone();
        let sk_for_routes = sk.clone();

        // 版本号必须高于当前二进制，否则 check() 会判定"已是最新"（测试用固定大版本，避免跟着 Cargo 版本变）
        let new_ver = "9.9.9";
        let new_ver_for_routes = new_ver;
        let server = TestServer::new(move |base| {
            let m = signed(
                Manifest {
                    version: new_ver_for_routes.into(),
                    notes: "e2e".into(),
                    url: format!("{base}/pkg.zip"),
                    sha256: sha.clone(),
                    size,
                    signature: String::new(),
                },
                &sk_for_routes,
            );
            let old = signed(
                Manifest {
                    version: "0.0.9".into(),
                    notes: String::new(),
                    url: format!("{base}/pkg.zip"),
                    sha256: sha.clone(),
                    size,
                    signature: String::new(),
                },
                &sk_for_routes,
            );
            let mut routes = std::collections::HashMap::new();
            routes.insert("/manifest.json".to_string(), serde_json::to_vec(&m).unwrap());
            routes.insert("/old.json".to_string(), serde_json::to_vec(&old).unwrap());
            routes.insert("/pkg.zip".to_string(), zip_for_routes.clone());
            routes
        });

        let endpoint = format!("{}/manifest.json", server.base);
        let info = check(&endpoint, &pub_b64).await.expect("check");
        assert!(info.available);
        assert_eq!(info.latest, new_ver);
        assert_eq!(info.size, size);

        let root = std::env::temp_dir().join(format!(
            "xin-update-e2e-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let staged = download_and_stage_into(&endpoint, &pub_b64, root.clone(), |_, _| {})
            .await
            .expect("stage");
        assert_eq!(staged.files.len(), 2);
        assert_eq!(
            std::fs::read(root.join(new_ver).join("xin.exe")).unwrap(),
            b"gui-binary"
        );
        assert_eq!(
            std::fs::read(root.join(new_ver).join("xin-mcp.exe")).unwrap(),
            b"mcp-binary"
        );

        // A signed downgrade must be refused before writing anything.
        let old_endpoint = format!("{}/old.json", server.base);
        let err = download_and_stage_into(&old_endpoint, &pub_b64, root.clone(), |_, _| {})
            .await
            .unwrap_err();
        assert!(err.contains("最新"), "{err}");

        // Tampering with a signed field must fail verification.
        let mut bad = Manifest {
            version: "0.2.0".into(),
            notes: String::new(),
            url: "https://example.com/x.zip".into(),
            sha256: "a".repeat(64),
            size: 1,
            signature: String::new(),
        };
        bad = signed(bad, &sk);
        bad.size = 2;
        assert!(verify_manifest(&bad, &pub_b64).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}
