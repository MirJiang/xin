//! Workspace core: config + SQLite metadata + on-disk pages (.md mirror + .json sidecar).
//! Layout (spec §5): <workspace>/pages/<folder-path>/<slug>.md (+ .json), <workspace>/.app/index.sqlite.
use crate::md;
use crate::search::SearchIndex;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct AiSettings {
    pub provider: String, // "openai" (OpenAI-compatible / DeepSeek) | "ollama"
    pub model: String,
    pub base_url: String,
    pub api_key: String,
    pub ollama_url: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: "openai".into(),
            model: "deepseek-chat".into(),
            base_url: "https://api.deepseek.com/v1".into(),
            api_key: String::new(),
            ollama_url: "http://localhost:11434".into(),
        }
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
    /// Queue writes for human approval instead of applying them immediately.
    pub approval: bool,
}

impl Default for McpSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            policy: "rw".into(),
            tools: Default::default(),
            approval: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Config {
    pub workspace: Option<String>,
    #[serde(default)]
    pub ai: AiSettings,
    #[serde(default)]
    pub mcp: McpSettings,
}

#[derive(Serialize, Clone)]
pub struct FolderRow {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub sort: i64,
}

#[derive(Serialize, Clone)]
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
}

/// One entry of the trash (page or database), AppFlowy-style.
#[derive(Serialize, Clone)]
pub struct TrashItem {
    pub kind: String, // "page" | "database"
    pub id: i64,
    pub title: String,
    pub deleted_at: i64,
    pub subtitle: Option<String>,
}

const PAGE_COLS: &str = "id,folder_id,title,slug,rel_path,mtime,created,icon,favorite,cover";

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
    pub search: Option<SearchIndex>,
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
    let appdata = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(appdata).join("xin").join("config.json")
}

pub fn default_workspace() -> PathBuf {
    let home = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Documents").join("XinWorkspace")
}

impl Core {
    pub fn load() -> Self {
        let cfg_path = config_path();
        let cfg: Config = std::fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut core = Self { cfg, cfg_path, db: None, ws: None, search: None, missing_ws: None, load_error: None };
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
               cover TEXT);",
        )
        .map_err(|e| e.to_string())?;
        add_column_if_missing(&db, "page", "cover", "TEXT")?;
        // migrations for workspaces created by earlier builds
        add_column_if_missing(&db, "page", "icon", "TEXT")?;
        add_column_if_missing(&db, "page", "favorite", "INTEGER NOT NULL DEFAULT 0")?;
        add_column_if_missing(&db, "page", "deleted_at", "INTEGER")?;
        // database-domain tables (and their own migrations) must exist before we touch db_meta
        crate::db::ensure_schema(&db)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS mcp_pending(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               tool TEXT NOT NULL,
               args TEXT NOT NULL,
               created INTEGER NOT NULL,
               status TEXT NOT NULL DEFAULT 'pending',
               result TEXT);
             CREATE TABLE IF NOT EXISTS chat_session(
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
        let search = SearchIndex::open(&path.join(".app").join("search-index"))?;
        crate::db::ensure_default_task_db(&db)?;
        self.db = Some(db);
        self.ws = Some(path.clone());
        self.search = Some(search);
        self.cfg.workspace = Some(path.to_string_lossy().to_string());
        self.missing_ws = None;
        self.save_config()?;
        self.reindex()?;
        Ok(())
    }

    fn db(&self) -> Result<&Connection, String> {
        self.db.as_ref().ok_or_else(|| "no workspace open".into())
    }

    pub fn ws(&self) -> Result<&Path, String> {
        self.ws.as_deref().ok_or_else(|| "no workspace open".into())
    }

    pub fn reindex(&self) -> Result<(), String> {
        let s = self.search.as_ref().ok_or("no workspace open")?;
        s.clear()?;
        for p in self.page_list()? {
            let blocks = self.read_sidecar(&p.rel_path).unwrap_or(Value::Array(vec![]));
            let _ = s.upsert(p.id, &p.title, &md::blocks_to_text(&blocks));
        }
        Ok(())
    }

    // ---------- database domain ----------

    pub fn db_list(&self) -> Result<Vec<crate::db::Database>, String> {
        crate::db::list_databases(self.db()?)
    }
    pub fn db_get(&self, id: i64) -> Result<crate::db::Database, String> {
        crate::db::get_database(self.db()?, id)
    }
    pub fn db_create(&self, name: &str) -> Result<crate::db::Database, String> {
        crate::db::create_database(self.db()?, name, None)
    }
    pub fn db_rename(&self, id: i64, name: &str) -> Result<crate::db::Database, String> {
        crate::db::rename_database(self.db()?, id, name)
    }
    pub fn db_delete(&self, id: i64) -> Result<(), String> {
        crate::db::trash_database(self.db()?, id)
    }
    pub fn db_purge(&self, id: i64) -> Result<(), String> {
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
                .map_err(|e| e.to_string())?;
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
                if let Some(s) = &self.search {
                    let _ = s.delete(pid);
                }
                db.execute("DELETE FROM page WHERE id=?1", [pid]).map_err(|e| e.to_string())?;
            }
            let rel = self.folder_rel(*fid)?;
            let dir = ws.join("pages").join(&rel);
            let _ = std::fs::remove_dir_all(&dir);
            db.execute("DELETE FROM folder WHERE id=?1", [fid]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    // ---------- pages ----------

    pub fn page_list(&self) -> Result<Vec<PageRow>, String> {
        let db = self.db()?;
        let mut st = db
            .prepare(&format!(
                "SELECT {PAGE_COLS} FROM page WHERE deleted_at IS NULL ORDER BY mtime DESC,id DESC"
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

    // ---------- trash (soft delete) ----------

    pub fn trash_list(&self) -> Result<Vec<TrashItem>, String> {
        let db = self.db()?;
        let mut out = Vec::new();
        let mut st = db
            .prepare(
                "SELECT p.id,p.title,p.rel_path,p.deleted_at FROM page p
                 WHERE p.deleted_at IS NOT NULL ORDER BY p.deleted_at DESC",
            )
            .map_err(|e| e.to_string())?;
        let pages = st
            .query_map([], |r| {
                Ok(TrashItem {
                    kind: "page".into(),
                    id: r.get(0)?,
                    title: r.get(1)?,
                    subtitle: Some(r.get::<_, String>(2)?),
                    deleted_at: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        out.extend(pages);
        let mut st2 = db
            .prepare("SELECT id,name,deleted_at FROM db_meta WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC")
            .map_err(|e| e.to_string())?;
        let dbs = st2
            .query_map([], |r| {
                Ok(TrashItem {
                    kind: "database".into(),
                    id: r.get(0)?,
                    title: r.get(1)?,
                    subtitle: Some("数据库".into()),
                    deleted_at: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        out.extend(dbs);
        out.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
        Ok(out)
    }

    pub fn trash_restore(&self, kind: &str, id: i64) -> Result<(), String> {
        let db = self.db()?;
        let table = match kind {
            "page" => "page",
            "database" => "db_meta",
            _ => return Err(format!("unknown trash kind: {kind}")),
        };
        db.execute(&format!("UPDATE {table} SET deleted_at=NULL WHERE id=?1"), [id])
            .map_err(|e| e.to_string())?;
        if kind == "page" {
            if let Ok(row) = self.page_get(id) {
                if let Some(s) = &self.search {
                    let blocks = self.read_sidecar(&row.rel_path).unwrap_or(Value::Array(vec![]));
                    let _ = s.upsert(row.id, &row.title, &md::blocks_to_text(&blocks));
                }
            }
        }
        Ok(())
    }

    pub fn trash_purge(&self, kind: &str, id: i64) -> Result<(), String> {
        if kind == "page" {
            return self.page_purge(id);
        }
        if kind == "database" {
            return self.db_purge(id);
        }
        Err(format!("unknown trash kind: {kind}"))
    }

    pub fn favorites(&self) -> Result<Vec<TrashItem>, String> {
        let db = self.db()?;
        let mut out = Vec::new();
        let mut st = db
            .prepare("SELECT id,title,rel_path FROM page WHERE favorite=1 AND deleted_at IS NULL ORDER BY mtime DESC")
            .map_err(|e| e.to_string())?;
        out.extend(
            st.query_map([], |r| {
                Ok(TrashItem {
                    kind: "page".into(),
                    id: r.get(0)?,
                    title: r.get(1)?,
                    subtitle: Some(r.get::<_, String>(2)?),
                    deleted_at: 0,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?,
        );
        let mut st2 = db
            .prepare("SELECT id,name FROM db_meta WHERE favorite=1 AND deleted_at IS NULL ORDER BY id")
            .map_err(|e| e.to_string())?;
        out.extend(
            st2.query_map([], |r| {
                Ok(TrashItem {
                    kind: "database".into(),
                    id: r.get(0)?,
                    title: r.get(1)?,
                    subtitle: Some("数据库".into()),
                    deleted_at: 0,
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

    // ---------- MCP permissions / approval queue ----------

    /// Coarse capability of a tool: "read" | "write" | "destructive".
    pub fn tool_kind(name: &str) -> &'static str {
        match name {
            "list_pages" | "read_page" | "search" | "db_list" | "list_tasks" | "list_pending"
            | "chat_history" | "mcp_permissions_get" => "read",
            "trash_purge" | "page_purge" | "row_delete" | "db_delete" | "field_delete" => "destructive",
            _ => "write",
        }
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
                    _ => "写入",
                }
            ));
        }
        Ok(())
    }

    pub fn mcp_approval_on(&self) -> bool {
        self.cfg.mcp.approval
    }

    pub fn mcp_queue(&self, tool: &str, args: &Value) -> Result<i64, String> {
        let db = self.db()?;
        db.execute(
            "INSERT INTO mcp_pending(tool,args,created,status) VALUES(?1,?2,?3,'pending')",
            rusqlite::params![tool, args.to_string(), now()],
        )
        .map_err(|e| e.to_string())?;
        Ok(db.last_insert_rowid())
    }

    pub fn mcp_pending_list(&self) -> Result<Vec<Value>, String> {
        let db = self.db()?;
        let mut st = db
            .prepare("SELECT id,tool,args,created,status,result FROM mcp_pending ORDER BY id DESC LIMIT 200")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| {
                let args: String = r.get(2)?;
                let result: Option<String> = r.get(5)?;
                Ok(serde_json::json!({
                    "id": r.get::<_, i64>(0)?,
                    "tool": r.get::<_, String>(1)?,
                    "args": serde_json::from_str::<Value>(&args).unwrap_or(Value::Null),
                    "created": r.get::<_, i64>(3)?,
                    "status": r.get::<_, String>(4)?,
                    "result": result,
                }))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn mcp_pending_get(&self, id: i64) -> Result<(String, Value, String), String> {
        let db = self.db()?;
        db.query_row(
            "SELECT tool,args,status FROM mcp_pending WHERE id=?1",
            [id],
            |r| {
                let tool: String = r.get(0)?;
                let args: String = r.get(1)?;
                let status: String = r.get(2)?;
                Ok((tool, serde_json::from_str::<Value>(&args).unwrap_or(Value::Null), status))
            },
        )
        .map_err(|e| format!("pending {id} not found: {e}"))
    }

    pub fn mcp_pending_finish(&self, id: i64, status: &str, result: Option<&str>) -> Result<(), String> {
        let db = self.db()?;
        db.execute(
            "UPDATE mcp_pending SET status=?1, result=?2 WHERE id=?3",
            rusqlite::params![status, result, id],
        )
        .map_err(|e| e.to_string())?;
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
                .prepare("SELECT id,name FROM db_meta WHERE deleted_at IS NULL")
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

    pub fn sync_status(&self) -> Result<crate::sync::SyncStatus, String> {
        Ok(crate::sync::status(self.ws()?))
    }
    pub fn sync_init(&self) -> Result<crate::sync::SyncStatus, String> {
        crate::sync::init(self.ws()?)
    }
    pub fn sync_set_remote(&self, url: &str) -> Result<crate::sync::SyncStatus, String> {
        crate::sync::set_remote(self.ws()?, url)
    }
    pub fn sync_commit(&self, message: &str) -> Result<crate::sync::SyncStatus, String> {
        crate::sync::commit(self.ws()?, message)
    }
    pub fn sync_pull(&self) -> Result<crate::sync::SyncStatus, String> {
        crate::sync::pull(self.ws()?)
    }
    pub fn sync_push(&self) -> Result<crate::sync::SyncStatus, String> {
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
        std::fs::write(&md_path, &md_text).map_err(|e| e.to_string())?;
        std::fs::write(md_path.with_extension("json"), serde_json::to_string_pretty(blocks).unwrap())
            .map_err(|e| e.to_string())?;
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
        if let Some(s) = &self.search {
            let _ = s.upsert(id, title, &md::blocks_to_text(&blocks));
        }
        self.page_get(id)
    }

    pub fn page_save(&self, id: i64, blocks: &Value) -> Result<PageRow, String> {
        let row = self.page_get(id)?;
        self.write_page_files(&row.rel_path, blocks)?;
        let db = self.db()?;
        let t = now();
        db.execute("UPDATE page SET mtime=?1 WHERE id=?2", rusqlite::params![t, id])
            .map_err(|e| e.to_string())?;
        if let Some(s) = &self.search {
            let _ = s.upsert(id, &row.title, &md::blocks_to_text(blocks));
        }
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
        if let Some(s) = &self.search {
            let blocks = self.read_sidecar(&row.rel_path).unwrap_or(Value::Array(vec![]));
            let _ = s.upsert(id, title, &md::blocks_to_text(&blocks));
        }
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

    /// Soft delete: moves the page to trash (files stay on disk so it can be restored).
    pub fn page_delete(&self, id: i64) -> Result<(), String> {
        let _row = self.page_get(id)?;
        let db = self.db()?;
        db.execute(
            "UPDATE page SET deleted_at=?1 WHERE id=?2",
            rusqlite::params![now(), id],
        )
        .map_err(|e| e.to_string())?;
        if let Some(s) = &self.search {
            let _ = s.delete(id);
        }
        Ok(())
    }

    /// Permanent delete: removes the row, both files and the search entry.
    pub fn page_purge(&self, id: i64) -> Result<(), String> {
        let row = self.page_get(id)?;
        self.remove_page_files(self.ws()?, &row.rel_path);
        let db = self.db()?;
        db.execute("DELETE FROM page WHERE id=?1", [id]).map_err(|e| e.to_string())?;
        if let Some(s) = &self.search {
            let _ = s.delete(id);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            cfg_path: dir.join("cfg.json"),
            db: None,
            ws: None,
            search: None,
            missing_ws: None,
            load_error: None,
        };
        core.open_workspace(dir.clone()).unwrap();

        let pages = core.page_list().unwrap();
        assert_eq!(pages.len(), 1, "legacy page still listed");
        assert_eq!(pages[0].title, "老页面");
        assert!(pages[0].icon.is_none() && !pages[0].favorite, "new columns defaulted");
        assert_eq!(core.db_list().unwrap().len(), 1, "database domain created on upgrade");
        assert!(core.trash_list().unwrap().is_empty());

        // soft delete + restore round trip on the upgraded schema
        core.page_delete(pages[0].id).unwrap();
        assert!(core.page_list().unwrap().is_empty());
        assert_eq!(core.trash_list().unwrap().len(), 1);
        core.trash_restore("page", pages[0].id).unwrap();
        assert_eq!(core.page_list().unwrap().len(), 1);

        // Windows keeps mmap handles open until the index is dropped
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }
}