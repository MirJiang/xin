//! File-level sync via Git (spec §5 P3: pages/ + .app/index.sqlite in Git; search index excluded).
//! Shells out to the system `git` — no libgit2 dependency, and failures are reported verbatim.
use serde::Serialize;
use std::path::Path;
use std::process::Command;

#[derive(Serialize, Clone, Default)]
pub struct SyncStatus {
    pub initialized: bool,
    pub branch: String,
    pub remote: Option<String>,
    pub dirty: i64,
    pub ahead: i64,
    pub behind: i64,
    pub last_commit: Option<String>,
    pub last_time: Option<String>,
    pub error: Option<String>,
}

const GITIGNORE: &str = "# Xin sync: search index is derived data and must not be synced.\n.app/search-index/\n*.tmp\n# SQLite WAL side files: checkpointed into index.sqlite before commit.\n.app/index.sqlite-wal\n.app/index.sqlite-shm\n";

fn git(ws: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(ws)
        // keep commits working even when the user has no global git identity
        .env("GIT_AUTHOR_NAME", "xin")
        .env("GIT_AUTHOR_EMAIL", "xin@localhost")
        .env("GIT_COMMITTER_NAME", "xin")
        .env("GIT_COMMITTER_EMAIL", "xin@localhost")
        .output()
        .map_err(|e| format!("git not available: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if msg.is_empty() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            msg
        };
        return Err(format!("git {}: {msg}", args.join(" ")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn ensure_ignore(ws: &Path) -> Result<(), String> {
    let p = ws.join(".gitignore");
    let current = std::fs::read_to_string(&p).unwrap_or_default();
    let mut missing = String::new();
    for pattern in [".app/search-index/", "*.tmp", ".app/index.sqlite-wal", ".app/index.sqlite-shm"] {
        if !current.lines().any(|l| l.trim() == pattern) {
            missing.push_str(pattern);
            missing.push('\n');
        }
    }
    if !p.exists() {
        std::fs::write(&p, GITIGNORE).map_err(|e| e.to_string())?;
    } else if !missing.is_empty() {
        // Upgrade workspaces initialized before WAL was enabled.
        let mut next = current;
        if !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(&missing);
        std::fs::write(&p, next).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn status(ws: &Path) -> SyncStatus {
    let mut st = SyncStatus::default();
    if !ws.join(".git").exists() {
        st.branch = "main".into();
        return st;
    }
    st.initialized = true;
    st.branch = git(ws, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "main".into());
    st.remote = git(ws, &["remote", "get-url", "origin"]).ok().filter(|s| !s.is_empty());
    st.dirty = git(ws, &["status", "--porcelain"])
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count() as i64)
        .unwrap_or(0);
    if let Ok(s) = git(ws, &["rev-list", "--left-right", "--count", "@{u}...HEAD"]) {
        let mut it = s.split_whitespace();
        st.behind = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        st.ahead = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    }
    if let Ok(s) = git(ws, &["log", "-1", "--pretty=%s|%ad", "--date=format:%Y-%m-%d %H:%M"]) {
        let mut it = s.splitn(2, '|');
        st.last_commit = it.next().map(|v| v.to_string());
        st.last_time = it.next().map(|v| v.to_string());
    }
    st
}

pub fn init(ws: &Path) -> Result<SyncStatus, String> {
    ensure_ignore(ws)?;
    if !ws.join(".git").exists() {
        git(ws, &["init", "-b", "main"])?;
    }
    // initial commit so the repo is never empty (pull/merge needs a HEAD)
    git(ws, &["add", "-A"])?;
    let _ = git(ws, &["commit", "-m", "xin: init workspace"]); // no-op when nothing to commit
    Ok(status(ws))
}

pub fn set_remote(ws: &Path, url: &str) -> Result<SyncStatus, String> {
    if !ws.join(".git").exists() {
        return Err("workspace is not a git repository yet — run init first".into());
    }
    if git(ws, &["remote", "get-url", "origin"]).is_ok() {
        git(ws, &["remote", "set-url", "origin", url])?;
    } else {
        git(ws, &["remote", "add", "origin", url])?;
    }
    Ok(status(ws))
}

pub fn commit(ws: &Path, message: &str) -> Result<SyncStatus, String> {
    if !ws.join(".git").exists() {
        return Err("workspace is not a git repository yet — run init first".into());
    }
    ensure_ignore(ws)?;
    git(ws, &["add", "-A"])?;
    let changed = git(ws, &["status", "--porcelain"])?;
    if changed.trim().is_empty() {
        return Err("没有需要提交的变更".into());
    }
    let msg = if message.trim().is_empty() { "xin: sync" } else { message.trim() };
    git(ws, &["commit", "-m", msg])?;
    Ok(status(ws))
}

pub fn pull(ws: &Path) -> Result<SyncStatus, String> {
    if !ws.join(".git").exists() {
        return Err("workspace is not a git repository yet — run init first".into());
    }
    if git(ws, &["remote", "get-url", "origin"]).is_err() {
        return Err("还没有配置远程仓库".into());
    }
    // fast-forward only: never auto-merge silently; a real conflict must surface to the user
    git(ws, &["pull", "--ff-only", "--no-rebase"])?;
    Ok(status(ws))
}

pub fn push(ws: &Path) -> Result<SyncStatus, String> {
    if !ws.join(".git").exists() {
        return Err("workspace is not a git repository yet — run init first".into());
    }
    if git(ws, &["remote", "get-url", "origin"]).is_err() {
        return Err("还没有配置远程仓库".into());
    }
    let branch = git(ws, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    git(ws, &["push", "-u", "origin", branch.trim()])?;
    Ok(status(ws))
}
