//! Workspace core: config + SQLite metadata + on-disk pages (.md mirror + .json sidecar).
//! Layout (spec §5): <workspace>/pages/<folder-path>/<slug>.md (+ .json), <workspace>/.app/index.sqlite.
use crate::md;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// 一个可用的模型服务（OpenAI 兼容 / DeepSeek / Ollama 本地……），可以配多个。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct AiProvider {
    /// 稳定 id（前端生成），用于选中/切换
    pub id: String,
    /// 显示名，如「DeepSeek」
    pub name: String,
    /// "openai" = OpenAI 兼容（含 DeepSeek）| "ollama" = 本地 Ollama
    pub kind: String,
    /// openai: 到 /v1 为止；ollama: 到端口为止（如 http://127.0.0.1:11434）
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl Default for AiProvider {
    fn default() -> Self {
        Self {
            id: "default".into(),
            name: "DeepSeek".into(),
            kind: "openai".into(),
            base_url: "https://api.deepseek.com/v1".into(),
            api_key: String::new(),
            model: "deepseek-chat".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct AiSettings {
    /// 配置好的模型服务列表（顺序即展示顺序）
    pub providers: Vec<AiProvider>,
    /// 当前默认使用的 provider id（AI 面板里可以临时切换到别的）
    pub active: String,
    // ---- 旧版单 provider 配置：只读进来做迁移，保存时不再写回 ----
    #[serde(default, skip_serializing, rename = "provider")]
    pub legacy_provider: String,
    #[serde(default, skip_serializing, rename = "model")]
    pub legacy_model: String,
    #[serde(default, skip_serializing, rename = "base_url")]
    pub legacy_base_url: String,
    #[serde(default, skip_serializing, rename = "api_key")]
    pub legacy_api_key: String,
    #[serde(default, skip_serializing, rename = "ollama_url")]
    pub legacy_ollama_url: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            active: String::new(),
            legacy_provider: String::new(),
            legacy_model: String::new(),
            legacy_base_url: String::new(),
            legacy_api_key: String::new(),
            legacy_ollama_url: String::new(),
        }
    }
}

impl AiSettings {
    /// 把老配置迁移成列表，并保证「至少一个 provider、active 有效、id 唯一」。
    /// 返回是否改动了配置（改动了就顺手落盘，免得每次启动都重算）。
    pub fn normalize(&mut self) -> bool {
        let mut changed = false;
        if self.providers.is_empty() {
            let legacy_ollama = self.legacy_provider == "ollama";
            self.providers.push(if self.legacy_provider.is_empty() {
                AiProvider::default()
            } else {
                AiProvider {
                    id: "default".into(),
                    name: if legacy_ollama { "Ollama（本地）".into() } else { "OpenAI 兼容".into() },
                    kind: self.legacy_provider.clone(),
                    base_url: if legacy_ollama {
                        if self.legacy_ollama_url.is_empty() {
                            "http://localhost:11434".into()
                        } else {
                            self.legacy_ollama_url.clone()
                        }
                    } else {
                        self.legacy_base_url.clone()
                    },
                    api_key: self.legacy_api_key.clone(),
                    model: self.legacy_model.clone(),
                }
            });
            changed = true;
        }
        for p in self.providers.iter_mut() {
            if p.id.trim().is_empty() {
                p.id = format!("p{}", now());
                changed = true;
            }
            if p.kind != "ollama" {
                p.kind = "openai".into();
            }
            if p.name.trim().is_empty() {
                p.name = if p.kind == "ollama" { "Ollama（本地）".into() } else { "OpenAI 兼容".into() };
                changed = true;
            }
        }
        let mut seen = std::collections::HashSet::new();
        let before = self.providers.len();
        self.providers.retain(|p| seen.insert(p.id.clone()));
        if self.providers.len() != before {
            changed = true;
        }
        if !self.providers.iter().any(|p| p.id == self.active) {
            self.active = self.providers[0].id.clone();
            changed = true;
        }
        changed
    }

    /// 取要用的 provider：指定 id → active → 第一个。
    pub fn resolve(&self, id: Option<&str>) -> Result<AiProvider, String> {
        let pick = id
            .and_then(|want| self.providers.iter().find(|p| p.id == want))
            .or_else(|| self.providers.iter().find(|p| p.id == self.active))
            .or_else(|| self.providers.first())
            .ok_or("还没有配置任何模型服务")?;
        Ok(pick.clone())
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct McpSettings {
    /// Master switch for the MCP server.
    pub enabled: bool,
    /// "read" | "rw" | "all" — coarse capability level.
    pub policy: String,
    /// Per-tool overrides: tool name -> allowed. Missing = follow `policy`.
    pub tools: std::collections::BTreeMap<String, bool>,
}

impl Default for McpSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            policy: "rw".into(),
            tools: Default::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Config {
    pub workspace: Option<String>,
    /// 工作区是不是用户自己选的。首次启动（或用了默认目录）为 false，前端据此提示选目录。
    /// 老配置里没有这个字段 → 当作 true，不会给已用起来的用户弹窗。
    #[serde(default = "yes")]
    pub workspace_explicit: bool,
    #[serde(default)]
    pub ai: AiSettings,
    #[serde(default)]
    pub mcp: McpSettings,
    #[serde(default)]
    pub ext: ExtSettings,
}

fn yes() -> bool {
    true
}

/// 外部文件（原地打开/编辑）的策略开关。
#[derive(Serialize, Deserialize, Clone)]
pub struct ExtSettings {
    /// 文本类是否允许写回原文件
    pub allow_write: bool,
    /// 覆盖前自动备份
    pub backup: bool,
    /// 每个文件保留几份备份
    pub backup_keep: i64,
    /// 超过这个大小（MB）只读打开
    pub max_text_mb: i64,
    /// 重启后恢复上次的页签
    pub restore_tabs: bool,
}

impl Default for ExtSettings {
    fn default() -> Self {
        Self {
            allow_write: true,
            backup: true,
            backup_keep: 20,
            max_text_mb: 32,
            restore_tabs: true,
        }
    }
}

#[derive(Serialize, Clone)]
pub struct FolderRow {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub sort: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct PageRow {
    pub id: i64,
    pub folder_id: Option<i64>,
    pub title: String,
    pub slug: String,
    pub rel_path: String,
    pub mtime: i64,
    pub created: i64,
    pub icon: Option<String>,
    pub favorite: bool,
    pub cover: Option<String>,
    /// Content revision. Incremented on every page_save; used for conflict checks.
    pub rev: i64,
}

/// A page or database reference (favorites list). AppFlowy-style kind + id.
#[derive(Serialize, Clone)]
pub struct NodeRef {
    pub kind: String, // "page" | "database"
    pub id: i64,
    pub title: String,
    pub subtitle: Option<String>,
}

const PAGE_COLS: &str = "id,folder_id,title,slug,rel_path,mtime,created,icon,favorite,cover,rev";

fn page_row(r: &rusqlite::Row) -> rusqlite::Result<PageRow> {
    Ok(PageRow {
        id: r.get(0)?,
        folder_id: r.get(1)?,
        title: r.get(2)?,
        slug: r.get(3)?,
        rel_path: r.get(4)?,
        mtime: r.get(5)?,
        created: r.get(6)?,
        icon: r.get(7)?,
        favorite: r.get::<_, i64>(8)? != 0,
        cover: r.get(9)?,
        rev: r.get(10)?,
    })
}

/// Add a column to an existing table when missing (workspaces created by older builds).
fn add_column_if_missing(db: &Connection, table: &str, col: &str, ty: &str) -> Result<(), String> {
    let exists: i64 = db
        .query_row(
            &format!("SELECT COUNT(1) FROM pragma_table_info('{table}') WHERE name='{col}'"),
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        db.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {ty}"), [])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub struct Core {
    pub cfg: Config,
    pub cfg_path: PathBuf,
    pub db: Option<Connection>,
    pub ws: Option<PathBuf>,
    /// Configured workspace path that no longer exists on disk (never silently recreated).
    pub missing_ws: Option<String>,
    /// Why the configured workspace failed to open (surfaced to UI/MCP instead of swallowing).
    pub load_error: Option<String>,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The trash was removed: deleting is permanent again. Workspaces written by an older build can
/// still hold soft-deleted rows (`deleted_at` not null), so drop them and their files on open.
/// File removals are best effort — a locked file must not prevent the workspace from opening.
fn purge_legacy_trash(db: &Connection, ws: &Path) -> Result<(), String> {
    let pages: Vec<(i64, String)> = {
        let mut st = db
            .prepare("SELECT id,rel_path FROM page WHERE deleted_at IS NOT NULL")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    for (_, rel) in &pages {
        let p = ws.join(rel);
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(p.with_extension("json"));
    }
    if !pages.is_empty() {
        db.execute("DELETE FROM page WHERE deleted_at IS NOT NULL", [])
            .map_err(|e| e.to_string())?;
    }
    let dbs: Vec<i64> = {
        let mut st = db
            .prepare("SELECT id FROM db_meta WHERE deleted_at IS NOT NULL")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<i64>, _>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    for id in dbs {
        crate::db::delete_database(db, id)?;
    }
    Ok(())
}

/// Minimal base64 decoder (no extra dependency needed for one upload path).
fn b64_decode(s: &str) -> Option<Vec<u8>> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut table = [255u8; 256];
    for (i, c) in T.iter().enumerate() {
        table[*c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for ch in s.bytes() {
        if ch == b'=' || ch == b'\n' || ch == b'\r' || ch == b' ' {
            continue;
        }
        let v = table[ch as usize];
        if v == 255 {
            return None;
        }
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

pub fn config_path() -> PathBuf {
    // Tests and drills point XIN_DATA_DIR at a scratch dir; the default stays
    // `%APPDATA%\xin\config.json` (existing installs keep their config).
    if let Some(dir) = std::env::var_os("XIN_DATA_DIR") {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            return p.join("config.json");
        }
    }
    let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(appdata).join("xin").join("config.json")
}

pub fn default_workspace() -> PathBuf {
    let home = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Documents").join("XinWorkspace")
}

/// Replace a file via a same-directory temp + rename. On Windows a plain rename over an
/// existing file can be refused; the fallback removes the destination first (small window,
/// but still far better than truncating the live page).
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "page".into());
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(first) => {
            let _ = std::fs::remove_file(path);
            std::fs::rename(&tmp, path)
                .map_err(|second| format!("{}: {second} (rename first failed: {first})", path.display()))
        }
    }
}

/// Compare two workspace paths tolerantly (canonical form when possible, case-insensitive
/// on Windows) so a config rewrite that only changes slash/case does not look like a switch.
fn same_path(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => {
            #[cfg(windows)]
            {
                a.eq_ignore_ascii_case(b)
            }
            #[cfg(not(windows))]
            {
                a == b
            }
        }
    }
}

impl Core {
    pub fn load() -> Self {
        let cfg_path = config_path();
        let mut cfg: Config = std::fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // 老配置是「单个 AI provider」，这里迁移成列表并落盘一次
        let migrated = cfg.ai.normalize();
        let mut core = Self { cfg, cfg_path, db: None, ws: None, missing_ws: None, load_error: None };
        if migrated {
            let _ = core.save_config();
        }
        if let Some(ws) = core.cfg.workspace.clone() {
            if Path::new(&ws).exists() {
                if let Err(e) = core.open_workspace(PathBuf::from(&ws)) {
                    core.load_error = Some(format!("failed to open workspace {ws}: {e}"));
                }
            } else {
                // Do NOT create an empty workspace at a vanished path: the user would silently
                // lose sight of their real data. Surface it and let them re-pick.
                core.missing_ws = Some(ws);
                core.cfg.workspace = None;
            }
        }
        core
    }

    pub fn save_config(&self) -> Result<(), String> {
        if let Some(p) = self.cfg_path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&self.cfg_path, serde_json::to_string_pretty(&self.cfg).unwrap())
            .map_err(|e| e.to_string())
    }

    pub fn open_workspace(&mut self, path: PathBuf) -> Result<(), String> {
        std::fs::create_dir_all(path.join("pages")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(path.join(".app")).map_err(|e| e.to_string())?;
        let db = Connection::open(path.join(".app").join("index.sqlite")).map_err(|e| e.to_string())?;
        db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
        // GUI + MCP are separate processes sharing this file: WAL lets readers and the
        // writer make progress without blocking each other on every save.
        let _: String = db
            .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        db.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| e.to_string())?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS folder(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               parent_id INTEGER,
               name TEXT NOT NULL,
               sort INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS page(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               folder_id INTEGER,
               title TEXT NOT NULL,
               slug TEXT NOT NULL,
               rel_path TEXT NOT NULL UNIQUE,
               mtime INTEGER NOT NULL,
               created INTEGER NOT NULL,
               icon TEXT,
               favorite INTEGER NOT NULL DEFAULT 0,
               deleted_at INTEGER,
               cover TEXT, rev INTEGER NOT NULL DEFAULT 0);",
        )
        .map_err(|e| e.to_string())?;
        add_column_if_missing(&db, "page", "cover", "TEXT")?;
        // content revision for MCP/GUI conflict detection
        add_column_if_missing(&db, "page", "rev", "INTEGER NOT NULL DEFAULT 0")?;
        // migrations for workspaces created by earlier builds
        add_column_if_missing(&db, "page", "icon", "TEXT")?;
        add_column_if_missing(&db, "page", "favorite", "INTEGER NOT NULL DEFAULT 0")?;
        add_column_if_missing(&db, "page", "deleted_at", "INTEGER")?;
        // database-domain tables (and their own migrations) must exist before we touch db_meta
        crate::db::ensure_schema(&db)?;
        // the trash feature is gone: drop rows that an older build soft-deleted, along with
        // their files, so they cannot linger invisible (must run before the default-db check)
        purge_legacy_trash(&db, &path)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS chat_session(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               page_id INTEGER,
               title TEXT NOT NULL DEFAULT '新会话',
               created INTEGER NOT NULL,
               mtime INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS chat_message(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               session_id INTEGER NOT NULL,
               role TEXT NOT NULL,
               content TEXT NOT NULL,
               created INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS page_comment(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               page_id INTEGER NOT NULL,
               author TEXT NOT NULL DEFAULT '我',
               content TEXT NOT NULL,
               resolved INTEGER NOT NULL DEFAULT 0,
               created INTEGER NOT NULL);",
        )
        .map_err(|e| e.to_string())?;
        // 旧的 tantivy 索引目录：搜索改成文件扫描后不再需要，顺手清掉（老工作区只会大一次）。
        let legacy_index = path.join(".app").join("search-index");
        if legacy_index.exists() {
            let _ = std::fs::remove_dir_all(&legacy_index);
        }
        crate::db::ensure_default_task_db(&db)?;
        // 外部文件引用 + 页签恢复（schema 跟着工作区走）
        crate::ext::ensure_schema(&db)?;
        self.db = Some(db);
        self.ws = Some(path.clone());
        // 附件/封面预览：让本地资源服务知道工作区根目录（换工作区后自动跟着变）
        crate::assets::set_workspace(path.clone());
        // 文件监听：工作区 pages 目录（已接入文件夹在 vault_add 时补上）
        self.refresh_watch_roots();
        self.cfg.workspace = Some(path.to_string_lossy().to_string());
        self.missing_ws = None;
        self.save_config()?;
        Ok(())
    }

    pub(crate) fn db(&self) -> Result<&Connection, String> {
        self.db.as_ref().ok_or_else(|| "no workspace open".into())
    }

    pub fn ws(&self) -> Result<&Path, String> {
        self.ws.as_deref().ok_or_else(|| "no workspace open".into())
    }

    /// Files-first search: pages are read from disk, external files from the
    /// `ext_text` cache. `folder_ids` limits pages to those folders (「仅当前文件夹」).
    /// No index is consulted, so there is nothing to rebuild or keep in sync.
    pub fn search(
        &self,
        raw: &str,
        folder_ids: Option<&[i64]>,
        limit: usize,
    ) -> Result<Vec<crate::search::Hit>, String> {
        let q = crate::search::parse_query(raw);
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let db = self.db()?;
        let mut rows: Vec<(i64, String, String, i64)> = Vec::new();
        match folder_ids {
            Some(ids) if !ids.is_empty() => {
                let holes = std::iter::repeat("?").take(ids.len()).collect::<Vec<_>>().join(",");
                let sql = format!("SELECT id,title,rel_path,mtime FROM page WHERE folder_id IN ({holes})");
                let mut st = db.prepare(&sql).map_err(|e| e.to_string())?;
                let mapped = st
                    .query_map(rusqlite::params_from_iter(ids.iter()), |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                    })
                    .map_err(|e| e.to_string())?;
                for row in mapped {
                    rows.push(row.map_err(|e| e.to_string())?);
                }
            }
            _ => {
                let mut st = db
                    .prepare("SELECT id,title,rel_path,mtime FROM page")
                    .map_err(|e| e.to_string())?;
                let mapped = st
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .map_err(|e| e.to_string())?;
                for row in mapped {
                    rows.push(row.map_err(|e| e.to_string())?);
                }
            }
        }

        let mut scored: Vec<(f64, i64, crate::search::Hit)> = Vec::with_capacity(rows.len());
        // 读文件是 I/O 密集型：按可用核心分片并行，10k 页从 ~600ms 降到 ~100ms。
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 8);
        let chunk_size = rows.len().div_ceil(workers).max(1);
        let ws = self.ws()?.to_path_buf();
        let query = &q;
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in rows.chunks(chunk_size) {
                let ws = ws.clone();
                handles.push(scope.spawn(move || {
                    let mut local = Vec::new();
                    for (id, title, rel, mtime) in chunk {
                        let Some(body) = read_page_text_at(&ws, rel) else { continue };
                        if let Some((score, snippet)) = crate::search::evaluate(title, &body, query) {
                            local.push((
                                score,
                                *mtime,
                                crate::search::Hit {
                                    id: *id,
                                    kind: "page".into(),
                                    title: title.clone(),
                                    snippet,
                                },
                            ));
                        }
                    }
                    local
                }));
            }
            for handle in handles {
                if let Ok(local) = handle.join() {
                    scored.extend(local);
                }
            }
        });
        scored.extend(self.search_ext(&q)?);
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.2.id.cmp(&a.2.id))
        });
        Ok(scored.into_iter().take(limit.max(1)).map(|(_, _, hit)| hit).collect())
    }

    // ---------- database domain ----------

    pub fn db_list(&self) -> Result<Vec<crate::db::Database>, String> {
        crate::db::list_databases(self.db()?)
    }
    pub fn db_get(&self, id: i64) -> Result<crate::db::Database, String> {
        crate::db::get_database(self.db()?, id)
    }
    pub fn db_create(&self, name: &str, folder_id: Option<i64>) -> Result<crate::db::Database, String> {
        crate::db::create_database(self.db()?, name, None, folder_id)
    }
    pub fn db_rename(&self, id: i64, name: &str) -> Result<crate::db::Database, String> {
        crate::db::rename_database(self.db()?, id, name)
    }
    pub fn db_delete(&self, id: i64) -> Result<(), String> {
        crate::db::delete_database(self.db()?, id)
    }
    pub fn field_create(&self, db_id: i64, name: &str, ty: &str, config: Option<Value>) -> Result<crate::db::Field, String> {
        crate::db::create_field(self.db()?, db_id, name, ty, config)
    }
    pub fn field_update(&self, id: i64, name: Option<&str>, config: Option<Value>) -> Result<crate::db::Field, String> {
        crate::db::update_field(self.db()?, id, name, config)
    }
    pub fn field_delete(&self, id: i64) -> Result<(), String> {
        crate::db::delete_field(self.db()?, id)
    }
    pub fn field_convert(&self, id: i64, ty: &str) -> Result<crate::db::Field, String> {
        crate::db::convert_field(self.db()?, id, ty)
    }
    pub fn rows_delete(&self, ids: &[i64]) -> Result<(), String> {
        crate::db::delete_rows(self.db()?, ids)
    }
    pub fn rows_patch(&self, ids: &[i64], patch: &Value) -> Result<(), String> {
        crate::db::patch_rows(self.db()?, ids, patch)
    }
    pub fn field_move(&self, id: i64, delta: i64) -> Result<Vec<crate::db::Field>, String> {
        crate::db::move_field(self.db()?, id, delta)
    }
    pub fn rows_reorder(&self, db_id: i64, ids: &[i64]) -> Result<Vec<crate::db::Row>, String> {
        crate::db::reorder_rows(self.db()?, db_id, ids)
    }
    pub fn view_update(&self, id: i64, name: Option<&str>, config: Option<Value>) -> Result<crate::db::View, String> {
        crate::db::update_view(self.db()?, id, name, config)
    }
    pub fn view_create(&self, db_id: i64, name: &str, ty: &str) -> Result<crate::db::View, String> {
        crate::db::create_view(self.db()?, db_id, name, ty)
    }
    pub fn view_delete(&self, id: i64) -> Result<(), String> {
        crate::db::delete_view(self.db()?, id)
    }
    pub fn row_list(&self, db_id: i64) -> Result<Vec<crate::db::Row>, String> {
        crate::db::list_rows(self.db()?, db_id)
    }
    pub fn row_create(&self, db_id: i64, data: Option<Value>) -> Result<crate::db::Row, String> {
        crate::db::create_row(self.db()?, db_id, data)
    }
    pub fn row_update(&self, id: i64, data: Value) -> Result<crate::db::Row, String> {
        crate::db::update_row(self.db()?, id, data)
    }
    pub fn row_patch(&self, id: i64, patch: Value) -> Result<crate::db::Row, String> {
        crate::db::patch_row(self.db()?, id, patch)
    }
    pub fn row_move(&self, id: i64, sort: i64) -> Result<crate::db::Row, String> {
        crate::db::move_row(self.db()?, id, sort)
    }
    pub fn row_get(&self, id: i64) -> Result<crate::db::Row, String> {
        let conn = self.db()?;
        conn.query_row(
            "SELECT id,database_id,data,sort,created,mtime FROM db_row WHERE id=?1",
            [id],
            |r| {
                let data: String = r.get(2)?;
                Ok(crate::db::Row {
                    id: r.get(0)?,
                    database_id: r.get(1)?,
                    data: serde_json::from_str(&data).unwrap_or(serde_json::json!({})),
                    sort: r.get(3)?,
                    created: r.get(4)?,
                    mtime: r.get(5)?,
                })
            },
        )
        .map_err(|e| format!("row {id} not found: {e}"))
    }
    pub fn row_delete(&self, id: i64) -> Result<(), String> {
        crate::db::delete_row(self.db()?, id)
    }
    /// Default database used by MCP task tools (first database, creating one if absent).
    pub fn task_db(&self) -> Result<i64, String> {
        let conn = self.db()?;
        crate::db::ensure_default_task_db(conn)?;
        conn.query_row("SELECT id FROM db_meta ORDER BY id LIMIT 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())
    }
    /// Resolve a column by name (or "id") so agents can use human names instead of field ids.
    pub fn resolve_field(&self, db_id: i64, key: &str) -> Result<Option<i64>, String> {
        let fields = crate::db::list_fields(self.db()?, db_id)?;
        if key == "id" {
            return Ok(None);
        }
        Ok(fields
            .iter()
            .find(|f| f.name == key)
            .or_else(|| fields.iter().find(|f| f.name.eq_ignore_ascii_case(key)))
            .map(|f| f.id))
    }

    // ---------- folders ----------

    pub fn folder_list(&self) -> Result<Vec<FolderRow>, String> {
        let db = self.db()?;
        let mut st = db
            .prepare("SELECT id,parent_id,name,sort FROM folder ORDER BY sort,id")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| {
                Ok(FolderRow {
                    id: r.get(0)?,
                    parent_id: r.get(1)?,
                    name: r.get(2)?,
                    sort: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    fn folder_rel(&self, id: i64) -> Result<String, String> {
        let db = self.db()?;
        let mut parts: Vec<String> = Vec::new();
        let mut cur = Some(id);
        while let Some(cid) = cur {
            let (name, parent): (String, Option<i64>) = db
                .query_row("SELECT name,parent_id FROM folder WHERE id=?1", [cid], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .map_err(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => format!("文件夹 {cid} 不存在"),
                    other => other.to_string(),
                })?;
            parts.push(name);
            cur = parent;
        }
        parts.reverse();
        Ok(parts.join("/"))
    }

    pub fn folder_create(&self, parent_id: Option<i64>, name: &str) -> Result<FolderRow, String> {
        let db = self.db()?;
        db.execute(
            "INSERT INTO folder(parent_id,name,sort) VALUES(?1,?2,COALESCE((SELECT MAX(sort)+1 FROM folder),0))",
            rusqlite::params![parent_id, name],
        )
        .map_err(|e| e.to_string())?;
        let id = db.last_insert_rowid();
        let rel = self.folder_rel(id)?;
        std::fs::create_dir_all(self.ws()?.join("pages").join(&rel)).map_err(|e| e.to_string())?;
        Ok(FolderRow { id, parent_id, name: name.into(), sort: 0 })
    }

    fn descendant_folders(&self, id: i64) -> Result<Vec<i64>, String> {
        let all = self.folder_list()?;
        let mut out = vec![id];
        loop {
            let before = out.len();
            for f in &all {
                if let Some(p) = f.parent_id {
                    if out.contains(&p) && !out.contains(&f.id) {
                        out.push(f.id);
                    }
                }
            }
            if out.len() == before {
                break;
            }
        }
        Ok(out)
    }

    /// Recompute rel_path of every page under the given folders and move files on disk.
    fn refresh_paths(&self, folder_ids: &[i64]) -> Result<(), String> {
        let db = self.db()?;
        let ws = self.ws()?;
        for fid in folder_ids {
            let rel = self.folder_rel(*fid)?;
            let mut st = db
                .prepare("SELECT id,slug,rel_path FROM page WHERE folder_id=?1")
                .map_err(|e| e.to_string())?;
            let pages: Vec<(i64, String, String)> = st
                .query_map([fid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            for (pid, slug, old) in pages {
                let new = format!("pages/{}/{}.md", rel, slug);
                if new == old {
                    continue;
                }
                let op = ws.join(&old);
                let np = ws.join(&new);
                if let Some(parent) = np.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                for ext in ["md", "json"] {
                    let o = op.with_extension(ext);
                    let n = np.with_extension(ext);
                    if o.exists() {
                        std::fs::rename(&o, &n).map_err(|e| e.to_string())?;
                    }
                }
                db.execute("UPDATE page SET rel_path=?1 WHERE id=?2", rusqlite::params![new, pid])
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn folder_rename(&self, id: i64, name: &str) -> Result<(), String> {
        let db = self.db()?;
        let old_rel = self.folder_rel(id)?;
        db.execute("UPDATE folder SET name=?1 WHERE id=?2", rusqlite::params![name, id])
            .map_err(|e| e.to_string())?;
        let new_rel = self.folder_rel(id)?;
        let ws = self.ws()?;
        let o = ws.join("pages").join(&old_rel);
        let n = ws.join("pages").join(&new_rel);
        if o.exists() {
            if let Some(p) = n.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&o, &n).map_err(|e| e.to_string())?;
        }
        self.refresh_paths(&self.descendant_folders(id)?)
    }

    pub fn folder_move(&self, id: i64, new_parent: Option<i64>) -> Result<(), String> {
        if let Some(p) = new_parent {
            if self.descendant_folders(id)?.contains(&p) {
                return Err("cannot move a folder into itself".into());
            }
        }
        let db = self.db()?;
        let old_rel = self.folder_rel(id)?;
        db.execute("UPDATE folder SET parent_id=?1 WHERE id=?2", rusqlite::params![new_parent, id])
            .map_err(|e| e.to_string())?;
        let new_rel = self.folder_rel(id)?;
        let ws = self.ws()?;
        let o = ws.join("pages").join(&old_rel);
        let n = ws.join("pages").join(&new_rel);
        if o.exists() {
            if let Some(p) = n.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&o, &n).map_err(|e| e.to_string())?;
        }
        self.refresh_paths(&self.descendant_folders(id)?)
    }

    pub fn folder_delete(&self, id: i64) -> Result<(), String> {
        let ids = self.descendant_folders(id)?;
        let db = self.db()?;
        let ws = self.ws()?;
        for fid in &ids {
            let mut st = db
                .prepare("SELECT id,rel_path FROM page WHERE folder_id=?1")
                .map_err(|e| e.to_string())?;
            let pages: Vec<(i64, String)> = st
                .query_map([fid], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            for (pid, rel) in pages {
                self.remove_page_files(ws, &rel);
                db.execute("DELETE FROM page WHERE id=?1", [pid]).map_err(|e| e.to_string())?;
            }
            let rel = self.folder_rel(*fid)?;
            let dir = ws.join("pages").join(&rel);
            let _ = std::fs::remove_dir_all(&dir);
            // databases that live in this folder go with it (rows/fields/views cascade)
            let db_ids: Vec<i64> = {
                let mut st = db
                    .prepare("SELECT id FROM db_meta WHERE folder_id=?1")
                    .map_err(|e| e.to_string())?;
                let rows = st
                    .query_map([fid], |r| r.get(0))
                    .map_err(|e| e.to_string())?
                    .collect::<Result<Vec<i64>, _>>()
                    .map_err(|e| e.to_string())?;
                rows
            };
            for dbid in db_ids {
                crate::db::delete_database(db, dbid)?;
            }
            db.execute("DELETE FROM folder WHERE id=?1", [fid]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    // ---------- pages ----------

    pub fn page_list(&self) -> Result<Vec<PageRow>, String> {
        let db = self.db()?;
        let mut st = db
            .prepare(&format!(
                "SELECT {PAGE_COLS} FROM page ORDER BY mtime DESC,id DESC"
            ))
            .map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| page_row(r)).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn page_get(&self, id: i64) -> Result<PageRow, String> {
        let db = self.db()?;
        db.query_row(
            &format!("SELECT {PAGE_COLS} FROM page WHERE id=?1"),
            [id],
            |r| page_row(r),
        )
        .map_err(|e| e.to_string())
    }

    pub fn page_set_icon(&self, id: i64, icon: Option<&str>) -> Result<PageRow, String> {
        let db = self.db()?;
        db.execute(
            "UPDATE page SET icon=?1, mtime=?2 WHERE id=?3",
            rusqlite::params![icon, now(), id],
        )
        .map_err(|e| e.to_string())?;
        self.page_get(id)
    }

    pub fn page_set_favorite(&self, id: i64, favorite: bool) -> Result<PageRow, String> {
        let db = self.db()?;
        db.execute(
            "UPDATE page SET favorite=?1 WHERE id=?2",
            rusqlite::params![if favorite { 1 } else { 0 }, id],
        )
        .map_err(|e| e.to_string())?;
        self.page_get(id)
    }

    pub fn page_set_cover(&self, id: i64, cover: Option<&str>) -> Result<PageRow, String> {
        let db = self.db()?;
        db.execute(
            "UPDATE page SET cover=?1, mtime=?2 WHERE id=?3",
            rusqlite::params![cover, now(), id],
        )
        .map_err(|e| e.to_string())?;
        self.page_get(id)
    }

    // ---------- page comments ----------

    pub fn comments_list(&self, page_id: i64) -> Result<Vec<Value>, String> {
        let db = self.db()?;
        let mut st = db
            .prepare("SELECT id,author,content,resolved,created FROM page_comment WHERE page_id=?1 ORDER BY id DESC")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([page_id], |r| {
                Ok(serde_json::json!({
                    "id": r.get::<_, i64>(0)?,
                    "author": r.get::<_, String>(1)?,
                    "content": r.get::<_, String>(2)?,
                    "resolved": r.get::<_, i64>(3)? != 0,
                    "created": r.get::<_, i64>(4)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn comment_add(&self, page_id: i64, content: &str) -> Result<Value, String> {
        let db = self.db()?;
        db.execute(
            "INSERT INTO page_comment(page_id,author,content,resolved,created) VALUES(?1,'我',?2,0,?3)",
            rusqlite::params![page_id, content, now()],
        )
        .map_err(|e| e.to_string())?;
        let id = db.last_insert_rowid();
        Ok(serde_json::json!({ "id": id, "author": "我", "content": content, "resolved": false, "created": now() }))
    }

    pub fn comment_resolve(&self, id: i64, resolved: bool) -> Result<(), String> {
        let db = self.db()?;
        db.execute(
            "UPDATE page_comment SET resolved=?1 WHERE id=?2",
            rusqlite::params![if resolved { 1 } else { 0 }, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn comment_delete(&self, id: i64) -> Result<(), String> {
        let db = self.db()?;
        db.execute("DELETE FROM page_comment WHERE id=?1", [id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // ---------- favorites ----------

    pub fn favorites(&self) -> Result<Vec<NodeRef>, String> {
        let db = self.db()?;
        let mut out = Vec::new();
        let mut st = db
            .prepare("SELECT id,title,rel_path FROM page WHERE favorite=1 ORDER BY mtime DESC")
            .map_err(|e| e.to_string())?;
        out.extend(
            st.query_map([], |r| {
                Ok(NodeRef {
                    kind: "page".into(),
                    id: r.get(0)?,
                    title: r.get(1)?,
                    subtitle: Some(r.get::<_, String>(2)?),
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?,
        );
        let mut st2 = db
            .prepare("SELECT id,name FROM db_meta WHERE favorite=1 ORDER BY id")
            .map_err(|e| e.to_string())?;
        out.extend(
            st2.query_map([], |r| {
                Ok(NodeRef {
                    kind: "database".into(),
                    id: r.get(0)?,
                    title: r.get(1)?,
                    subtitle: Some("数据库".into()),
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?,
        );
        Ok(out)
    }

    pub fn db_set_favorite(&self, id: i64, favorite: bool) -> Result<(), String> {
        crate::db::set_favorite(self.db()?, id, favorite)
    }

    // ---------- MCP permissions ----------

    /// Coarse capability of a tool: "read" | "write" | "destructive".
    pub fn tool_kind(name: &str) -> &'static str {
        match name {
            "list_pages" | "read_page" | "search" | "db_list" | "list_tasks" | "list_folders"
            | "mcp_permissions_get" | "server_status" | "ext_list" | "ext_read" => "read",
            "delete_task" | "row_delete" | "page_delete" | "db_delete" | "field_delete" => {
                "destructive"
            }
            _ => "write",
        }
    }

    /// Re-reads `config.json` before a tool call so policy changes apply without a restart.
    /// The workspace stays pinned for the lifetime of the process: switching it underneath a
    /// running agent would silently write the old directory, so that case fails closed instead.
    pub fn reload_mcp_settings(&mut self) -> Result<(), String> {
        let raw = match std::fs::read_to_string(&self.cfg_path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.cfg.workspace.is_none() => {
                // Fresh checkout / first run: no config yet, keep the in-memory defaults.
                return Ok(());
            }
            Err(e) => {
                return Err(format!(
                    "无法读取 MCP 配置 {}：{e}（fail closed）",
                    self.cfg_path.display()
                ))
            }
        };
        let fresh: Config = serde_json::from_str(&raw)
            .map_err(|e| format!("MCP 配置解析失败：{e}（fail closed）"))?;
        let current = self.ws.as_ref().map(|p| p.to_string_lossy().into_owned());
        let next = fresh.workspace.clone();
        let workspace_ok = match (current.as_deref(), next.as_deref()) {
            (Some(a), Some(b)) => same_path(a, b),
            // No workspace in config: keep whatever this process already opened (legacy
            // default-workspace fallback in run_stdio).
            (Some(_), None) => true,
            (None, None) => true,
            // A process that never opened a workspace (missing/load-error startup) must still
            // surface that same error on every call instead of looking like a live switch.
            (None, Some(b)) => {
                self.missing_ws.as_deref() == Some(b)
                    || self
                        .load_error
                        .as_deref()
                        .map(|e| e.contains(b))
                        .unwrap_or(false)
            }
        };
        if !workspace_ok {
            return Err(format!(
                "工作区已切换（{} → {}）：请重启 MCP 连接后再试",
                current.unwrap_or_else(|| "未打开".into()),
                next.unwrap_or_else(|| "未设置".into())
            ));
        }
        self.cfg.mcp = fresh.mcp;
        Ok(())
    }

    /// Enforces `mcp` settings for a tool call; returns a human-readable reason when denied.
    pub fn check_mcp_permission(&self, name: &str) -> Result<(), String> {
        let m = &self.cfg.mcp;
        if !m.enabled {
            return Err("MCP 已禁用（设置 → MCP 权限 → 启用）".into());
        }
        if let Some(allowed) = m.tools.get(name).copied() {
            return if allowed {
                // an explicit per-tool allow overrides the coarse policy
                Ok(())
            } else {
                Err(format!("工具 {name} 已被单独禁用（设置 → MCP 权限）"))
            };
        }
        let kind = Self::tool_kind(name);
        let ok = match m.policy.as_str() {
            "read" => kind == "read",
            "rw" => kind == "read" || kind == "write",
            "all" => true,
            other => return Err(format!("未知的 MCP 权限级别: {other}")),
        };
        if !ok {
            return Err(format!(
                "当前 MCP 权限为「{}」，不允许 {} 类工具 {name}（设置 → MCP 权限可放宽）",
                match m.policy.as_str() {
                    "read" => "只读",
                    "rw" => "读写",
                    _ => "全部",
                },
                match kind {
                    "read" => "只读",
                    "destructive" => "删除/危险",
                    _ => "写入",
                }
            ));
        }
        Ok(())
    }

    // ---------- AI chat history (spec §5 chat_session / chat_message) ----------

    /// Most recent session for a page (or the global one when `page_id` is null), if any.
    pub fn chat_session_open(&self, page_id: Option<i64>) -> Result<Value, String> {
        let db = self.db()?;
        let found: Option<(i64, String, i64)> = if let Some(pid) = page_id {
            db.query_row(
                "SELECT id,title,mtime FROM chat_session WHERE page_id=?1 ORDER BY mtime DESC LIMIT 1",
                [pid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok()
        } else {
            db.query_row(
                "SELECT id,title,mtime FROM chat_session WHERE page_id IS NULL ORDER BY mtime DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok()
        };
        let (id, title) = match found {
            Some((id, title, _)) => (id, title),
            None => {
                let t = now();
                let title = match page_id {
                    Some(_) => "页面会话".to_string(),
                    None => "新会话".to_string(),
                };
                db.execute(
                    "INSERT INTO chat_session(page_id,title,created,mtime) VALUES(?1,?2,?3,?3)",
                    rusqlite::params![page_id, title, t],
                )
                .map_err(|e| e.to_string())?;
                (db.last_insert_rowid(), title)
            }
        };
        Ok(serde_json::json!({ "id": id, "title": title, "messages": self.chat_messages(id)? }))
    }

    pub fn chat_session_get(&self, id: i64) -> Result<Value, String> {
        let db = self.db()?;
        let (title, page_id) = db
            .query_row("SELECT title,page_id FROM chat_session WHERE id=?1", [id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))
            })
            .map_err(|e| format!("session {id} not found: {e}"))?;
        Ok(serde_json::json!({
            "id": id,
            "title": title,
            "page_id": page_id,
            "messages": self.chat_messages(id)?,
        }))
    }

    pub fn chat_messages(&self, session_id: i64) -> Result<Vec<Value>, String> {
        let db = self.db()?;
        let mut st = db
            .prepare("SELECT role,content,created FROM chat_message WHERE session_id=?1 ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([session_id], |r| {
                Ok(serde_json::json!({
                    "role": r.get::<_, String>(0)?,
                    "content": r.get::<_, String>(1)?,
                    "created": r.get::<_, i64>(2)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn chat_append(&self, session_id: i64, role: &str, content: &str) -> Result<(), String> {
        let db = self.db()?;
        let t = now();
        db.execute(
            "INSERT INTO chat_message(session_id,role,content,created) VALUES(?1,?2,?3,?4)",
            rusqlite::params![session_id, role, content, t],
        )
        .map_err(|e| e.to_string())?;
        // first user message becomes the session title (AppFlowy-style)
        if role == "user" {
            let has_title: bool = db
                .query_row(
                    "SELECT COUNT(1) FROM chat_message WHERE session_id=?1 AND role='user'",
                    [session_id],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap_or(0)
                == 1;
            if has_title {
                let title: String = content.chars().take(24).collect();
                db.execute(
                    "UPDATE chat_session SET title=?1 WHERE id=?2",
                    rusqlite::params![title, session_id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        db.execute("UPDATE chat_session SET mtime=?1 WHERE id=?2", rusqlite::params![t, session_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn chat_sessions(&self) -> Result<Vec<Value>, String> {
        let db = self.db()?;
        let mut st = db
            .prepare("SELECT id,page_id,title,mtime FROM chat_session ORDER BY mtime DESC LIMIT 50")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| {
                Ok(serde_json::json!({
                    "id": r.get::<_, i64>(0)?,
                    "page_id": r.get::<_, Option<i64>>(1)?,
                    "title": r.get::<_, String>(2)?,
                    "mtime": r.get::<_, i64>(3)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn chat_new_session(&self, page_id: Option<i64>) -> Result<i64, String> {
        let db = self.db()?;
        let t = now();
        db.execute(
            "INSERT INTO chat_session(page_id,title,created,mtime) VALUES(?1,'新会话',?2,?2)",
            rusqlite::params![page_id, t],
        )
        .map_err(|e| e.to_string())?;
        Ok(db.last_insert_rowid())
    }

    pub fn chat_clear(&self, session_id: i64) -> Result<(), String> {
        let db = self.db()?;
        db.execute("DELETE FROM chat_message WHERE session_id=?1", [session_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ---------- reminders (P3 提醒/通知) ----------

    /// Tasks due today or overdue (not completed), across every database that has a date field.
    pub fn due_tasks(&self) -> Result<Vec<Value>, String> {
        let db = self.db()?;
        let today = {
            // local date as yyyy-mm-dd (workspace timestamps are unix seconds)
            let now = now();
            let days = now / 86_400;
            // Best-effort civil date conversion (UTC-based; good enough for reminders).
            let mut z = days + 719_468;
            let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
            let doe = z - era * 146_097;
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let y = yoe + era * 400;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = if m <= 2 { y + 1 } else { y };
            z = 0;
            let _ = z;
            format!("{y:04}-{m:02}-{d:02}")
        };
        let dbs: Vec<(i64, String)> = {
            let mut st = db
                .prepare("SELECT id,name FROM db_meta")
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<Vec<(i64, String)>, _>>()
                .map_err(|e| e.to_string())?;
            rows
        };
        let mut out = Vec::new();
        for (db_id, db_name) in dbs {
            let fields = crate::db::list_fields(db, db_id)?;
            let Some(date_field) = fields.iter().find(|f| f.ty == "date") else {
                continue;
            };
            let title_field = fields
                .iter()
                .find(|f| f.ty == "text")
                .map(|f| f.id)
                .unwrap_or(0);
            let done_field = fields
                .iter()
                .find(|f| f.ty == "checkbox")
                .map(|f| f.id.to_string());
            let status_field = fields
                .iter()
                .find(|f| f.ty == "select")
                .map(|f| f.id.to_string());
            for row in crate::db::list_rows(db, db_id)? {
                let Some(date) = row.data.get(&date_field.id.to_string()).and_then(|v| v.as_str()) else {
                    continue;
                };
                let date = &date[..date.len().min(10)];
                if date > today.as_str() {
                    continue; // future
                }
                let done = done_field
                    .as_ref()
                    .and_then(|k| row.data.get(k.as_str()))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                    || status_field
                        .as_ref()
                        .and_then(|k| row.data.get(k.as_str()))
                        .and_then(|v| v.as_str())
                        == Some("done");
                if done {
                    continue;
                }
                out.push(serde_json::json!({
                    "database": db_name,
                    "database_id": db_id,
                    "row_id": row.id,
                    "title": row.data.get(&title_field.to_string()).and_then(|v| v.as_str()).unwrap_or("未命名"),
                    "date": date,
                    "overdue": date < today.as_str(),
                }));
            }
        }
        out.sort_by(|a, b| a["date"].as_str().cmp(&b["date"].as_str()));
        Ok(out)
    }

    // ---------- attachments (image upload) ----------

    /// Saves a pasted/uploaded file into `<ws>/attachments/` and returns its workspace-relative path.
    pub fn attach_save(&self, filename: &str, data_base64: &str) -> Result<String, String> {
        let ws = self.ws()?;
        let bytes = b64_decode(data_base64).ok_or("invalid base64 payload")?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("attachment too large (max 32MB)".into());
        }
        let ext = std::path::Path::new(filename)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("bin")
            .to_ascii_lowercase();
        let ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
        // content-addressed name keeps uploads deduplicated and avoids collisions
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in &bytes {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let name = format!("{hash:016x}.{}", if ext.is_empty() { "bin" } else { &ext });
        let dir = ws.join("attachments");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(&name), &bytes).map_err(|e| e.to_string())?;
        Ok(format!("attachments/{name}"))
    }

    /// Absolute path of a workspace-relative attachment (for Tauri's asset protocol).
    pub fn attach_path(&self, rel: &str) -> Result<String, String> {
        let clean = rel.trim_start_matches('/');
        if clean.contains("..") {
            return Err("invalid path".into());
        }
        let ws = self.ws()?;
        Ok(ws.join(clean).to_string_lossy().to_string())
    }

    /// Reads an attachment's bytes (bridge serves these to the web UI).
    pub fn attach_read(&self, rel: &str) -> Result<Vec<u8>, String> {
        let p = self.attach_path(rel)?;
        std::fs::read(&p).map_err(|e| format!("{rel}: {e}"))
    }

    // ---------- sync (git) ----------

    /// Fold the WAL back into `index.sqlite` before Git captures it. The WAL/SHM files are
    /// ignored by Git; without this a clone would silently miss recent writes.
    pub fn checkpoint_wal(&self) -> Result<(), String> {
        let Some(db) = &self.db else { return Ok(()) };
        for _ in 0..3 {
            let busy: i64 = db
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            if busy == 0 {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Err("数据库正被其他进程占用，暂时无法 checkpoint；请关闭 MCP 后重试 Git 操作".into())
    }

    pub fn sync_status(&self) -> Result<crate::sync::SyncStatus, String> {
        Ok(crate::sync::status(self.ws()?))
    }
    pub fn sync_init(&self) -> Result<crate::sync::SyncStatus, String> {
        self.checkpoint_wal()?;
        crate::sync::init(self.ws()?)
    }
    pub fn sync_set_remote(&self, url: &str) -> Result<crate::sync::SyncStatus, String> {
        crate::sync::set_remote(self.ws()?, url)
    }
    pub fn sync_commit(&self, message: &str) -> Result<crate::sync::SyncStatus, String> {
        self.checkpoint_wal()?;
        crate::sync::commit(self.ws()?, message)
    }
    pub fn sync_pull(&self) -> Result<crate::sync::SyncStatus, String> {
        self.checkpoint_wal()?;
        crate::sync::pull(self.ws()?)
    }
    pub fn sync_push(&self) -> Result<crate::sync::SyncStatus, String> {
        self.checkpoint_wal()?;
        crate::sync::push(self.ws()?)
    }

    fn slugify(title: &str) -> String {
        let mut s: String = title
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(&c) {
                    c
                } else if c.is_whitespace() || c == '-' || c == '_' {
                    '-'
                } else {
                    '\0'
                }
            })
            .filter(|c| *c != '\0')
            .collect();
        while s.contains("--") {
            s = s.replace("--", "-");
        }
        let s = s.trim_matches('-').chars().take(40).collect::<String>();
        if s.is_empty() {
            "page".into()
        } else {
            s
        }
    }

    fn unique_rel(&self, folder_id: Option<i64>, slug: &str) -> Result<(String, String), String> {
        let db = self.db()?;
        let folder_rel = match folder_id {
            Some(f) => self.folder_rel(f)?,
            None => String::new(),
        };
        let mut candidate = slug.to_string();
        let mut n = 1;
        loop {
            let rel = if folder_rel.is_empty() {
                format!("pages/{}.md", candidate)
            } else {
                format!("pages/{}/{}.md", folder_rel, candidate)
            };
            let exists: bool = db
                .query_row("SELECT COUNT(1) FROM page WHERE rel_path=?1", [&rel], |r| r.get::<_, i64>(0))
                .map_err(|e| e.to_string())?
                > 0;
            if !exists {
                return Ok((candidate, rel));
            }
            n += 1;
            candidate = format!("{}-{}", slug, n);
        }
    }

    fn write_page_files(&self, rel: &str, blocks: &Value) -> Result<String, String> {
        let ws = self.ws()?;
        let md_path = ws.join(rel);
        if let Some(p) = md_path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let md_text = md::blocks_to_md(blocks);
        // Sidecar first (authoritative), then the readable mirror. Each file is replaced
        // atomically so a crash or a concurrent reader never sees a half-written page.
        write_atomic(
            &md_path.with_extension("json"),
            serde_json::to_string_pretty(blocks).unwrap_or_default().as_bytes(),
        )?;
        write_atomic(&md_path, md_text.as_bytes())?;
        Ok(md_text)
    }

    fn read_sidecar(&self, rel: &str) -> Result<Value, String> {
        let p = self.ws()?.join(rel).with_extension("json");
        let s = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
        serde_json::from_str(&s).map_err(|e| e.to_string())
    }

    fn remove_page_files(&self, ws: &Path, rel: &str) {
        let p = ws.join(rel);
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(p.with_extension("json"));
    }

    pub fn page_create(
        &self,
        folder_id: Option<i64>,
        title: &str,
        blocks: Option<Value>,
    ) -> Result<PageRow, String> {
        let blocks = blocks.unwrap_or_else(|| {
            serde_json::json!([
                { "id": "init-h", "type": "heading", "props": { "level": 1 }, "content": title, "children": [] },
                { "id": "init-p", "type": "paragraph", "props": {}, "content": "", "children": [] }
            ])
        });
        let (slug, rel) = self.unique_rel(folder_id, &Self::slugify(title))?;
        self.write_page_files(&rel, &blocks)?;
        let db = self.db()?;
        let t = now();
        db.execute(
            "INSERT INTO page(folder_id,title,slug,rel_path,mtime,created) VALUES(?1,?2,?3,?4,?5,?5)",
            rusqlite::params![folder_id, title, slug, rel, t],
        )
        .map_err(|e| e.to_string())?;
        let id = db.last_insert_rowid();
        self.page_get(id)
    }

    /// Saves blocks with an optional optimistic-concurrency check.
    /// `expected_rev` comes from `read_page` / `page_load`; a mismatch returns
    /// `REV_CONFLICT:<current>` without touching the disk files.
    pub fn page_save(&self, id: i64, blocks: &Value, expected_rev: Option<i64>) -> Result<PageRow, String> {
        let row = self.page_get(id)?;
        if let Some(rev) = expected_rev {
            if row.rev != rev {
                return Err(format!("REV_CONFLICT:{}", row.rev));
            }
        }
        let db = self.db()?;
        let t = now();
        // Reserve the new revision first: two processes that read the same rev
        // cannot both win, and the loser never rewrites the files.
        let changed = match expected_rev {
            Some(rev) => db.execute(
                "UPDATE page SET mtime=?1, rev=rev+1 WHERE id=?2 AND rev=?3",
                rusqlite::params![t, id, rev],
            ),
            None => db.execute(
                "UPDATE page SET mtime=?1, rev=rev+1 WHERE id=?2",
                rusqlite::params![t, id],
            ),
        }
        .map_err(|e| e.to_string())?;
        if changed == 0 {
            let current = self.page_get(id)?;
            return Err(format!("REV_CONFLICT:{}", current.rev));
        }
        self.write_page_files(&row.rel_path, blocks)?;
        self.page_get(id)
    }

    pub fn page_load(&self, id: i64) -> Result<(PageRow, Value, String), String> {
        let row = self.page_get(id)?;
        let blocks = self.read_sidecar(&row.rel_path)?;
        let md_text = std::fs::read_to_string(self.ws()?.join(&row.rel_path)).map_err(|e| e.to_string())?;
        Ok((row, blocks, md_text))
    }

    pub fn page_rename(&self, id: i64, title: &str) -> Result<PageRow, String> {
        let db = self.db()?;
        db.execute("UPDATE page SET title=?1, mtime=?2 WHERE id=?3", rusqlite::params![title, now(), id])
            .map_err(|e| e.to_string())?;
        let row = self.page_get(id)?;
        Ok(row)
    }

    pub fn page_move(&self, id: i64, folder_id: Option<i64>) -> Result<PageRow, String> {
        let row = self.page_get(id)?;
        let folder_rel = match folder_id {
            Some(f) => self.folder_rel(f)?,
            None => String::new(),
        };
        let new = if folder_rel.is_empty() {
            format!("pages/{}.md", row.slug)
        } else {
            format!("pages/{}/{}.md", folder_rel, row.slug)
        };
        let ws = self.ws()?;
        let o = ws.join(&row.rel_path);
        let n = ws.join(&new);
        if let Some(p) = n.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        for ext in ["md", "json"] {
            let oo = o.with_extension(ext);
            let nn = n.with_extension(ext);
            if oo.exists() {
                std::fs::rename(&oo, &nn).map_err(|e| e.to_string())?;
            }
        }
        let db = self.db()?;
        db.execute(
            "UPDATE page SET folder_id=?1, rel_path=?2, mtime=?3 WHERE id=?4",
            rusqlite::params![folder_id, new, now(), id],
        )
        .map_err(|e| e.to_string())?;
        self.page_get(id)
    }

    /// Permanent delete: removes the row, both files and the search entry. There is no trash.
    pub fn page_delete(&self, id: i64) -> Result<(), String> {
        let row = self.page_get(id)?;
        self.remove_page_files(self.ws()?, &row.rel_path);
        let db = self.db()?;
        db.execute("DELETE FROM page WHERE id=?1", [id]).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Read a page body for search: `.md` is the human-readable truth, the sidecar is the
/// fallback when the mirror is missing.
fn read_page_text_at(ws: &Path, rel: &str) -> Option<String> {
    if let Ok(text) = std::fs::read_to_string(ws.join(rel)) {
        return Some(text);
    }
    let json = Path::new(rel).with_extension("json");
    let raw = std::fs::read_to_string(ws.join(json)).ok()?;
    let blocks: Value = serde_json::from_str(&raw).ok()?;
    Some(md::blocks_to_text(&blocks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A workspace created by an earlier build (no icon/favorite/deleted_at, no db_* tables)
    /// must upgrade in place: pages stay readable and the database domain is created.
    #[test]
    fn opens_legacy_workspace() {
        let dir = std::env::temp_dir().join(format!("xin-legacy-ws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pages")).unwrap();
        std::fs::create_dir_all(dir.join(".app")).unwrap();
        {
            let conn = Connection::open(dir.join(".app").join("index.sqlite")).unwrap();
            conn.execute_batch(
                "CREATE TABLE folder(id INTEGER PRIMARY KEY AUTOINCREMENT, parent_id INTEGER,
                   name TEXT NOT NULL, sort INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE page(id INTEGER PRIMARY KEY AUTOINCREMENT, folder_id INTEGER,
                   title TEXT NOT NULL, slug TEXT NOT NULL, rel_path TEXT NOT NULL UNIQUE,
                   mtime INTEGER NOT NULL, created INTEGER NOT NULL);
                 INSERT INTO page(folder_id,title,slug,rel_path,mtime,created)
                   VALUES(NULL,'老页面','lao','pages/lao.md',1,1);",
            )
            .unwrap();
        }
        std::fs::write(dir.join("pages").join("lao.md"), "# 老页面\n").unwrap();
        std::fs::write(
            dir.join("pages").join("lao.json"),
            r#"[{"id":"a","type":"heading","props":{"level":1},"content":[{"type":"text","text":"老页面","styles":{}}],"children":[]}]"#,
        )
        .unwrap();

        let mut core = Core {
            cfg: Config::default(),
            cfg_path: dir.join(format!("cfg.json")),
            db: None,
            ws: None,
            missing_ws: None,
            load_error: None,
        };
        core.open_workspace(dir.clone()).unwrap();

        let pages = core.page_list().unwrap();
        assert_eq!(pages.len(), 1, "legacy page still listed");
        assert_eq!(pages[0].title, "老页面");
        assert!(pages[0].icon.is_none() && !pages[0].favorite, "new columns defaulted");
        assert_eq!(core.db_list().unwrap().len(), 1, "database domain created on upgrade");

        // deleting is permanent now: the row and its files are gone, nothing to restore
        let (md, json) = (dir.join("pages").join("lao.md"), dir.join("pages").join("lao.json"));
        core.page_delete(pages[0].id).unwrap();
        assert!(core.page_list().unwrap().is_empty());
        assert!(!md.exists() && !json.exists(), "page files removed with the row");

        // Windows keeps mmap handles open until the index is dropped
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// GUI + MCP share one SQLite file; WAL keeps readers from blocking the writer.
    #[test]
    fn workspace_uses_wal_and_can_checkpoint() {
        let dir = std::env::temp_dir().join(format!("xin-wal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut core = Core {
            cfg: Config::default(),
            cfg_path: dir.join(format!("cfg.json")),
            db: None,
            ws: None,
            missing_ws: None,
            load_error: None,
        };
        core.open_workspace(dir.clone()).unwrap();
        let mode: String = core
            .db()
            .unwrap()
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        core.checkpoint_wal().unwrap();
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Optimistic concurrency: a stale `expected_rev` never rewrites the page.
    #[test]
    fn page_save_rejects_stale_rev() {
        let dir = std::env::temp_dir().join(format!("xin-rev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut core = Core {
            cfg: Config::default(),
            cfg_path: dir.join(format!("cfg.json")),
            db: None,
            ws: None,
            missing_ws: None,
            load_error: None,
        };
        core.open_workspace(dir.clone()).unwrap();
        let page = core.page_create(None, "并发", None).unwrap();
        assert_eq!(page.rev, 0);
        let blocks = serde_json::json!([
            { "id": "a", "type": "paragraph", "props": {}, "content": "v1", "children": [] }
        ]);
        let saved = core.page_save(page.id, &blocks, Some(0)).unwrap();
        assert_eq!(saved.rev, 1);
        let tmp_left = std::fs::read_dir(dir.join("pages"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(tmp_left, 0, "atomic writes leave no temp files");
        let err = core.page_save(page.id, &blocks, Some(0)).unwrap_err();
        assert!(err.starts_with("REV_CONFLICT:1"), "got {err}");
        assert_eq!(core.page_get(page.id).unwrap().rev, 1, "stale write did not bump rev");
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// MCP re-reads policy on every call but refuses to switch workspace underneath the process.
    #[test]
    fn mcp_reloads_policy_and_pins_workspace() {
        let dir = std::env::temp_dir().join(format!("xin-mcp-reload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut core = Core {
            cfg: Config::default(),
            cfg_path: dir.join(format!("cfg.json")),
            db: None,
            ws: None,
            missing_ws: None,
            load_error: None,
        };
        core.open_workspace(dir.clone()).unwrap();
        // First run: no config yet, but the server already opened the default workspace.
        core.reload_mcp_settings().unwrap();
        let write = |policy: &str, ws: &Path| {
            std::fs::write(
                dir.join("cfg.json"),
                serde_json::json!({
                    "workspace": ws.to_string_lossy(),
                    "mcp": { "enabled": true, "policy": policy, "tools": {} }
                })
                .to_string(),
            )
            .unwrap();
        };
        write("read", &dir);
        core.reload_mcp_settings().unwrap();
        assert_eq!(core.cfg.mcp.policy, "read");
        write("all", &dir);
        core.reload_mcp_settings().unwrap();
        assert_eq!(core.cfg.mcp.policy, "all", "policy changes apply without restart");
        write("all", &dir.join("elsewhere"));
        assert!(core.reload_mcp_settings().is_err(), "workspace switch must fail closed");
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Rows soft-deleted by a build that still had a trash are purged when the workspace opens,
    /// because there is no longer any way to restore or clear them.
    #[test]
    fn purges_legacy_soft_deleted_rows() {
        let dir = std::env::temp_dir().join(format!("xin-legacy-trash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pages")).unwrap();
        std::fs::create_dir_all(dir.join(".app")).unwrap();
        std::fs::write(dir.join("pages").join("gone.md"), "# 已删\n").unwrap();

        let mut core = Core {
            cfg: Config::default(),
            cfg_path: dir.join(format!("cfg.json")),
            db: None,
            ws: None,
            missing_ws: None,
            load_error: None,
        };
        core.open_workspace(dir.clone()).unwrap();
        // simulate the old soft delete after the schema exists
        {
            let db = core.db().unwrap();
            db.execute(
                "INSERT INTO page(folder_id,title,slug,rel_path,mtime,created,deleted_at)
                 VALUES(NULL,'已删','gone','pages/gone.md',1,1,1)",
                [],
            )
            .unwrap();
        }
        drop(core);

        let mut again = Core {
            cfg: Config::default(),
            cfg_path: dir.join(format!("cfg.json")),
            db: None,
            ws: None,
            missing_ws: None,
            load_error: None,
        };
        again.open_workspace(dir.clone()).unwrap();
        assert!(again.page_list().unwrap().is_empty(), "soft-deleted page purged on open");
        assert!(!dir.join("pages").join("gone.md").exists(), "its file removed too");
        let n: i64 = again
            .db()
            .unwrap()
            .query_row("SELECT COUNT(1) FROM page", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "row physically deleted");

        drop(again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Databases can live in a folder; deleting the folder takes them (and their rows/views) along.
    #[test]
    fn folder_delete_takes_its_databases() {
        let dir = std::env::temp_dir().join(format!("xin-folder-db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut core = Core {
            cfg: Config::default(),
            cfg_path: dir.join(format!("cfg.json")),
            db: None,
            ws: None,
            missing_ws: None,
            load_error: None,
        };
        core.open_workspace(dir.clone()).unwrap();

        let folder = core.folder_create(None, "夹").unwrap();
        let db = core.db_create("夹内库", Some(folder.id)).unwrap();
        assert_eq!(db.folder_id, Some(folder.id), "database remembers its folder");
        assert_eq!(core.db_list().unwrap().len(), 2, "default 任务 + 夹内库");
        core.row_create(db.id, None).unwrap();

        core.folder_delete(folder.id).unwrap();
        assert!(!core.folder_list().unwrap().iter().any(|f| f.id == folder.id), "folder gone");
        assert!(core.db_get(db.id).is_err(), "database in the folder went with it");
        assert_eq!(core.db_list().unwrap().len(), 1, "only 任务 left");
        let orphans: i64 = core
            .db()
            .unwrap()
            .query_row("SELECT COUNT(1) FROM db_view WHERE database_id=?1", [db.id], |r| r.get(0))
            .unwrap();
        assert_eq!(orphans, 0, "views cascade-deleted");

        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 老配置是一个 provider，读进来要能迁移成列表；保存时不再写旧字段。
    #[test]
    fn migrates_legacy_single_provider_ai_config() {
        let legacy: Config = serde_json::from_str(
            r#"{
                "workspace": null,
                "ai": {
                    "provider": "ollama",
                    "model": "llama3.1",
                    "base_url": "",
                    "api_key": "",
                    "ollama_url": "http://127.0.0.1:9999"
                }
            }"#,
        )
        .unwrap();
        let mut ai = legacy.ai;
        assert!(ai.normalize(), "迁移算作改动");
        assert_eq!(ai.providers.len(), 1);
        assert_eq!(ai.providers[0].kind, "ollama");
        assert_eq!(ai.providers[0].base_url, "http://127.0.0.1:9999", "ollama 地址迁到 base_url");
        assert_eq!(ai.providers[0].model, "llama3.1");
        assert_eq!(ai.active, ai.providers[0].id, "active 指向唯一 provider");

        let saved = serde_json::to_string(&ai).unwrap();
        assert!(!saved.contains("\"ollama_url\""), "旧字段不再写回");
        assert!(saved.contains("\"providers\""));

        // 再多一条也只能有一个 active，resolve 能按 id 取
        let extra = AiProvider {
            id: "second".into(),
            name: "DeepSeek".into(),
            kind: "openai".into(),
            base_url: "https://api.deepseek.com/v1".into(),
            api_key: "k".into(),
            model: "deepseek-chat".into(),
        };
        ai.providers.push(extra.clone());
        assert!(!ai.normalize(), "已有有效配置时不再改");
        assert_eq!(ai.resolve(Some("second")).unwrap().model, "deepseek-chat");
        assert_eq!(ai.resolve(None).unwrap().id, ai.active, "不指定时用默认");
        assert!(ai.resolve(Some("nope")).unwrap().id == ai.active, "未知 id 回落到默认");
    }

    fn blocks(text: &str) -> Value {
        json!([{
            "id": "b1",
            "type": "paragraph",
            "props": {},
            "content": [{ "type": "text", "text": text }],
            "children": []
        }])
    }

    fn temp_core(_tag: &str, dir: &std::path::Path) -> Core {
        let mut core = Core {
            cfg: Config::default(),
            cfg_path: dir.join(format!("cfg.json")),
            db: None,
            ws: None,
            missing_ws: None,
            load_error: None,
        };
        core.open_workspace(dir.join("ws")).unwrap();
        core
    }

    /// 文件即索引：搜索直接读 Markdown，中文单字/多字都命中；标题优先于正文。
    #[test]
    fn search_scans_files_and_handles_chinese() {
        let dir = std::env::temp_dir().join(format!(
            "xin-search-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let core = temp_core("search", &dir);
        let folder = core.folder_create(None, "项目").unwrap();
        let a = core
            .page_create(Some(folder.id), "紫金山观测", Some(blocks("夜里的紫金山很安静")))
            .unwrap();
        let b = core
            .page_create(None, "随笔", Some(blocks("周末去了紫金山")))
            .unwrap();

        // 单字查询（二元组索引会漏掉的那一类）
        assert!(core.search("紫", None, 10).unwrap().iter().any(|h| h.id == a.id));
        // 标题命中排在正文命中之前
        let hits = core.search("紫金山", None, 10).unwrap();
        assert_eq!(hits[0].id, a.id, "{hits:?}");
        assert!(hits.iter().any(|h| h.id == b.id));
        // 文件夹过滤在 SQL 层完成：根目录的 b 不在结果里
        let scoped = core.search("紫金山", Some(&[folder.id]), 10).unwrap();
        assert!(scoped.iter().all(|h| h.id == a.id), "{scoped:?}");
        // 没有命中的词
        assert!(core.search("不存在的词", None, 10).unwrap().is_empty());

        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 外部文件：第一次搜索按需抽文本；文件改了以后缓存失效并重新抽取。
    #[test]
    fn search_external_text_cache_refreshes_on_change() {
        let dir = std::env::temp_dir().join(format!(
            "xin-ext-search-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = temp_core("ext-search", &dir);
        let file = dir.join("会议记录.txt");
        std::fs::write(&file, "紫金山会议纪要").unwrap();
        let adopted = core.ext_adopt(&[file.to_string_lossy().to_string()]).unwrap();
        assert_eq!(adopted.files.len(), 1);
        assert!(
            core.search("紫金山", None, 10).unwrap().iter().any(|h| h.kind == "ext"),
            "外部文本应进搜索"
        );

        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&file, "另一份记录，包含新词").unwrap();
        assert!(
            core.search("紫金山", None, 10).unwrap().iter().all(|h| h.kind != "ext"),
            "旧文本不能继续命中"
        );
        assert!(
            core.search("新词", None, 10).unwrap().iter().any(|h| h.kind == "ext"),
            "新文本应命中"
        );

        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 10k 页的扫描基准：手动跑 `cargo test --lib search_bench_10k_pages -- --ignored --nocapture`。
    /// 只打印数字，不作为 CI 门槛（机器差异大）；目标是热查询 p95 < 100ms。
    #[test]
    #[ignore = "10k-page benchmark; run with --ignored --nocapture"]
    fn search_bench_10k_pages() {
        use std::time::Instant;
        let dir = std::env::temp_dir().join(format!(
            "xin-search-bench-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let core = temp_core("bench", &dir);
        let ws = core.ws().unwrap().to_path_buf();
        std::fs::create_dir_all(ws.join("pages")).unwrap();
        {
            let db = core.db().unwrap();
            let mut st = db
                .prepare("INSERT INTO page(folder_id,title,slug,rel_path,mtime,created) VALUES(NULL,?1,?2,?3,?4,?4)")
                .unwrap();
            let filler = "很长的正文用来放大扫描成本。".repeat(16);
            for i in 0..10_000i64 {
                let rel = format!("pages/p{i}.md");
                let body = format!("# 笔记 {i}\n\n第 {i} 篇，包含通用词 项目 和 记录。{filler}");
                std::fs::write(ws.join(&rel), body).unwrap();
                st.execute(rusqlite::params![
                    format!("笔记 {i}"),
                    format!("p{i}"),
                    rel,
                    1_700_000_000i64 + i
                ])
                .unwrap();
            }
        }

        let _ = core.search("项目", None, 30).unwrap(); // warm-up
        let mut times = Vec::new();
        for _ in 0..20 {
            let t = Instant::now();
            let hits = core.search("项目 记录", None, 30).unwrap();
            assert_eq!(hits.len(), 30);
            times.push(t.elapsed().as_millis());
        }
        times.sort_unstable();
        println!(
            "10k pages: p50={}ms p95={}ms max={}ms",
            times[10], times[19], times[19]
        );

        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
