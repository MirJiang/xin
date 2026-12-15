//! 外部文件引用（external file references）。
//!
//! 目标：把一个**任意位置**的文件接进来打开/编辑，文件本身待在原地——
//! 不复制进工作区、不为 `.md` 生成 sidecar、不进 `page` 表。
//! 工作区只记一条"门牌"（`ext_file`），重启后靠它恢复。
//!
//! 设计要点
//! - 路径即身份：`path` UNIQUE，同一文件重复拖入只是刷新元信息。
//! - 原文件为准：写回直接落原路径（临时文件 + rename 原子替换）。
//! - 写前可回滚：每个文件每次覆盖前备份到 `ws/.app/ext-backup/<id>/`，按份数轮转。
//! - 冲突必拦：`expect_mtime` + `expect_hash` 双校验，不一致返回 `EXT_CONFLICT:<mtime>`。
//! - 编码/EOL 保真：探测后原样写回，否则每次保存都会把整个文件 diff 掉。

use crate::core::{Core, ExtSettings};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::fs::File;
use std::path::{Path, PathBuf};

/// 超过这个大小就只对前 1MB 求 hash（避免打开大文件时卡住）
const HASH_FULL_MAX: u64 = 32 * 1024 * 1024;
/// 一次最多接入多少个文件
const ADOPT_MAX: usize = 50;

// ---------------------------------------------------------------- 类型 ——

#[derive(Serialize, Clone, Debug)]
pub struct ExtFile {
    pub id: i64,
    /// 规范化绝对路径（统一 `/` 分隔，便于跨平台比较与展示）
    pub path: String,
    pub name: String,
    pub fmt: String,
    /// text | md | table | pdf | image | audio | video | office | unknown
    pub kind: String,
    pub bytes: i64,
    pub hash: Option<String>,
    pub mtime: i64,
    pub enc: Option<String>,
    pub eol: Option<String>,
    pub writable: bool,
    pub pinned: bool,
    pub missing: bool,
    pub opened_at: i64,
    /// 第二种显示方式：`md`（渲染）/ `table`（表格）/ `code`（只读高亮）/ 空（无）
    pub preview: String,
}

/// 根据类型与扩展名决定"预览"按钮给什么。
fn preview_of(fmt: &str, kind: &str) -> &'static str {
    match kind {
        "md" => "md",
        "table" => "table",
        "text" => {
            if crate::preview::highlightable(fmt) {
                "code"
            } else {
                ""
            }
        }
        _ => "",
    }
}

#[derive(Serialize)]
pub struct ExtSkip {
    pub path: String,
    pub reason: String,
}

/// 拖入时先探一下：里面有几个文件、几个文件夹、第一个叫什么（只 stat，不接入）
#[derive(Serialize, Default, Debug)]
pub struct DropProbe {
    pub files: i64,
    pub folders: i64,
    pub sample: String,
    pub sample_is_dir: bool,
    pub sample_kind: String,
}

pub fn probe_paths(paths: &[String]) -> DropProbe {
    let mut out = DropProbe::default();
    for raw in paths {
        let p = path_of(raw);
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| raw.clone());
        if meta.is_dir() {
            out.folders += 1;
            if out.sample.is_empty() {
                out.sample = name;
                out.sample_is_dir = true;
                out.sample_kind = "folder".into();
            }
        } else {
            out.files += 1;
            if out.sample.is_empty() {
                out.sample = name;
                out.sample_is_dir = false;
                out.sample_kind = sniff_kind(&p, &fmt_of(&p));
            }
        }
    }
    out
}

#[derive(Serialize)]
pub struct ExtAdopt {
    pub files: Vec<ExtFile>,
    /// 拖进来的文件夹（= 新接入的外部文件夹）
    pub folders: Vec<ExtFolder>,
    pub skipped: Vec<ExtSkip>,
}

#[derive(Serialize)]
pub struct ExtText {
    pub id: i64,
    /// 统一成 `\n`（编辑器友好）；写回时按 `eol` 还原
    pub text: String,
    pub enc: String,
    pub eol: String,
    pub bytes: i64,
    pub hash: String,
    pub mtime: i64,
}

/// 大文件（超过 `ext.max_text_mb`）只读打开时返回的索引信息。
#[derive(Serialize, Debug)]
pub struct BigFileInfo {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub bytes: i64,
    /// 总行数（0 基行号的上限）
    pub lines: i64,
    pub enc: String,
    pub eol: String,
    pub mtime: i64,
    /// 大文件一律只读：内容不进编辑器，也不走写回
    pub read_only: bool,
}

/// 大文件按行号取回的一批内容（前端虚拟滚动按可视区要）。
#[derive(Serialize, Debug)]
pub struct BigFileLines {
    /// 这一批第一行的 0 基行号
    pub start: i64,
    pub lines: Vec<String>,
    pub total: i64,
    /// 本批里被截断的超长行数量
    pub truncated: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BigLineEdit {
    /// 0 基行号
    pub line: i64,
    pub text: String,
}

#[derive(Serialize, Debug)]
pub struct BigSearchHit {
    pub line: i64,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OpenTab {
    /// page | db | ext
    pub kind: String,
    pub ref_id: i64,
    pub ord: i64,
    #[serde(default)]
    pub active: bool,
}

/// 工作区里"不是页面"的文件（`pages/` 下除 `.md` / `.json` 之外的东西）。
/// 只是清单，点一下才走 `ext_adopt` —— 和外部文件一样是"引用"，不复制。
#[derive(Serialize, Debug)]
pub struct WsFile {
    pub path: String,
    pub rel: String,
    pub name: String,
    pub kind: String,
    pub bytes: i64,
    pub mtime: i64,
}

/// 接入的文件夹（轻量 vault）：树里点到的文件才真正 `ext_adopt`。
#[derive(Serialize, Debug, Clone)]
pub struct ExtFolder {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub added_at: i64,
    pub missing: bool,
}

#[derive(Serialize, Debug)]
pub struct VaultDir {
    pub path: String,
    pub name: String,
}

#[derive(Serialize, Debug)]
pub struct VaultChildren {
    pub dirs: Vec<VaultDir>,
    pub files: Vec<WsFile>,
    pub truncated: bool,
}

fn folder_row(r: &rusqlite::Row) -> rusqlite::Result<ExtFolder> {
    Ok(ExtFolder {
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        added_at: r.get(3)?,
        missing: r.get::<_, i64>(4)? != 0,
    })
}

/// 已接入文件夹的"根"（用于限制 `vault_children` 只能在授权目录里翻）
pub fn granted_roots(db: &Connection) -> Vec<PathBuf> {
    let mut st = match db.prepare("SELECT path FROM ext_folder") {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    st.query_map([], |r| r.get::<_, String>(0))
        .map(|it| it.flatten().map(|s| path_of(&s)).collect())
        .unwrap_or_default()
}

pub fn add_folder(db: &Connection, raw: &str) -> Result<ExtFolder, String> {
    let p = path_of(raw);
    let meta = std::fs::metadata(&p).map_err(|e| format!("读不到这个目录：{e}"))?;
    if !meta.is_dir() {
        return Err("这不是一个文件夹".into());
    }
    let norm = norm_abs(&p);
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| norm.clone());
    db.execute(
        "INSERT INTO ext_folder(path,name,added_at) VALUES(?1,?2,?3)
         ON CONFLICT(path) DO UPDATE SET name=?2, missing=0",
        params![norm, name, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    let id: i64 = db
        .query_row("SELECT id FROM ext_folder WHERE path=?1", [&norm], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    db.query_row(
        "SELECT id,path,name,added_at,missing FROM ext_folder WHERE id=?1",
        [id],
        folder_row,
    )
    .map_err(|e| e.to_string())
}

pub fn list_folders(db: &Connection) -> Result<Vec<ExtFolder>, String> {
    let mut st = db
        .prepare("SELECT id,path,name,added_at,missing FROM ext_folder ORDER BY added_at ASC")
        .map_err(|e| e.to_string())?;
    let rows: Vec<ExtFolder> = st
        .query_map([], folder_row)
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    // 顺手刷新 missing 标记（目录被移走/拔盘）
    let mut out = Vec::with_capacity(rows.len());
    for f in rows {
        let exists = path_of(&f.path).is_dir();
        if exists != !f.missing {
            let _ = db.execute(
                "UPDATE ext_folder SET missing=?2 WHERE id=?1",
                params![f.id, (!exists) as i64],
            );
        }
        out.push(ExtFolder { missing: !exists, ..f });
    }
    Ok(out)
}

pub fn remove_folder(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM ext_folder WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// 列一个目录的直接子项（只允许在已接入的文件夹里翻）。
pub fn vault_children(db: &Connection, raw: &str, limit: usize) -> Result<VaultChildren, String> {
    let dir = path_of(raw);
    let canon = std::fs::canonicalize(&dir).map_err(|e| format!("打不开这个目录：{e}"))?;
    let canon = PathBuf::from(norm_abs(&canon));
    // 授权检查：必须落在某个已接入文件夹之内
    let roots = granted_roots(db);
    let ok = roots.iter().any(|r| {
        let root = PathBuf::from(norm_abs(r));
        canon == root || canon.starts_with(&root)
    });
    if !ok {
        return Err("EXT_FORBIDDEN:这个目录不在已接入的文件夹里".into());
    }
    let rd = std::fs::read_dir(&canon).map_err(|e| format!("打不开这个目录：{e}"))?;
    let mut dirs: Vec<VaultDir> = Vec::new();
    let mut files: Vec<WsFile> = Vec::new();
    let mut count = 0usize;
    let mut truncated = false;
    for entry in rd.flatten() {
        count += 1;
        if count > 4000 {
            truncated = true;
            break;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue; // 隐藏文件不展示，避免 .git/ 这类噪音
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            if dirs.len() >= limit {
                truncated = true;
                continue;
            }
            dirs.push(VaultDir { path: norm_abs(&path), name });
        } else if ft.is_file() {
            if files.len() >= limit {
                truncated = true;
                continue;
            }
            let fmt = fmt_of(&path);
            let meta = entry.metadata().ok();
            files.push(WsFile {
                path: norm_abs(&path),
                rel: name.clone(),
                name,
                kind: sniff_kind(&path, &fmt),
                bytes: meta.as_ref().map(|m| m.len() as i64).unwrap_or(0),
                mtime: meta.as_ref().map(mtime_ms).unwrap_or(0),
            });
        }
    }
    dirs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(VaultChildren { dirs, files, truncated })
}

// ------------------------------------------------------------ 删除（移到回收站）——

/// 把文件/目录移到**回收站**（Windows `SHFileOperationW` + `FOF_ALLOWUNDO`），
/// 不是永久删除——用户后悔还能从回收站捞回来。
#[cfg(windows)]
pub fn trash_path(p: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{
        SHFileOperationW, SHFILEOPSTRUCTW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI,
        FOF_SILENT, FO_DELETE,
    };

    let mut from: Vec<u16> = p.as_os_str().encode_wide().collect();
    // 防御：SHFileOperation 不认 `\\?\` 前缀，进来先剥掉
    let prefixed: Vec<u16> = r"\\?\".encode_utf16().collect();
    if from.starts_with(&prefixed) {
        from.drain(0..prefixed.len());
    }
    from.push(0);
    from.push(0); // pFrom 要求双 NUL 结尾

    let mut op = SHFILEOPSTRUCTW::default();
    op.wFunc = FO_DELETE;
    op.pFrom = PCWSTR(from.as_ptr());
    // 结构体里 fFlags 是 u16，标志位是位集
    op.fFlags = ((FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0) as u16;

    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(format!("删除失败（错误码 {rc}）"));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err("删除被取消".into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn trash_path(_p: &Path) -> Result<(), String> {
    Err("当前平台暂不支持删除到回收站".into())
}

/// 删除一个已接入的外部文件：先移入回收站，再移除记录（撤授权 + 删索引）。
pub fn delete_ext(db: &Connection, id: i64) -> Result<(), String> {
    let f = get(db, id)?;
    let p = path_of(&f.path);
    if !p.exists() {
        return Err("EXT_GONE:文件已经不在了，可以直接用「移除」".into());
    }
    trash_path(&p)?;
    forget(db, id)
}

/// 删除工作区里的一个散落文件：只允许 `ws/pages` 之内、且不是页面本体/sidecar。
pub fn delete_workspace_file(ws: &Path, raw: &str) -> Result<(), String> {
    let p = path_of(raw);
    let pages = std::fs::canonicalize(ws.join("pages")).map_err(|e| format!("工作区不可用：{e}"))?;
    let canon = std::fs::canonicalize(&p).map_err(|e| format!("文件已经不在了：{e}"))?;
    if !canon.starts_with(&pages) {
        return Err("EXT_FORBIDDEN:只能删除工作区页面目录里的文件".into());
    }
    let fmt = fmt_of(&canon);
    if fmt == "md" || fmt == "json" {
        return Err("EXT_FORBIDDEN:页面本体请用页面菜单删除".into());
    }
    if !canon.is_file() {
        return Err("EXT_FORBIDDEN:这不是一个文件".into());
    }
    // canonicalize 在 Windows 上会返回 `\\?\C:\...`，SHFileOperation 不认这个前缀
    trash_path(Path::new(&norm_abs(&canon)))
}

/// 删除已接入文件夹里的东西（文件或整个子目录）：必须先落在授权目录内。
pub fn delete_under_vault(db: &Connection, raw: &str) -> Result<(), String> {
    let path = path_of(raw);
    let canon = std::fs::canonicalize(&path).map_err(|e| format!("文件已经不在了：{e}"))?;
    let canon = PathBuf::from(norm_abs(&canon));
    let roots = granted_roots(db);
    let ok = roots.iter().any(|r| {
        let root = PathBuf::from(norm_abs(r));
        canon == root || canon.starts_with(&root)
    });
    if !ok {
        return Err("EXT_FORBIDDEN:这个路径不在已接入的文件夹里".into());
    }
    trash_path(&canon)?;
    // 万一删的正好是某条已接入记录，顺手把它移除
    if let Ok(Some(f)) = find_by_path(db, &canon.to_string_lossy()) {
        let _ = forget(db, f.id);
    }
    Ok(())
}

pub fn scan_workspace_files(ws: &Path, limit: usize) -> Vec<WsFile> {    let root = ws.join("pages");
    let mut out: Vec<WsFile> = Vec::new();
    let mut stack = vec![root.clone()];
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            seen += 1;
            if seen > 5000 {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue; // 隐藏文件/临时文件
            }
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(path);
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let fmt = fmt_of(&path);
            if fmt == "md" || fmt == "json" {
                continue; // 页面本体与 sidecar
            }
            let Ok(meta) = entry.metadata() else { continue };
            let rel = path
                .strip_prefix(ws)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            out.push(WsFile {
                path: norm_abs(&path),
                rel,
                name,
                kind: sniff_kind(&path, &fmt),
                bytes: meta.len() as i64,
                mtime: mtime_ms(&meta),
            });
        }
    }
    out.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    out.truncate(limit.max(1));
    out
}

const COLS: &str = "id,path,name,fmt,kind,bytes,hash,mtime,enc,eol,writable,pinned,missing,opened_at";

fn row_to_ext(r: &rusqlite::Row) -> rusqlite::Result<ExtFile> {
    let fmt: String = r.get(3)?;
    let kind: String = r.get(4)?;
    Ok(ExtFile {
        preview: preview_of(&fmt, &kind).to_string(),
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        fmt,
        kind,
        bytes: r.get(5)?,
        hash: r.get(6)?,
        mtime: r.get(7)?,
        enc: r.get(8)?,
        eol: r.get(9)?,
        writable: r.get::<_, i64>(10)? != 0,
        pinned: r.get::<_, i64>(11)? != 0,
        missing: r.get::<_, i64>(12)? != 0,
        opened_at: r.get(13)?,
    })
}

// ---------------------------------------------------------------- 工具 ——

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// 规范化绝对路径：能 canonicalize 就 canonicalize（解掉 `..`/符号链接），
/// 失败（例如网络盘暂时不可达）就退化为原样绝对路径。
pub fn norm_abs(p: &Path) -> String {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().map(|c| c.join(p)).unwrap_or_else(|_| p.to_path_buf())
    };
    let real = std::fs::canonicalize(&abs).unwrap_or(abs);
    let s = real.to_string_lossy().to_string();
    // Windows 的 canonicalize 会带 `\\?\` 前缀；展示与入库都去掉它
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    s.replace('\\', "/")
}

fn path_of(rel: &str) -> PathBuf {
    PathBuf::from(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
}

fn fmt_of(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// 扩展名 → 渲染类型。未知扩展名会在 `sniff_kind` 里再看一眼内容。
pub fn classify(fmt: &str) -> &'static str {
    match fmt {
        "md" | "markdown" | "mdx" => "md",
        "csv" | "tsv" => "table",
        "pdf" => "pdf",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "avif" => "image",
        "mp3" | "wav" | "m4a" | "flac" | "ogg" | "aac" => "audio",
        "mp4" | "webm" | "mov" | "m4v" | "mkv" => "video",
        "docx" | "xlsx" | "pptx" | "doc" | "xls" | "ppt" | "odt" | "ods" | "rtf" => "office",
        "txt" | "log" | "ini" | "conf" | "cfg" | "env" | "toml" | "yaml" | "yml" | "json"
        | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "css" | "scss" | "less" | "html" | "htm"
        | "xml" | "sql" | "sh" | "ps1" | "bat" | "cmd" | "py" | "rs" | "go" | "java" | "kt"
        | "c" | "h" | "cpp" | "hpp" | "cc" | "cs" | "rb" | "php" | "swift" | "lua" | "r"
        | "vue" | "svelte" | "dart" | "gradle" | "properties" | "lock" | "diff" | "patch" => "text",
        _ => "unknown",
    }
}

/// 没有可信扩展名时按内容判断：前 4KB 有 NUL 就当二进制。
fn sniff_kind(path: &Path, fmt: &str) -> String {
    let by_ext = classify(fmt);
    if by_ext != "unknown" {
        return by_ext.to_string();
    }
    let mut buf = [0u8; 4096];
    let n = match std::fs::File::open(path).and_then(|mut f| f.read(&mut buf)) {
        Ok(n) => n,
        Err(_) => return "unknown".into(),
    };
    let head = &buf[..n];
    if head.contains(&0) {
        return "unknown".into();
    }
    // 无 NUL 且能按 UTF-8 解码 → 当文本
    if std::str::from_utf8(head).is_ok() || encoding_rs::GB18030.decode(head).2 {
        "text".into()
    } else {
        "unknown".into()
    }
}

pub fn is_text_kind(kind: &str) -> bool {
    matches!(kind, "text" | "md" | "table")
}

/// 文件内容 hash + 字节数（大文件只取前 1MB，够做变更检测）
fn hash_file(path: &Path) -> Result<(String, i64), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("无法读取文件信息：{e}"))?;
    let len = meta.len();
    let mut f = std::fs::File::open(path).map_err(|e| format!("无法打开文件：{e}"))?;
    let mut hasher = Sha256::new();
    if len <= HASH_FULL_MAX {
        std::io::copy(&mut f, &mut hasher).map_err(|e| e.to_string())?;
    } else {
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        while total < 1024 * 1024 {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            total += n as u64;
        }
    }
    Ok((hex(&hasher.finalize()), len as i64))
}

fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 解码文本：BOM → 严格 UTF-8 → GB18030（Windows 中文 ANSI 的真凶）。
/// 返回 (文本, 编码标签, 是否有替换字符)。
fn decode_text(bytes: &[u8]) -> (String, String, bool) {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let (cow, _, had_err) = encoding_rs::UTF_8.decode(rest);
        return (cow.into_owned(), "utf-8-bom".into(), had_err);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (cow, _, had_err) = encoding_rs::UTF_16LE.decode(rest);
        return (cow.into_owned(), "utf-16le".into(), had_err);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (cow, _, had_err) = encoding_rs::UTF_16BE.decode(rest);
        return (cow.into_owned(), "utf-16be".into(), had_err);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), "utf-8".into(), false);
    }
    let (cow, _, had_err) = encoding_rs::GB18030.decode(bytes);
    (cow.into_owned(), "gb18030".into(), had_err)
}

fn encode_text(text: &str, enc: &str) -> Vec<u8> {
    match enc {
        "utf-8-bom" => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(text.as_bytes());
            v
        }
        // 注意：encoding_rs 的 `encode()` 用的是该编码的 output encoding，
        // 而 UTF-16 的 output encoding 是 UTF-8 —— 直接调用会写成「UTF-16 BOM + UTF-8」。
        // 这里按 UTF-16 码元手工编码。
        "utf-16le" => utf16_bytes(text, true),
        "utf-16be" => utf16_bytes(text, false),
        "gb18030" => encoding_rs::GB18030.encode(text).0.into_owned(),
        _ => text.as_bytes().to_vec(),
    }
}

/// 写回大文件的单行片段：BOM 只在文件头保留，不能插到每一行。
fn encode_line_fragment(text: &str, enc: &str) -> Vec<u8> {
    let mut out = encode_text(text, enc);
    let bom = match enc {
        "utf-8-bom" => 3,
        "utf-16le" | "utf-16be" => 2,
        _ => 0,
    };
    if bom > 0 { out.drain(..bom); }
    out
}

fn utf16_bytes(text: &str, le: bool) -> Vec<u8> {
    let mut v = Vec::with_capacity(text.len() * 2);
    v.push(if le { 0xFF } else { 0xFE });
    v.push(if le { 0xFE } else { 0xFF });
    for u in text.encode_utf16() {
        v.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
    }
    v
}

fn detect_eol(bytes: &[u8]) -> String {
    let mut crlf = 0usize;
    let mut lf = 0usize;
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'\n' {
            if i > 0 && bytes[i - 1] == b'\r' {
                crlf += 1;
            } else {
                lf += 1;
            }
        }
    }
    if crlf > lf {
        "crlf".into()
    } else {
        "lf".into()
    }
}

fn apply_eol(text: &str, eol: &str) -> String {
    let lf = text.replace("\r\n", "\n");
    if eol == "crlf" {
        lf.replace('\n', "\r\n")
    } else {
        lf
    }
}

// ---------------------------------------------------------------- 备份 ——

/// 非 Windows 兜底用（Windows 走 GetLocalTime）。
#[allow(dead_code)]
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    // Howard Hinnant 的 civil_from_days
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 非 Windows 兜底用（UTC）。
#[allow(dead_code)]
fn stamp(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// 备份名用的"现在"：本地时区的年月日时分秒。
/// Windows 直接问 `GetLocalTime`（夏令时由系统处理），其它平台退回 UTC。
fn stamp_now() -> String {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let t = unsafe { GetLocalTime() };
        return format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
    }
    #[cfg(not(windows))]
    {
        stamp(now_ms())
    }
}

fn backup_dir(ws: &Path, id: i64) -> PathBuf {
    ws.join(".app").join("ext-backup").join(id.to_string())
}

/// 覆盖前把原文件复制一份，并按 `keep` 份轮转。返回备份文件路径。
fn backup_file(ws: &Path, id: i64, src: &Path, keep: i64) -> Result<PathBuf, String> {
    let dir = backup_dir(ws, id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建备份目录：{e}"))?;
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    // 同一秒内可能连写两次：撞名就加序号，别把上一次备份覆盖掉
    let base = stamp_now();
    let mut dest = dir.join(format!("{base}-{name}"));
    let mut n = 2;
    while dest.exists() {
        dest = dir.join(format!("{base}-{n}-{name}"));
        n += 1;
        if n > 99 {
            break;
        }
    }
    std::fs::copy(src, &dest).map_err(|e| format!("备份失败：{e}"))?;
    // 轮转：按文件名（时间戳前缀）排序，删最旧的
    if keep > 0 {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut names: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect();
            names.sort();
            let extra = names.len() as i64 - keep;
            for p in names.into_iter().take(extra.max(0) as usize) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    Ok(dest)
}

// ---------------------------------------------------------------- schema ——

pub fn ensure_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS ext_file(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           path TEXT NOT NULL UNIQUE,
           name TEXT NOT NULL,
           fmt TEXT NOT NULL DEFAULT '',
           kind TEXT NOT NULL DEFAULT 'unknown',
           bytes INTEGER NOT NULL DEFAULT 0,
           hash TEXT,
           mtime INTEGER NOT NULL DEFAULT 0,
           enc TEXT,
           eol TEXT,
           writable INTEGER NOT NULL DEFAULT 1,
           pinned INTEGER NOT NULL DEFAULT 0,
           missing INTEGER NOT NULL DEFAULT 0,
           opened_at INTEGER NOT NULL,
           read_at INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS idx_ext_opened ON ext_file(pinned DESC, opened_at DESC);
         CREATE TABLE IF NOT EXISTS ext_text(
           file_id INTEGER PRIMARY KEY,
           hash TEXT NOT NULL DEFAULT '',
           mtime INTEGER NOT NULL DEFAULT 0,
           bytes INTEGER NOT NULL DEFAULT 0,
           ok INTEGER NOT NULL DEFAULT 1,
           text TEXT NOT NULL DEFAULT '');
         CREATE TABLE IF NOT EXISTS open_tab(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           kind TEXT NOT NULL,
           ref_id INTEGER NOT NULL,
           ord INTEGER NOT NULL,
           active INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS ext_folder(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           path TEXT NOT NULL UNIQUE,
           name TEXT NOT NULL,
           added_at INTEGER NOT NULL,
           missing INTEGER NOT NULL DEFAULT 0);",
    )
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- 核心逻辑 ——

fn get(db: &Connection, id: i64) -> Result<ExtFile, String> {
    db.query_row(&format!("SELECT {COLS} FROM ext_file WHERE id=?1"), [id], row_to_ext)
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => format!("EXT_NOT_FOUND:{id}"),
            other => other.to_string(),
        })
}

fn find_by_path(db: &Connection, path: &str) -> Result<Option<ExtFile>, String> {
    let norm = norm_abs(&path_of(path));
    match db.query_row(&format!("SELECT {COLS} FROM ext_file WHERE path=?1"), [&norm], row_to_ext) {
        Ok(f) => Ok(Some(f)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// 更新一条记录的文件元信息（路径不变）
fn touch(
    db: &Connection,
    id: i64,
    kind: &str,
    bytes: i64,
    hash: &str,
    mtime: i64,
    enc: Option<&str>,
    eol: Option<&str>,
) -> Result<(), String> {
    db.execute(
        "UPDATE ext_file SET kind=?2, bytes=?3, hash=?4, mtime=?5, enc=?6, eol=?7,
             missing=0, opened_at=?8, read_at=?8 WHERE id=?1",
        params![id, kind, bytes, hash, mtime, enc, eol, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 接入一批路径（拖入 / 文件对话框的落点）。目录、不存在、超量都会逐个给出原因。
pub fn adopt_into(
    db: &Connection,
    _ws: &Path,
    settings: &ExtSettings,
    paths: &[String],
) -> Result<ExtAdopt, String> {
    let mut files = Vec::new();
    let mut folders: Vec<ExtFolder> = Vec::new();
    let mut skipped: Vec<ExtSkip> = Vec::new();
    for (i, raw) in paths.iter().enumerate() {
        if i >= ADOPT_MAX {
            skipped.push(ExtSkip { path: raw.clone(), reason: format!("一次最多接入 {ADOPT_MAX} 个文件") });
            continue;
        }
        let p = path_of(raw);
        if !p.exists() {
            skipped.push(ExtSkip { path: raw.clone(), reason: "文件不存在".into() });
            continue;
        }
        let meta = match std::fs::metadata(&p) {
            Ok(m) => m,
            Err(e) => {
                skipped.push(ExtSkip { path: raw.clone(), reason: format!("读不到文件信息：{e}") });
                continue;
            }
        };
        if meta.is_dir() {
            // 拖进来的文件夹 = 接入成"外部文件夹"（和点「接入文件夹」是同一件事）
            match add_folder(db, raw) {
                Ok(f) => folders.push(f),
                Err(e) => skipped.push(ExtSkip { path: raw.clone(), reason: e }),
            }
            continue;
        }
        if !meta.is_file() {
            skipped.push(ExtSkip { path: raw.clone(), reason: "不是普通文件".into() });
            continue;
        }
        let norm = norm_abs(&p);
        let fmt = fmt_of(Path::new(&norm));
        let kind = sniff_kind(Path::new(&norm), &fmt);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| norm.clone());
        let (hash, bytes) = hash_file(&p)?;
        let mtime = mtime_ms(&meta);

        // 文本类顺手把编码/EOL 记下来，打开时不用再猜
        let (mut enc, mut eol) = (None::<String>, None::<String>);
        if is_text_kind(&kind) && bytes <= settings.max_text_mb * 1024 * 1024 {
            if let Ok(bytes_vec) = std::fs::read(&p) {
                let (_, e, had) = decode_text(&bytes_vec);
                if !had {
                    enc = Some(e);
                    eol = Some(detect_eol(&bytes_vec));
                }
            }
        }
        let writable = is_text_kind(&kind) && settings.allow_write;

        db.execute(
            "INSERT INTO ext_file(path,name,fmt,kind,bytes,hash,mtime,enc,eol,writable,opened_at)
               VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(path) DO UPDATE SET
               name=?2, fmt=?3, kind=?4, bytes=?5, hash=?6, mtime=?7,
               enc=COALESCE(?8, enc), eol=COALESCE(?9, eol),
               writable=?10, missing=0, opened_at=?11",
            params![norm, name, fmt, kind, bytes, hash, mtime, enc, eol, writable as i64, now_ms()],
        )
        .map_err(|e| e.to_string())?;
        let id: i64 = db
            .query_row("SELECT id FROM ext_file WHERE path=?1", [&norm], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        crate::assets::grant(id, path_of(&norm));
        files.push(get(db, id)?);
    }
    Ok(ExtAdopt { files, folders, skipped })
}

pub fn list(db: &Connection) -> Result<Vec<ExtFile>, String> {
    let mut st = db
        .prepare(&format!("SELECT {COLS} FROM ext_file ORDER BY pinned DESC, opened_at DESC"))
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([], row_to_ext)
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    // 顺手刷一下 missing（文件被移走/删掉时侧栏要能立刻标出来，不用手动刷新）
    let mut out = Vec::with_capacity(rows.len());
    for f in rows {
        let exists = path_of(&f.path).is_file();
        if exists == f.missing {
            let _ = db.execute(
                "UPDATE ext_file SET missing=?2 WHERE id=?1",
                params![f.id, (!exists) as i64],
            );
            out.push(ExtFile { missing: !exists, ..f });
        } else {
            out.push(f);
        }
    }
    Ok(out)
}

pub fn meta(db: &Connection, id: i64) -> Result<ExtFile, String> {
    get(db, id)
}

/// 重新 stat 一次：文件被移走/删除时标 `missing`，不让 UI 一直显示旧状态。
pub fn refresh(db: &Connection, id: i64) -> Result<ExtFile, String> {
    let row = get(db, id)?;
    let p = path_of(&row.path);
    let exists = p.is_file();
    if !exists && !row.missing {
        db.execute("UPDATE ext_file SET missing=1 WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    }
    if exists && row.missing {
        db.execute("UPDATE ext_file SET missing=0 WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    }
    get(db, id)
}

pub fn read_text(db: &Connection, id: i64, max_mb: i64) -> Result<ExtText, String> {
    let row = refresh(db, id)?;
    if row.missing {
        return Err(format!("EXT_GONE:{}", row.path));
    }
    if !is_text_kind(&row.kind) {
        return Err(format!("EXT_BINARY:{}", row.kind));
    }
    let p = path_of(&row.path);
    let meta = std::fs::metadata(&p).map_err(|e| format!("无法读取文件：{e}"))?;
    let limit = (max_mb.max(1) * 1024 * 1024) as u64;
    if meta.len() > limit {
        return Err(format!("EXT_TOO_LARGE:{}", meta.len()));
    }
    let bytes = std::fs::read(&p).map_err(|e| format!("无法读取文件：{e}"))?;
    let (text, enc, had_err) = decode_text(&bytes);
    if had_err {
        // 编码不确定：只读打开，避免把乱码写回去毁文件
        db.execute("UPDATE ext_file SET writable=0 WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    }
    let eol = detect_eol(&bytes);
    let (hash, n) = hash_file(&p)?;
    let mtime = mtime_ms(&meta);
    db.execute(
        "UPDATE ext_file SET bytes=?2, hash=?3, mtime=?4, enc=?5, eol=?6, read_at=?7, missing=0 WHERE id=?1",
        params![id, n, hash, mtime, enc, eol, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(ExtText {
        id,
        text: text.replace("\r\n", "\n"),
        enc,
        eol,
        bytes: n,
        hash,
        mtime,
    })
}

#[derive(Serialize, Debug)]
pub struct WriteOut {
    pub file: ExtFile,
    pub backup: Option<String>,
}

/// 写回原文件。`expect_mtime`/`expect_hash` 是打开时拿到的快照，对不上就拒绝写。
pub fn write_text(
    db: &Connection,
    ws: &Path,
    settings: &ExtSettings,
    id: i64,
    text: &str,
    enc: Option<&str>,
    eol: Option<&str>,
    expect_mtime: i64,
    expect_hash: Option<&str>,
) -> Result<WriteOut, String> {
    let row = get(db, id)?;
    if !is_text_kind(&row.kind) {
        return Err("EXT_READONLY:这种格式不支持直接编辑".into());
    }
    let p = path_of(&row.path);
    let meta = std::fs::metadata(&p).map_err(|_| format!("EXT_GONE:{}", row.path))?;
    if !settings.allow_write || !row.writable {
        return Err("EXT_READONLY:这个文件被设为只读".into());
    }
    let cur_mtime = mtime_ms(&meta);
    let (cur_hash, _) = hash_file(&p)?;
    if cur_mtime != expect_mtime || expect_hash.map(|h| h != cur_hash).unwrap_or(false) {
        return Err(format!("EXT_CONFLICT:{cur_mtime}"));
    }
    let enc = enc.or(row.enc.as_deref()).unwrap_or("utf-8").to_string();
    let eol = eol.or(row.eol.as_deref()).unwrap_or("lf").to_string();
    let payload = encode_text(&apply_eol(text, &eol), &enc);

    // 备份（可关）→ 临时文件 → rename 原子替换
    let backup = if settings.backup {
        backup_file(ws, id, &p, settings.backup_keep).ok().map(|b| b.to_string_lossy().to_string())
    } else {
        None
    };
    let tmp = p.with_file_name(format!(
        ".{}.xin-tmp",
        p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
    ));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("无法写入：{e}"))?;
        f.write_all(&payload).map_err(|e| format!("无法写入：{e}"))?;
        f.sync_all().ok();
    }
    if let Err(e) = std::fs::rename(&tmp, &p) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("替换原文件失败：{e}"));
    }
    let after = std::fs::metadata(&p).map_err(|e| e.to_string())?;
    let (hash, bytes) = hash_file(&p)?;
    let mtime = mtime_ms(&after);
    touch(
        db,
        id,
        &row.kind,
        bytes,
        &hash,
        mtime,
        Some(&enc),
        Some(&eol),
    )?;
    Ok(WriteOut { file: get(db, id)?, backup })
}

/// 取消接入：删记录 + 撤授权，**不动磁盘文件**。
pub fn forget(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM ext_file WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    crate::assets::revoke(id);
    Ok(())
}

/// 文件被移走/改名后，把这条记录指向新的路径（id 不变，页签不用重开）。
pub fn relocate(db: &Connection, id: i64, new_path: &str) -> Result<ExtFile, String> {
    let p = path_of(new_path);
    if !p.is_file() {
        return Err("EXT_BAD_PATH:这不是一个可读的文件".into());
    }
    let norm = norm_abs(&p);
    if let Ok(other) = db.query_row("SELECT id FROM ext_file WHERE path=?1", [&norm], |r| r.get::<_, i64>(0)) {
        if other != id {
            return Err("EXT_DUPLICATE:这个文件已经接入过了".into());
        }
    }
    let fmt = fmt_of(Path::new(&norm));
    let kind = sniff_kind(Path::new(&norm), &fmt);
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| norm.clone());
    let meta = std::fs::metadata(&p).map_err(|e| format!("无法读取文件信息：{e}"))?;
    let (hash, bytes) = hash_file(&p)?;
    let mtime = mtime_ms(&meta);
    let (mut enc, mut eol) = (None::<String>, None::<String>);
    if is_text_kind(&kind) {
        if let Ok(raw) = std::fs::read(&p) {
            let (_, e, had) = decode_text(&raw);
            if !had {
                enc = Some(e);
                eol = Some(detect_eol(&raw));
            }
        }
    }
    db.execute(
        "UPDATE ext_file SET path=?2, name=?3, fmt=?4, kind=?5, bytes=?6, hash=?7, mtime=?8,
             enc=?9, eol=?10, missing=0, opened_at=?11 WHERE id=?1",
        params![id, norm, name, fmt, kind, bytes, hash, mtime, enc, eol, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    crate::assets::grant(id, PathBuf::from(&norm));
    get(db, id)
}

pub fn set_pinned(db: &Connection, id: i64, pinned: bool) -> Result<ExtFile, String> {
    db.execute(
        "UPDATE ext_file SET pinned=?2 WHERE id=?1",
        params![id, pinned as i64],
    )
    .map_err(|e| e.to_string())?;
    get(db, id)
}

/// 侧栏/页签启动时用：把已接入的路径重新注册给资源服务，
/// 顺便把已经不在磁盘上的标记成 missing。
pub fn rehydrate(db: &Connection) -> Result<Vec<ExtFile>, String> {
    let rows = list(db)?;
    for f in &rows {
        let p = path_of(&f.path);
        if p.is_file() {
            crate::assets::grant(f.id, p);
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    for f in rows {
        out.push(refresh(db, f.id)?);
    }
    Ok(out)
}

// ---------------------------------------------------------------- 页签持久化 ——

pub fn tabs_save(db: &Connection, tabs: &[OpenTab]) -> Result<(), String> {
    db.execute("DELETE FROM open_tab", []).map_err(|e| e.to_string())?;
    let mut st = db
        .prepare("INSERT INTO open_tab(kind,ref_id,ord,active) VALUES(?1,?2,?3,?4)")
        .map_err(|e| e.to_string())?;
    for t in tabs {
        st.execute(params![t.kind, t.ref_id, t.ord, t.active as i64]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn tabs_list(db: &Connection) -> Result<Vec<OpenTab>, String> {
    let mut st = db
        .prepare("SELECT kind,ref_id,ord,active FROM open_tab ORDER BY ord ASC")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([], |r| {
            Ok(OpenTab {
                kind: r.get(0)?,
                ref_id: r.get(1)?,
                ord: r.get(2)?,
                active: r.get::<_, i64>(3)? != 0,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

// ---------------------------------------------------------------- Core 包装 ——

/// 外部文件进搜索的文本缓存上限：文本类、且不超过 1MB（与旧索引的纳入范围一致）。
const SEARCH_TEXT_MAX_BYTES: i64 = 1_000_000;

fn cache_ext_text(
    db: &Connection,
    id: i64,
    text: &str,
    ok: bool,
    mtime: i64,
    bytes: i64,
) -> Result<(), String> {
    db.execute(
        "INSERT INTO ext_text(file_id,hash,mtime,bytes,ok,text) VALUES(?1,'',?2,?3,?4,?5)
         ON CONFLICT(file_id) DO UPDATE SET mtime=excluded.mtime,
           bytes=excluded.bytes,ok=excluded.ok,text=excluded.text",
        params![id, mtime, bytes, if ok { 1 } else { 0 }, text],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn invalidate_ext_text(db: &Connection, id: i64) {
    let _ = db.execute("DELETE FROM ext_text WHERE file_id=?1", [id]);
}

impl Core {
    /// 外部文件文本缓存：文件指纹（mtime+字节数）变了才重抽。
    /// 不依赖 ext_file 里的 mtime/hash——外部编辑不会自动更新那些列。
    fn refresh_ext_text(&self) -> Result<(), String> {
        let db = self.db()?;
        let rows: Vec<(i64, String, String)> = {
            let mut st = db
                .prepare("SELECT id,path,kind FROM ext_file")
                .map_err(|e| e.to_string())?;
            let mapped = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| e.to_string())?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        for (id, path, kind) in rows {
            if !matches!(kind.as_str(), "text" | "md" | "table") {
                invalidate_ext_text(db, id);
                continue;
            }
            let p = path_of(&path);
            let Ok(meta) = std::fs::metadata(&p) else {
                invalidate_ext_text(db, id);
                continue;
            };
            let bytes = meta.len() as i64;
            if !meta.is_file() || bytes > SEARCH_TEXT_MAX_BYTES {
                invalidate_ext_text(db, id);
                continue;
            }
            let mtime = mtime_ms(&meta);
            let cached: Option<(i64, i64)> = db
                .query_row(
                    "SELECT mtime,bytes FROM ext_text WHERE file_id=?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            if cached == Some((mtime, bytes)) {
                continue;
            }
            let (text, ok) = match self.ext_read(id) {
                Ok(t) => (t.text, true),
                Err(_) => (String::new(), false),
            };
            cache_ext_text(db, id, &text, ok, mtime, bytes)?;
        }
        Ok(())
    }

    /// 外部文件的搜索命中（`id` 是 `ext_file.id`，`kind = "ext"`）。
    pub fn search_ext(
        &self,
        q: &crate::search::Query,
    ) -> Result<Vec<(f64, i64, crate::search::Hit)>, String> {
        if q.is_empty() {
            return Ok(Vec::new());
        }
        self.refresh_ext_text()?;
        let db = self.db()?;
        let mut out = Vec::new();
        // SQL 先按第一个词粗筛（lower() 只折叠 ASCII；中文不受影响），
        // 精确的 AND、大小写折叠与打分交给 Rust。
        let mut st = db
            .prepare(
                "SELECT f.id, f.name, f.mtime, t.text
                 FROM ext_text t JOIN ext_file f ON f.id=t.file_id
                 WHERE t.ok=1 AND t.text<>'' AND instr(lower(t.text), lower(?1))>0",
            )
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([&q.terms[0]], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (id, name, mtime, text) = row.map_err(|e| e.to_string())?;
            if let Some((score, snippet)) = crate::search::evaluate(&name, &text, q) {
                let line = q.terms.iter().find_map(|term| text.to_lowercase().find(term)).map(|pos| text[..pos].bytes().filter(|b| *b == b'\n').count() as i64 + 1);
                out.push((
                    score,
                    mtime,
                    crate::search::Hit { id, kind: "ext".into(), title: name, snippet, line },
                ));
            }
        }
        // 大日志不整篇进缓存：沿稀疏行索引流式扫描，每个文件保留前 20 个正文命中。
        let large: Vec<(i64, String, String, i64)> = {
            let mut st = db.prepare("SELECT id,path,name,mtime FROM ext_file WHERE kind IN ('text','md','table') AND bytes>?1 AND missing=0")
                .map_err(|e| e.to_string())?;
            let mapped = st.query_map([SEARCH_TEXT_MAX_BYTES], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .map_err(|e| e.to_string())?;
            mapped.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
        };
        for (id, path, name, mtime) in large {
            let Ok(index) = crate::bigfile::index_for(&path_of(&path)) else { continue };
            let Ok(hits) = crate::bigfile::search_lines(&path_of(&path), &index, &q.terms, 20) else { continue };
            for hit in hits {
                out.push((40.0 + q.terms.len() as f64, mtime, crate::search::Hit {
                    id, kind: "ext".into(), title: name.clone(),
                    snippet: if hit.text.chars().count() > 200 { format!("{}…", hit.text.chars().take(200).collect::<String>()) } else { hit.text },
                    line: Some(hit.line as i64 + 1),
                }));
            }
        }
        Ok(out)
    }

    /// 清空外部文件文本缓存；下一次搜索按需重建。
    pub fn rebuild_ext_text_cache(&self) -> Result<usize, String> {
        let db = self.db()?;
        db.execute("DELETE FROM ext_text", []).map_err(|e| e.to_string())
    }

    pub fn ext_adopt(&self, paths: &[String]) -> Result<ExtAdopt, String> {
        adopt_into(self.db()?, self.ws()?, &self.cfg.ext, paths)
    }
    pub fn ext_list(&self) -> Result<Vec<ExtFile>, String> {
        rehydrate(self.db()?)
    }
    pub fn ext_meta(&self, id: i64) -> Result<ExtFile, String> {
        refresh(self.db()?, id)
    }
    pub fn ext_read(&self, id: i64) -> Result<ExtText, String> {
        read_text(self.db()?, id, self.cfg.ext.max_text_mb)
    }
    /// 大文件只读打开：建/取稀疏行索引，返回总行数、编码与换行符。
    /// 只有文本类（text/md/table）能走这条路；它不读全文，也不允许写回。
    pub fn ext_big_open(&self, id: i64) -> Result<BigFileInfo, String> {
        let row = refresh(self.db()?, id)?;
        if row.missing {
            return Err(format!("EXT_GONE:{}", row.path));
        }
        if !is_text_kind(&row.kind) {
            return Err(format!("EXT_BINARY:{}", row.kind));
        }
        let p = path_of(&row.path);
        let meta = std::fs::metadata(&p).map_err(|e| format!("无法读取文件：{e}"))?;
        let index = crate::bigfile::index_for(&p)?;
        let bytes = meta.len() as i64;
        self.db()?
            .execute(
                "UPDATE ext_file SET enc=?2, eol=?3, bytes=?4, read_at=?5, missing=0 WHERE id=?1",
                params![id, index.enc.as_str(), index.eol.as_str(), bytes, now_ms()],
            )
            .map_err(|e| e.to_string())?;
        Ok(BigFileInfo {
            id,
            name: row.name,
            path: row.path,
            bytes,
            lines: index.lines as i64,
            enc: index.enc.clone(),
            eol: index.eol.clone(),
            mtime: mtime_ms(&meta),
            read_only: !self.cfg.ext.allow_write || !row.writable,
        })
    }

    /// 大文件按 0 基行号取一批行（前端虚拟滚动用）。文件被外部改过会重建索引。
    pub fn ext_big_lines(&self, id: i64, start: i64, count: i64) -> Result<BigFileLines, String> {
        let row = refresh(self.db()?, id)?;
        if row.missing {
            return Err(format!("EXT_GONE:{}", row.path));
        }
        if !is_text_kind(&row.kind) {
            return Err(format!("EXT_BINARY:{}", row.kind));
        }
        let p = path_of(&row.path);
        let index = crate::bigfile::index_for(&p)?;
        let start_u = start.max(0) as u64;
        let count_u = count.clamp(1, crate::bigfile::MAX_BATCH_LINES as i64) as u64;
        let chunk = crate::bigfile::read_lines(&p, &index, start_u, count_u)?;
        Ok(BigFileLines {
            start: start_u.min(index.lines) as i64,
            lines: chunk.lines,
            total: index.lines as i64,
            truncated: chunk.truncated as i64,
        })
    }
    pub fn ext_big_search(&self, id: i64, query: &str, limit: i64) -> Result<Vec<BigSearchHit>, String> {
        let row = refresh(self.db()?, id)?;
        if row.missing { return Err(format!("EXT_GONE:{}", row.path)); }
        let terms = crate::search::parse_query(query).terms;
        if terms.is_empty() { return Ok(Vec::new()); }
        let p = path_of(&row.path);
        let index = crate::bigfile::index_for(&p)?;
        Ok(crate::bigfile::search_lines(&p, &index, &terms, limit.clamp(1, 200) as usize)?
            .into_iter().map(|h| BigSearchHit { line: h.line as i64, text: h.text }).collect())
    }
    /// 大文件按行编辑：只替换目标行的原始字节，其余内容原样复制；保存前备份并校验冲突。
    pub fn ext_big_write(
        &self,
        id: i64,
        edits: &[BigLineEdit],
        expect_mtime: i64,
    ) -> Result<WriteOut, String> {
        let row = refresh(self.db()?, id)?;
        if !is_text_kind(&row.kind) {
            return Err("EXT_READONLY:这种格式不支持直接编辑".into());
        }
        let p = path_of(&row.path);
        let meta = std::fs::metadata(&p).map_err(|_| format!("EXT_GONE:{}", row.path))?;
        if !self.cfg.ext.allow_write || !row.writable {
            return Err("EXT_READONLY:这个文件被设为只读".into());
        }
        if mtime_ms(&meta) != expect_mtime {
            return Err(format!("EXT_CONFLICT:{}", mtime_ms(&meta)));
        }
        let index = crate::bigfile::index_for(&p)?;
        let targets: Vec<u64> = edits.iter().map(|e| e.line.max(0) as u64).collect();
        let ranges = crate::bigfile::line_ranges(&p, &index, &targets)?;
        let tmp = p.with_file_name(format!(".{}.xin-tmp", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        let result = (|| -> Result<(), String> {
            let mut src = std::io::BufReader::new(File::open(&p).map_err(|e| e.to_string())?);
            let mut dst = File::create(&tmp).map_err(|e| format!("无法写入：{e}"))?;
            let mut cursor = 0u64;
            for edit in edits {
                let line = edit.line.max(0) as u64;
                let (start, end) = ranges[&line];
                src.seek(SeekFrom::Start(cursor)).map_err(|e| e.to_string())?;
                let n = std::io::copy(&mut src.by_ref().take(start - cursor), &mut dst).map_err(|e| e.to_string())?;
                if n != start - cursor { return Err("写入时源文件长度发生变化".into()); }
                dst.write_all(&encode_line_fragment(&edit.text.replace(['\r', '\n'], ""), &index.enc)).map_err(|e| e.to_string())?;
                let original_len = end - start;
                src.seek(SeekFrom::Start(end.saturating_sub(4))).map_err(|e| e.to_string())?;
                let mut tail = vec![0u8; original_len.min(4) as usize];
                src.read_exact(&mut tail).map_err(|e| e.to_string())?;
                let newline_len = if index.enc.starts_with("utf-16") {
                    if tail.ends_with(if index.enc == "utf-16le" { &[0x0A, 0x00][..] } else { &[0x00, 0x0A][..] }) { 2 } else { 0 }
                } else if tail.ends_with(b"\r\n") { 2 } else if tail.ends_with(b"\n") { 1 } else { 0 };
                if newline_len > 0 {
                    src.seek(SeekFrom::Start(end - newline_len as u64)).map_err(|e| e.to_string())?;
                    let mut nl = vec![0u8; newline_len];
                    src.read_exact(&mut nl).map_err(|e| e.to_string())?;
                    dst.write_all(&nl).map_err(|e| e.to_string())?;
                }
                cursor = end;
            }
            src.seek(SeekFrom::Start(cursor)).map_err(|e| e.to_string())?;
            std::io::copy(&mut src, &mut dst).map_err(|e| e.to_string())?;
            dst.sync_all().ok();
            Ok(())
        })();
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        let backup = if self.cfg.ext.backup {
            backup_file(self.ws()?, id, &p, self.cfg.ext.backup_keep).ok().map(|b| b.to_string_lossy().to_string())
        } else { None };
        if let Err(e) = std::fs::rename(&tmp, &p) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("替换原文件失败：{e}"));
        }
        let (hash, bytes) = hash_file(&p)?;
        let mtime = mtime_ms(&std::fs::metadata(&p).map_err(|e| e.to_string())?);
        touch(self.db()?, id, &row.kind, bytes, &hash, mtime, Some(&index.enc), Some(&index.eol))?;
        invalidate_ext_text(self.db()?, id);
        Ok(WriteOut { file: get(self.db()?, id)?, backup })
    }
    pub fn ext_write(
        &self,
        id: i64,
        text: &str,
        enc: Option<&str>,
        eol: Option<&str>,
        expect_mtime: i64,
        expect_hash: Option<&str>,
    ) -> Result<WriteOut, String> {
        let out = write_text(
            self.db()?,
            self.ws()?,
            &self.cfg.ext,
            id,
            text,
            enc,
            eol,
            expect_mtime,
            expect_hash,
        )?;
        // 内容变了：文本缓存失效，下一次搜索按需重抽（写入路径不维护索引）。
        invalidate_ext_text(self.db()?, id);
        Ok(out)
    }
    pub fn ext_forget(&self, id: i64) -> Result<(), String> {
        forget(self.db()?, id)?;
        invalidate_ext_text(self.db()?, id);
        Ok(())
    }
    /// 删除外部文件本身（移到回收站）+ 移除记录
    pub fn ext_delete(&self, id: i64) -> Result<(), String> {
        delete_ext(self.db()?, id)?;
        invalidate_ext_text(self.db()?, id);
        Ok(())
    }
    /// 删除工作区里散落的文件（移到回收站）
    pub fn ws_delete(&self, path: &str) -> Result<(), String> {
        delete_workspace_file(self.ws()?, path)
    }
    /// 删除已接入文件夹里的东西（移到回收站）
    pub fn vault_delete(&self, path: &str) -> Result<(), String> {
        delete_under_vault(self.db()?, path)
    }
    pub fn ext_relocate(&self, id: i64, path: &str) -> Result<ExtFile, String> {
        let f = relocate(self.db()?, id, path)?;
        invalidate_ext_text(self.db()?, id);
        Ok(f)
    }
    pub fn ext_pin(&self, id: i64, pinned: bool) -> Result<ExtFile, String> {
        set_pinned(self.db()?, id, pinned)
    }
    pub fn ext_path(&self, id: i64) -> Result<PathBuf, String> {
        Ok(path_of(&get(self.db()?, id)?.path))
    }
    pub fn tabs_save(&self, tabs: &[OpenTab]) -> Result<(), String> {
        tabs_save(self.db()?, tabs)
    }
    pub fn tabs_list(&self) -> Result<Vec<OpenTab>, String> {
        tabs_list(self.db()?)
    }
    /// 工作区里散落的非页面文件（给侧栏的「工作区文件」分组用）
    pub fn ws_files(&self, limit: usize) -> Result<Vec<WsFile>, String> {
        Ok(scan_workspace_files(self.ws()?, limit))
    }
    /// 让文件监听（事件层）跟着工作区页面目录 + 已接入文件夹走
    pub fn refresh_watch_roots(&self) {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Ok(ws) = self.ws() {
            roots.push(ws.join("pages"));
        }
        if let Ok(db) = self.db() {
            roots.extend(granted_roots(db));
        }
        crate::watcher::set_roots(roots);
    }
    // ---- 接入的文件夹（轻量 vault） ----
    pub fn vault_add(&self, path: &str) -> Result<ExtFolder, String> {
        let f = add_folder(self.db()?, path)?;
        self.refresh_watch_roots();
        Ok(f)
    }
    pub fn vault_list(&self) -> Result<Vec<ExtFolder>, String> {
        list_folders(self.db()?)
    }
    pub fn vault_remove(&self, id: i64) -> Result<(), String> {
        remove_folder(self.db()?, id)?;
        self.refresh_watch_roots();
        Ok(())
    }
    pub fn vault_children(&self, path: &str, limit: usize) -> Result<VaultChildren, String> {
        vault_children(self.db()?, path, limit)
    }
}

// ---------------------------------------------------------------- 测试 ——

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ws(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xin-ext-{tag}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(dir.join(".app")).unwrap();
        dir
    }

    fn mem_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        ensure_schema(&db).unwrap();
        db
    }

    #[test]
    fn classify_and_sniff() {
        assert_eq!(classify("md"), "md");
        assert_eq!(classify("PNG"), "unknown"); // 调用方已小写化
        assert_eq!(classify("png"), "image");
        assert_eq!(classify("mp4"), "video");
        assert_eq!(classify("docx"), "office");
        assert_eq!(classify(""), "unknown");
    }

    #[test]
    fn decode_gbk_and_utf8() {
        let utf8 = "会议纪要".as_bytes();
        assert_eq!(decode_text(utf8).1, "utf-8");
        let (gbk, _, _) = encoding_rs::GB18030.encode("会议纪要");
        let (text, enc, had) = decode_text(&gbk);
        assert_eq!(enc, "gb18030");
        assert!(!had);
        assert_eq!(text, "会议纪要");
        // UTF-16：encode_text 必须真的写 UTF-16 字节，而不是 BOM+UTF-8（output encoding 陷阱）
        let le = utf16_bytes("会议纪要", true);
        assert_eq!(le[..2], [0xFF, 0xFE]);
        let (text, enc, had) = decode_text(&le);
        assert_eq!((text.as_str(), enc.as_str(), had), ("会议纪要", "utf-16le", false));
        let be = utf16_bytes("会议纪要", false);
        assert_eq!(be[..2], [0xFE, 0xFF]);
        assert_eq!(decode_text(&be).0, "会议纪要");
        // BOM 保留
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(utf8);
        assert_eq!(decode_text(&bom).1, "utf-8-bom");
        assert_eq!(encode_text("会议纪要", "gb18030").to_vec(), gbk.to_vec());
    }

    #[test]
    fn big_open_and_lines_from_core() {
        let ws = temp_ws("bigcore");
        let file = ws.join("big.log");
        let mut body = String::new();
        for i in 0..1500 {
            body.push_str(&format!("line {i}\n"));
        }
        std::fs::write(&file, &body).unwrap();
        let db = mem_db();
        let f = adopt_into(&db, &ws, &ExtSettings::default(), &[file.to_string_lossy().to_string()])
            .unwrap()
            .files
            .remove(0);
        let core = Core {
            cfg: crate::core::Config::default(),
            cfg_path: ws.join("config.json"),
            db: Some(db),
            ws: Some(ws.clone()),
            missing_ws: None,
            load_error: None,
        };
        let info = core.ext_big_open(f.id).unwrap();
        assert_eq!(info.lines, 1500);
        assert_eq!(info.enc, "utf-8");
        assert!(!info.read_only);
        let chunk = core.ext_big_lines(f.id, 511, 3).unwrap();
        assert_eq!(chunk.total, 1500);
        assert_eq!(chunk.start, 511);
        assert_eq!(chunk.lines, vec!["line 511", "line 512", "line 513"]);
        assert_eq!(chunk.truncated, 0);
        let out = core.ext_big_write(f.id, &[
            BigLineEdit { line: 0, text: "first changed".into() },
            BigLineEdit { line: 1499, text: "last changed".into() },
        ], info.mtime).unwrap();
        assert!(out.backup.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().next(), Some("first changed"));
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().last(), Some("last changed"));
    }

    #[test]
    fn eol_detect_and_apply() {
        assert_eq!(detect_eol(b"a\r\nb\r\nc"), "crlf");
        assert_eq!(detect_eol(b"a\nb\nc"), "lf");
        assert_eq!(apply_eol("a\nb", "crlf"), "a\r\nb");
        assert_eq!(apply_eol("a\r\nb", "lf"), "a\nb");
        let mut expected = Vec::new();
        for unit in "甲".encode_utf16() { expected.extend_from_slice(&unit.to_le_bytes()); }
        assert_eq!(encode_line_fragment("甲", "utf-16le"), expected);
        assert_eq!(encode_line_fragment("甲", "utf-8-bom"), "甲".as_bytes());
    }

    #[test]
    fn adopt_read_write_keeps_file_in_place() {
        let ws = temp_ws("rw");
        let file = ws.join("notes.txt");
        std::fs::write(&file, "第一行\n第二行\n").unwrap();
        let db = mem_db();
        let settings = ExtSettings::default();
        let path = file.to_string_lossy().to_string();

        let got = adopt_into(&db, &ws, &settings, &[path.clone()]).unwrap();
        assert_eq!(got.files.len(), 1);
        let f = &got.files[0];
        assert_eq!(f.kind, "text");
        assert!(f.writable);
        // 工作区里不应该多出文件（除了 .app）
        let before: Vec<_> = std::fs::read_dir(&ws).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(before.len(), 2, "ws 只应有 notes.txt 和 .app");

        let text = read_text(&db, f.id, 32).unwrap();
        assert_eq!(text.text, "第一行\n第二行\n");
        assert_eq!(text.eol, "lf");

        let out = write_text(
            &db,
            &ws,
            &settings,
            f.id,
            "第一行改了\n第二行\n",
            None,
            None,
            text.mtime,
            Some(&text.hash),
        )
        .unwrap();
        assert!(out.backup.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "第一行改了\n第二行\n");
        // 还是同一个文件，没有副本
        let after: Vec<_> = std::fs::read_dir(&ws).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(after.len(), 2);
        assert_eq!(adopt_into(&db, &ws, &settings, &[path]).unwrap().files.len(), 1, "重复接入不产生第二条");
    }

    #[test]
    fn write_conflict_is_rejected() {
        let ws = temp_ws("conflict");
        let file = ws.join("a.md");
        std::fs::write(&file, "# a\n").unwrap();
        let db = mem_db();
        let settings = ExtSettings::default();
        let f = adopt_into(&db, &ws, &settings, &[file.to_string_lossy().to_string()])
            .unwrap()
            .files
            .remove(0);
        let text = read_text(&db, f.id, 32).unwrap();
        // 外部改文件
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&file, "# a changed\n").unwrap();
        let err = write_text(&db, &ws, &settings, f.id, "# mine\n", None, None, text.mtime, Some(&text.hash))
            .unwrap_err();
        assert!(err.starts_with("EXT_CONFLICT:"), "got {err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# a changed\n", "冲突时不能动原文件");
    }

    #[test]
    fn backup_rotation_keeps_latest() {
        let ws = temp_ws("rotate");
        let file = ws.join("r.txt");
        let settings = ExtSettings { backup_keep: 3, ..Default::default() };
        std::fs::write(&file, "0").unwrap();
        let db = mem_db();
        let f = adopt_into(&db, &ws, &settings, &[file.to_string_lossy().to_string()])
            .unwrap()
            .files
            .remove(0);
        for i in 1..=6 {
            let t = read_text(&db, f.id, 32).unwrap();
            write_text(&db, &ws, &settings, f.id, &format!("{i}"), None, None, t.mtime, Some(&t.hash))
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let dir = backup_dir(&ws, f.id);
        let n = std::fs::read_dir(&dir).unwrap().count();
        assert!(n <= 3, "备份应轮转到 3 份，实际 {n}");
    }

    #[test]
    fn relocate_points_the_same_row_at_a_new_file() {
        let ws = temp_ws("relocate");
        let a = ws.join("a.txt");
        std::fs::write(&a, "aaa").unwrap();
        let db = mem_db();
        let f = adopt_into(&db, &ws, &ExtSettings::default(), &[a.to_string_lossy().to_string()])
            .unwrap()
            .files
            .remove(0);
        std::fs::rename(&a, ws.join("b.txt")).unwrap();
        // 原路径没了
        assert!(refresh(&db, f.id).unwrap().missing);
        let moved = relocate(&db, f.id, &ws.join("b.txt").to_string_lossy()).unwrap();
        assert_eq!(moved.id, f.id, "重定位不换 id，页签不用重开");
        assert!(!moved.missing);
        assert_eq!(moved.name, "b.txt");
        // 指到已接入的另一个文件要拒绝
        let c = ws.join("c.txt");
        std::fs::write(&c, "ccc").unwrap();
        let g = adopt_into(&db, &ws, &ExtSettings::default(), &[c.to_string_lossy().to_string()])
            .unwrap()
            .files
            .remove(0);
        let err = relocate(&db, f.id, &c.to_string_lossy()).unwrap_err();
        assert!(err.starts_with("EXT_DUPLICATE"), "got {err}");
        assert_eq!(refresh(&db, g.id).unwrap().path.ends_with("c.txt"), true);
    }

    #[test]
    fn scan_workspace_files_skips_pages_and_hidden() {
        let ws = temp_ws("scan");
        std::fs::create_dir_all(ws.join("pages/sub")).unwrap();
        std::fs::write(ws.join("pages/a.md"), "# a").unwrap();
        std::fs::write(ws.join("pages/a.json"), "[]").unwrap();
        std::fs::write(ws.join("pages/report.docx"), b"PK").unwrap();
        std::fs::write(ws.join("pages/.hidden"), b"x").unwrap();
        std::fs::write(ws.join("pages/sub/pic.png"), b"png").unwrap();
        let got = scan_workspace_files(&ws, 50);
        let names: Vec<String> = got.iter().map(|f| f.name.clone()).collect();
        assert!(names.contains(&"report.docx".to_string()), "{names:?}");
        assert!(names.contains(&"pic.png".to_string()), "{names:?}");
        assert!(!names.contains(&"a.md".to_string()), "页面本体要排除");
        assert!(!names.contains(&"a.json".to_string()), "sidecar 要排除");
        assert!(!names.contains(&".hidden".to_string()), "隐藏文件要排除");
        assert!(got.iter().all(|f| f.path.starts_with("C:") || f.path.starts_with('/')));
        assert!(got.iter().any(|f| f.kind == "image"));
        // 上限生效
        assert!(scan_workspace_files(&ws, 1).len() == 1);
    }

    #[test]
    fn vault_children_lists_and_confines_to_granted_roots() {
        let ws = temp_ws("vault");
        let root = ws.join("vault");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("b.txt"), "b").unwrap();
        std::fs::write(root.join("a.md"), "# a").unwrap();
        std::fs::write(root.join(".hidden"), "x").unwrap();
        std::fs::write(root.join("sub/inner.txt"), "i").unwrap();
        let outside = ws.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "s").unwrap();

        let db = mem_db();
        let f = add_folder(&db, &root.to_string_lossy()).unwrap();
        assert!(!f.missing);
        assert_eq!(list_folders(&db).unwrap().len(), 1);

        let kids = vault_children(&db, &root.to_string_lossy(), 100).unwrap();
        let file_names: Vec<&str> = kids.files.iter().map(|f| f.name.as_str()).collect();
        assert!(file_names.contains(&"a.md") && file_names.contains(&"b.txt"), "{file_names:?}");
        assert!(!file_names.contains(&".hidden"));
        assert_eq!(kids.dirs.len(), 1);
        assert_eq!(kids.dirs[0].name, "sub");
        // 子目录也能翻
        let inner = vault_children(&db, &kids.dirs[0].path, 100).unwrap();
        assert_eq!(inner.files.len(), 1);
        // 授权目录之外禁止
        let err = vault_children(&db, &outside.to_string_lossy(), 10).unwrap_err();
        assert!(err.starts_with("EXT_FORBIDDEN"), "got {err}");
        // 上限
        assert!(vault_children(&db, &root.to_string_lossy(), 1).unwrap().files.len() <= 1);
        // 取消接入后不再授权
        remove_folder(&db, f.id).unwrap();
        assert!(vault_children(&db, &root.to_string_lossy(), 10).is_err());
    }

    #[test]
    fn delete_guards_reject_outside_paths() {
        let ws = temp_ws("delguard");
        let pages = ws.join("pages");
        std::fs::create_dir_all(&pages).unwrap();
        std::fs::write(pages.join("page.md"), "# a").unwrap();
        std::fs::write(pages.join("side.json"), "[]").unwrap();
        std::fs::write(pages.join("keep.txt"), "x").unwrap();
        let outside = ws.join("outside.txt");
        std::fs::write(&outside, "x").unwrap();

        // 页面本体与 sidecar 不允许当"文件"删
        assert!(delete_workspace_file(&ws, &pages.join("page.md").to_string_lossy())
            .unwrap_err()
            .starts_with("EXT_FORBIDDEN"));
        assert!(delete_workspace_file(&ws, &pages.join("side.json").to_string_lossy())
            .unwrap_err()
            .starts_with("EXT_FORBIDDEN"));
        // 工作区之外不允许
        assert!(delete_workspace_file(&ws, &outside.to_string_lossy())
            .unwrap_err()
            .starts_with("EXT_FORBIDDEN"));
        // 不存在的文件
        assert!(delete_workspace_file(&ws, &pages.join("nope.txt").to_string_lossy()).is_err());

        // vault 之外不允许
        let db = mem_db();
        assert!(delete_under_vault(&db, &outside.to_string_lossy())
            .unwrap_err()
            .starts_with("EXT_FORBIDDEN"));
    }

    #[test]
    fn forget_removes_row_but_not_file() {        let ws = temp_ws("forget");
        let file = ws.join("keep.txt");
        std::fs::write(&file, "x").unwrap();
        let db = mem_db();
        let f = adopt_into(&db, &ws, &ExtSettings::default(), &[file.to_string_lossy().to_string()])
            .unwrap()
            .files
            .remove(0);
        forget(&db, f.id).unwrap();
        assert!(list(&db).unwrap().is_empty());
        assert!(file.exists(), "取消接入不能删磁盘文件");
    }

    #[test]
    fn tabs_roundtrip_keeps_order() {
        let db = mem_db();
        let tabs = vec![
            OpenTab { kind: "page".into(), ref_id: 7, ord: 0, active: false },
            OpenTab { kind: "ext".into(), ref_id: 3, ord: 1, active: true },
            OpenTab { kind: "db".into(), ref_id: 1, ord: 2, active: false },
        ];
        tabs_save(&db, &tabs).unwrap();
        let back = tabs_list(&db).unwrap();
        assert_eq!(back.len(), 3);
        assert_eq!(back[1].kind, "ext");
        assert!(back[1].active);
        // 覆盖保存
        tabs_save(&db, &tabs[..1]).unwrap();
        assert_eq!(tabs_list(&db).unwrap().len(), 1);
    }

    #[test]
    fn folders_are_adopted_and_missing_is_skipped_with_reason() {
        let ws = temp_ws("skip");
        std::fs::create_dir_all(ws.join("dir")).unwrap();
        let db = mem_db();
        let got = adopt_into(
            &db,
            &ws,
            &ExtSettings::default(),
            &[
                ws.join("dir").to_string_lossy().to_string(),
                ws.join("nope.txt").to_string_lossy().to_string(),
            ],
        )
        .unwrap();
        assert!(got.files.is_empty());
        // Dragging a folder in adopts it as an external folder (same as the button),
        // so only the missing path is skipped now.
        assert_eq!(got.folders.len(), 1, "文件夹应接入成外部文件夹");
        assert_eq!(got.skipped.len(), 1);
        assert!(got.skipped[0].reason.contains("不存在"));
    }
}
