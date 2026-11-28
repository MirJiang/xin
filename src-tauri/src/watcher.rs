//! 文件监听（事件层）。设计参考 VS Code / Obsidian / chokidar 的成熟做法：
//! - 原生事件（Windows ReadDirectoryChangesW / macOS FSEvents / Linux inotify）由 `notify` 提供；
//! - 去抖 + rename 合并交给 `notify-debouncer-full`（对应 chokidar 的 `atomic` / `awaitWriteFinish`）；
//! - 这里只做"把变化路径攒起来"，UI 侧按路径定向刷新，另外保留低频全量校准兜底。
//!
//! 忽略规则：`.git`、`node_modules`、`.app`、隐藏项、编辑器临时文件（`~$*`、`*.swp`）、
//! 我们自己的 `*.xin-tmp` —— 否则保存时会被自己的临时文件刷屏。

use notify::RecursiveMode;
use notify_debouncer_full::{
    new_debouncer, DebounceEventResult, DebouncedEvent, Debouncer, FileIdMap,
};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 去抖窗口（对齐 chokidar 默认的稳定窗口思路）
const DEBOUNCE: Duration = Duration::from_millis(400);
/// 最近事件的保留上限
const KEEP: usize = 512;

type Handle = Debouncer<notify::RecommendedWatcher, FileIdMap>;

fn recent_cell() -> &'static Mutex<Vec<(i64, String)>> {
    static R: OnceLock<Mutex<Vec<(i64, String)>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(Vec::new()))
}

fn watcher_cell() -> &'static Mutex<Option<(Handle, Vec<PathBuf>)>> {
    static W: OnceLock<Mutex<Option<(Handle, Vec<PathBuf>)>>> = OnceLock::new();
    W.get_or_init(|| Mutex::new(None))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 该路径要不要忽略（临时文件/版本库内部/隐藏项）
pub fn ignorable(p: &Path) -> bool {
    for c in p.components() {
        let s = c.as_os_str().to_string_lossy();
        if s == ".git" || s == "node_modules" || s == ".app" || s == "target" {
            return true;
        }
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if name.is_empty() {
        return true;
    }
    name.starts_with('.')
        || name.starts_with("~$")
        || name.ends_with(".xin-tmp")
        || name.ends_with(".swp")
        || name.ends_with(".tmp")
        || name == "desktop.ini"
}

fn record(events: &[DebouncedEvent]) {
    let Ok(mut q) = recent_cell().lock() else { return };
    let ts = now_ms();
    for ev in events {
        for p in &ev.event.paths {
            if ignorable(p) {
                continue;
            }
            let s = p.to_string_lossy().replace('\\', "/");
            if q.last().map(|(_, last)| last == &s).unwrap_or(false) {
                continue; // 同一个文件连续事件只记一次
            }
            q.push((ts, s));
        }
    }
    if q.len() > KEEP {
        let drop = q.len() - KEEP;
        q.drain(0..drop);
    }
}

/// 设置要监听的根目录（工作区 pages + 已接入文件夹）。增量 diff，换工作区也能跟着变。
pub fn set_roots(roots: Vec<PathBuf>) {
    let mut want: Vec<PathBuf> = roots
        .into_iter()
        .filter(|p| p.is_dir())
        .collect();
    want.sort();
    want.dedup();

    let mut guard = match watcher_cell().lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.is_none() {
        let handler = |res: DebounceEventResult| match res {
            Ok(events) => record(&events),
            Err(_) => {
                // 缓冲区溢出之类：记一个"全部变化"的哨兵，UI 收到后会做全量校准
                if let Ok(mut q) = recent_cell().lock() {
                    q.push((now_ms(), "".to_string()));
                }
            }
        };
        match new_debouncer(DEBOUNCE, None, handler) {
            Ok(d) => *guard = Some((d, Vec::new())),
            Err(_) => return,
        }
    }
    let Some((deb, watching)) = guard.as_mut() else { return };

    // 新增
    for r in &want {
        if !watching.contains(r) {
            if deb.watch(r, RecursiveMode::Recursive).is_ok() {
                watching.push(r.clone());
            }
        }
    }
    // 移除
    let gone: Vec<PathBuf> = watching
        .iter()
        .filter(|p| !want.contains(p))
        .cloned()
        .collect();
    for p in gone {
        let _ = deb.unwatch(&p);
        watching.retain(|w| w != &p);
    }
}

/// 取 `since_ms` 之后发生变化的路径。空字符串代表"可能漏事件，请全量校准"。
pub fn recent(since_ms: i64, max: usize) -> Vec<String> {
    let Ok(q) = recent_cell().lock() else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for (ts, p) in q.iter().rev() {
        if *ts <= since_ms {
            break;
        }
        out.push(p.clone());
        if out.len() >= max.max(1) {
            break;
        }
    }
    out.reverse();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_temp_and_vcs_paths() {
        assert!(ignorable(Path::new("C:/ws/.git/index")));
        assert!(ignorable(Path::new("C:/ws/node_modules/a.js")));
        assert!(ignorable(Path::new("C:/ws/页面/报告.md.xin-tmp")));
        assert!(ignorable(Path::new("C:/ws/~$报告.docx")));
        assert!(ignorable(Path::new("C:/ws/.DS_Store")));
        assert!(!ignorable(Path::new("C:/ws/页面/报告.md")));
        assert!(!ignorable(Path::new("C:/ws/vault/readme.md")));
    }
}
