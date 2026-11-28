//! Database domain (spec §5 P2): database / field / row / view.
//! Storage: SQLite tables db_meta / db_field / db_row / db_view inside <ws>/.app/index.sqlite.
//! Row values are JSON objects keyed by field id: {"12": "文本", "13": ["opt-1"]}.
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Database {
    pub id: i64,
    pub name: String,
    pub created: i64,
    pub mtime: i64,
    /// 数据库所在的文件夹（与页面树共用 folder 表）；None = 工作区根目录
    #[serde(default)]
    pub folder_id: Option<i64>,
    #[serde(default)]
    pub fields: Vec<Field>,
    #[serde(default)]
    pub views: Vec<View>,
    #[serde(default)]
    pub row_count: i64,
    #[serde(default)]
    pub favorite: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Field {
    pub id: i64,
    pub database_id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub config: Value,
    pub sort: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct View {
    pub id: i64,
    pub database_id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub config: Value,
    pub sort: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Row {
    pub id: i64,
    pub database_id: i64,
    pub data: Value,
    pub sort: i64,
    pub created: i64,
    pub mtime: i64,
}

pub const FIELD_TYPES: [&str; 7] = ["text", "number", "select", "multi_select", "date", "checkbox", "url"];

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn ensure_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS db_meta(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           name TEXT NOT NULL,
           created INTEGER NOT NULL,
           mtime INTEGER NOT NULL,
           favorite INTEGER NOT NULL DEFAULT 0,
           deleted_at INTEGER,
           folder_id INTEGER);
         CREATE TABLE IF NOT EXISTS db_field(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           database_id INTEGER NOT NULL,
           name TEXT NOT NULL,
           type TEXT NOT NULL,
           config TEXT NOT NULL DEFAULT '{}',
           sort INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS db_row(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           database_id INTEGER NOT NULL,
           data TEXT NOT NULL DEFAULT '{}',
           sort INTEGER NOT NULL DEFAULT 0,
           created INTEGER NOT NULL,
           mtime INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS db_view(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           database_id INTEGER NOT NULL,
           name TEXT NOT NULL,
           type TEXT NOT NULL,
           config TEXT NOT NULL DEFAULT '{}',
           sort INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS idx_field_db ON db_field(database_id);
         CREATE INDEX IF NOT EXISTS idx_row_db ON db_row(database_id);
         CREATE INDEX IF NOT EXISTS idx_view_db ON db_view(database_id);",
    )
    .map_err(|e| e.to_string())?;
    // migrations for workspaces created by earlier builds
    for (col, ty) in [
        ("favorite", "INTEGER NOT NULL DEFAULT 0"),
        ("deleted_at", "INTEGER"),
        ("folder_id", "INTEGER"),
    ] {
        let exists: i64 = db
            .query_row(
                &format!("SELECT COUNT(1) FROM pragma_table_info('db_meta') WHERE name='{col}'"),
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            db.execute(&format!("ALTER TABLE db_meta ADD COLUMN {col} {ty}"), [])
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn opt_status_options() -> Value {
    json!({ "options": [
        { "id": "todo", "name": "待办", "color": "#94a3b8" },
        { "id": "doing", "name": "进行中", "color": "#4f46e5" },
        { "id": "done", "name": "已完成", "color": "#16a34a" }
    ]})
}

fn opt_priority_options() -> Value {
    json!({ "options": [
        { "id": "p0", "name": "高", "color": "#dc2626" },
        { "id": "p1", "name": "中", "color": "#f59e0b" },
        { "id": "p2", "name": "低", "color": "#64748b" }
    ]})
}

pub fn list_databases(db: &Connection) -> Result<Vec<Database>, String> {
    let mut st = db
        .prepare("SELECT id,name,created,mtime,folder_id FROM db_meta ORDER BY id")
        .map_err(|e| e.to_string())?;
    let metas: Vec<(i64, String, i64, i64, Option<i64>)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (id, name, created, mtime, folder_id) in metas {
        out.push(Database {
            id,
            name,
            created,
            mtime,
            folder_id,
            fields: list_fields(db, id)?,
            views: list_views(db, id)?,
            row_count: row_count(db, id)?,
            favorite: is_favorite(db, id)?,
        });
    }
    Ok(out)
}

pub fn get_database(db: &Connection, id: i64) -> Result<Database, String> {
    let (name, created, mtime, folder_id) = db
        .query_row(
            "SELECT name,created,mtime,folder_id FROM db_meta WHERE id=?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .map_err(|e| format!("database {id} not found: {e}"))?;
    Ok(Database {
        id,
        name,
        created,
        mtime,
        folder_id,
        fields: list_fields(db, id)?,
        views: list_views(db, id)?,
        row_count: row_count(db, id)?,
        favorite: is_favorite(db, id)?,
    })
}

fn is_favorite(db: &Connection, id: i64) -> Result<bool, String> {
    let v: i64 = db
        .query_row("SELECT COALESCE(favorite,0) FROM db_meta WHERE id=?1", [id], |r| r.get(0))
        .unwrap_or(0);
    Ok(v != 0)
}

fn touch(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("UPDATE db_meta SET mtime=?1 WHERE id=?2", params![now(), id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Creates a database with the given fields; if `fields` is empty uses the default task schema.
/// `folder_id` places it in the page tree (None = workspace root).
pub fn create_database(
    db: &Connection,
    name: &str,
    fields: Option<Vec<(String, String, Value)>>,
    folder_id: Option<i64>,
) -> Result<Database, String> {
    let t = now();
    db.execute(
        "INSERT INTO db_meta(name,created,mtime,folder_id) VALUES(?1,?2,?2,?3)",
        params![name, t, folder_id],
    )
    .map_err(|e| e.to_string())?;
    let id = db.last_insert_rowid();
    let field_defs = fields.unwrap_or_else(|| {
        vec![
            ("名称".to_string(), "text".to_string(), json!({})),
            ("状态".to_string(), "select".to_string(), opt_status_options()),
            ("负责人".to_string(), "text".to_string(), json!({})),
            ("优先级".to_string(), "select".to_string(), opt_priority_options()),
            ("截止日期".to_string(), "date".to_string(), json!({})),
            ("已完成".to_string(), "checkbox".to_string(), json!({})),
        ]
    });
    for (i, (fname, ftype, cfg)) in field_defs.iter().enumerate() {
        db.execute(
            "INSERT INTO db_field(database_id,name,type,config,sort) VALUES(?1,?2,?3,?4,?5)",
            params![id, fname, ftype, cfg.to_string(), i as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    let status_field = list_fields(db, id)?
        .into_iter()
        .find(|f| f.ty == "select")
        .map(|f| f.id)
        .unwrap_or(0);
    let date_field = list_fields(db, id)?
        .into_iter()
        .find(|f| f.ty == "date")
        .map(|f| f.id)
        .unwrap_or(0);
    db.execute(
        "INSERT INTO db_view(database_id,name,type,config,sort) VALUES(?1,'表格','grid','{}',0)",
        params![id],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO db_view(database_id,name,type,config,sort) VALUES(?1,'看板','board',?2,1)",
        params![id, json!({ "groupBy": status_field }).to_string()],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO db_view(database_id,name,type,config,sort) VALUES(?1,'日历','calendar',?2,2)",
        params![id, json!({ "dateField": date_field }).to_string()],
    )
    .map_err(|e| e.to_string())?;
    get_database(db, id)
}

/// Converts a field to another type, coercing the stored values.
/// Lossy conversions are explicit: unparsable values become empty instead of keeping junk.
pub fn convert_field(db: &Connection, id: i64, new_type: &str) -> Result<Field, String> {
    if !FIELD_TYPES.contains(&new_type) {
        return Err(format!("unsupported field type: {new_type}"));
    }
    let field = db
        .query_row(
            "SELECT id,database_id,name,type,config,sort FROM db_field WHERE id=?1",
            [id],
            |r| row_to_field(r),
        )
        .map_err(|e| e.to_string())?;
    if field.ty == new_type {
        return Ok(field);
    }
    let key = id.to_string();
    let options: Vec<String> = field
        .config
        .get("options")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|o| o.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let mut rows = list_rows(db, field.database_id)?;
    for row in rows.iter_mut() {
        let Some(cur) = row.data.get(&key).cloned() else { continue };
        let text = match &cur {
            Value::String(s) => s.clone(),
            Value::Array(a) => a
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(","),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        let next: Value = match new_type {
            "text" | "url" => {
                if text.is_empty() {
                    Value::Null
                } else {
                    Value::String(text)
                }
            }
            "number" => match text.trim().parse::<f64>() {
                Ok(n) => serde_json::json!(n),
                Err(_) => Value::Null,
            },
            "checkbox" => Value::Bool(matches!(text.to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "done" | "已完成")),
            "date" => {
                let d = text.get(..10).unwrap_or("");
                if d.len() == 10 && d.chars().nth(4) == Some('-') {
                    Value::String(d.to_string())
                } else {
                    Value::Null
                }
            }
            "select" => {
                if options.contains(&text) {
                    Value::String(text)
                } else {
                    Value::Null
                }
            }
            "multi_select" => {
                let parts: Vec<Value> = text
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| options.contains(s))
                    .map(Value::String)
                    .collect();
                Value::Array(parts)
            }
            _ => Value::Null,
        };
        if next.is_null() {
            row.data.as_object_mut().map(|m| m.remove(&key));
        } else {
            row.data.as_object_mut().map(|m| m.insert(key.clone(), next));
        }
    }
    for row in rows {
        db.execute(
            "UPDATE db_row SET data=?1 WHERE id=?2",
            params![row.data.to_string(), row.id],
        )
        .map_err(|e| e.to_string())?;
    }
    db.execute(
        "UPDATE db_field SET type=?1 WHERE id=?2",
        params![new_type, id],
    )
    .map_err(|e| e.to_string())?;
    db.query_row(
        "SELECT id,database_id,name,type,config,sort FROM db_field WHERE id=?1",
        [id],
        |r| row_to_field(r),
    )
    .map_err(|e| e.to_string())
}

/// Bulk delete rows by id.
pub fn delete_rows(db: &Connection, ids: &[i64]) -> Result<(), String> {
    for id in ids {
        db.execute("DELETE FROM db_row WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Bulk merge the same patch into many rows (e.g. set 状态 for the selection).
pub fn patch_rows(db: &Connection, ids: &[i64], patch: &Value) -> Result<(), String> {
    for id in ids {
        patch_row(db, *id, patch.clone())?;
    }
    Ok(())
}
pub fn create_view(db: &Connection, database_id: i64, name: &str, ty: &str) -> Result<View, String> {
    let fields = list_fields(db, database_id)?;
    let cfg = match ty {
        "grid" => json!({}),
        "board" => {
            let f = fields
                .iter()
                .find(|f| f.ty == "select")
                .ok_or("board view needs a select field")?;
            json!({ "groupBy": f.id })
        }
        "calendar" => {
            let f = fields
                .iter()
                .find(|f| f.ty == "date")
                .ok_or("calendar view needs a date field")?;
            json!({ "dateField": f.id })
        }
        _ => return Err(format!("unsupported view type: {ty}")),
    };
    let next: i64 = db
        .query_row(
            "SELECT COALESCE(MAX(sort)+1,0) FROM db_view WHERE database_id=?1",
            [database_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO db_view(database_id,name,type,config,sort) VALUES(?1,?2,?3,?4,?5)",
        params![database_id, name, ty, cfg.to_string(), next],
    )
    .map_err(|e| e.to_string())?;
    let id = db.last_insert_rowid();
    db.query_row(
        "SELECT id,database_id,name,type,config,sort FROM db_view WHERE id=?1",
        [id],
        |r| row_to_view(r),
    )
    .map_err(|e| e.to_string())
}

/// Adds a calendar view to databases created before P3 (idempotent).
pub fn ensure_calendar_view(db: &Connection, database_id: i64) -> Result<(), String> {
    let n: i64 = db
        .query_row(
            "SELECT COUNT(1) FROM db_view WHERE database_id=?1 AND type='calendar'",
            [database_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if n == 0 && list_fields(db, database_id)?.iter().any(|f| f.ty == "date") {
        create_view(db, database_id, "日历", "calendar")?;
    }
    Ok(())
}

pub fn rename_database(db: &Connection, id: i64, name: &str) -> Result<Database, String> {
    db.execute("UPDATE db_meta SET name=?1, mtime=?2 WHERE id=?3", params![name, now(), id])
        .map_err(|e| e.to_string())?;
    get_database(db, id)
}

pub fn delete_database(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM db_row WHERE database_id=?1", [id]).map_err(|e| e.to_string())?;
    db.execute("DELETE FROM db_field WHERE database_id=?1", [id]).map_err(|e| e.to_string())?;
    db.execute("DELETE FROM db_view WHERE database_id=?1", [id]).map_err(|e| e.to_string())?;
    db.execute("DELETE FROM db_meta WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_favorite(db: &Connection, id: i64, favorite: bool) -> Result<(), String> {
    db.execute(
        "UPDATE db_meta SET favorite=?1 WHERE id=?2",
        params![if favorite { 1 } else { 0 }, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// ---------- fields ----------

fn row_to_field(r: &rusqlite::Row) -> rusqlite::Result<Field> {
    let cfg: String = r.get(4)?;
    Ok(Field {
        id: r.get(0)?,
        database_id: r.get(1)?,
        name: r.get(2)?,
        ty: r.get(3)?,
        config: serde_json::from_str(&cfg).unwrap_or(json!({})),
        sort: r.get(5)?,
    })
}

pub fn list_fields(db: &Connection, database_id: i64) -> Result<Vec<Field>, String> {
    let mut st = db
        .prepare("SELECT id,database_id,name,type,config,sort FROM db_field WHERE database_id=?1 ORDER BY sort,id")
        .map_err(|e| e.to_string())?;
    let rows = st.query_map([database_id], |r| row_to_field(r)).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn create_field(db: &Connection, database_id: i64, name: &str, ty: &str, config: Option<Value>) -> Result<Field, String> {
    if !FIELD_TYPES.contains(&ty) {
        return Err(format!("unsupported field type: {ty} (allowed: {})", FIELD_TYPES.join(",")));
    }
    let next: i64 = db
        .query_row("SELECT COALESCE(MAX(sort)+1,0) FROM db_field WHERE database_id=?1", [database_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO db_field(database_id,name,type,config,sort) VALUES(?1,?2,?3,?4,?5)",
        params![database_id, name, ty, config.unwrap_or(json!({})).to_string(), next],
    )
    .map_err(|e| e.to_string())?;
    let id = db.last_insert_rowid();
    touch(db, database_id)?;
    db.query_row(
        "SELECT id,database_id,name,type,config,sort FROM db_field WHERE id=?1",
        [id],
        |r| row_to_field(r),
    )
    .map_err(|e| e.to_string())
}

pub fn update_field(db: &Connection, id: i64, name: Option<&str>, config: Option<Value>) -> Result<Field, String> {
    if let Some(n) = name {
        db.execute("UPDATE db_field SET name=?1 WHERE id=?2", params![n, id]).map_err(|e| e.to_string())?;
    }
    if let Some(c) = config {
        db.execute("UPDATE db_field SET config=?1 WHERE id=?2", params![c.to_string(), id])
            .map_err(|e| e.to_string())?;
    }
    db.query_row(
        "SELECT id,database_id,name,type,config,sort FROM db_field WHERE id=?1",
        [id],
        |r| row_to_field(r),
    )
    .map_err(|e| e.to_string())
}

pub fn delete_field(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM db_field WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Moves a field one slot left/right within its database (persisted through `sort`).
pub fn move_field(db: &Connection, id: i64, delta: i64) -> Result<Vec<Field>, String> {
    let (db_id, cur): (i64, i64) = db
        .query_row("SELECT database_id, sort FROM db_field WHERE id=?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|e| e.to_string())?;
    let mut fields = list_fields(db, db_id)?;
    let pos = fields.iter().position(|f| f.id == id).ok_or("field not found")?;
    let target = pos as i64 + delta;
    if target < 0 || target as usize >= fields.len() {
        return Ok(fields);
    }
    fields.swap(pos, target as usize);
    for (i, f) in fields.iter().enumerate() {
        db.execute(
            "UPDATE db_field SET sort=?1 WHERE id=?2",
            params![i as i64, f.id],
        )
        .map_err(|e| e.to_string())?;
    }
    let _ = cur;
    list_fields(db, db_id)
}

// ---------- views ----------

fn row_to_view(r: &rusqlite::Row) -> rusqlite::Result<View> {
    let cfg: String = r.get(4)?;
    Ok(View {
        id: r.get(0)?,
        database_id: r.get(1)?,
        name: r.get(2)?,
        ty: r.get(3)?,
        config: serde_json::from_str(&cfg).unwrap_or(json!({})),
        sort: r.get(5)?,
    })
}

pub fn list_views(db: &Connection, database_id: i64) -> Result<Vec<View>, String> {
    let mut st = db
        .prepare("SELECT id,database_id,name,type,config,sort FROM db_view WHERE database_id=?1 ORDER BY sort,id")
        .map_err(|e| e.to_string())?;
    let rows = st.query_map([database_id], |r| row_to_view(r)).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn update_view(db: &Connection, id: i64, name: Option<&str>, config: Option<Value>) -> Result<View, String> {    if let Some(n) = name {
        db.execute("UPDATE db_view SET name=?1 WHERE id=?2", params![n, id]).map_err(|e| e.to_string())?;
    }
    if let Some(c) = config {
        db.execute("UPDATE db_view SET config=?1 WHERE id=?2", params![c.to_string(), id])
            .map_err(|e| e.to_string())?;
    }
    db.query_row(
        "SELECT id,database_id,name,type,config,sort FROM db_view WHERE id=?1",
        [id],
        |r| row_to_view(r),
    )
    .map_err(|e| e.to_string())
}

// ---------- rows ----------

fn row_to_row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let data: String = r.get(2)?;
    Ok(Row {
        id: r.get(0)?,
        database_id: r.get(1)?,
        data: serde_json::from_str(&data).unwrap_or(json!({})),
        sort: r.get(3)?,
        created: r.get(4)?,
        mtime: r.get(5)?,
    })
}

fn row_count(db: &Connection, database_id: i64) -> Result<i64, String> {
    db.query_row("SELECT COUNT(1) FROM db_row WHERE database_id=?1", [database_id], |r| r.get(0))
        .map_err(|e| e.to_string())
}

pub fn list_rows(db: &Connection, database_id: i64) -> Result<Vec<Row>, String> {
    let mut st = db
        .prepare("SELECT id,database_id,data,sort,created,mtime FROM db_row WHERE database_id=?1 ORDER BY sort,id")
        .map_err(|e| e.to_string())?;
    let rows = st.query_map([database_id], |r| row_to_row(r)).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn create_row(db: &Connection, database_id: i64, data: Option<Value>) -> Result<Row, String> {
    let t = now();
    let next: i64 = db
        .query_row("SELECT COALESCE(MAX(sort)+1,0) FROM db_row WHERE database_id=?1", [database_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let payload = data.unwrap_or(json!({}));
    db.execute(
        "INSERT INTO db_row(database_id,data,sort,created,mtime) VALUES(?1,?2,?3,?4,?4)",
        params![database_id, payload.to_string(), next, t],
    )
    .map_err(|e| e.to_string())?;
    let id = db.last_insert_rowid();
    touch(db, database_id)?;
    db.query_row(
        "SELECT id,database_id,data,sort,created,mtime FROM db_row WHERE id=?1",
        [id],
        |r| row_to_row(r),
    )
    .map_err(|e| e.to_string())
}

/// Full-row replace (UI grid cell edit sends the merged data object).
pub fn update_row(db: &Connection, id: i64, data: Value) -> Result<Row, String> {
    db.execute(
        "UPDATE db_row SET data=?1, mtime=?2 WHERE id=?3",
        params![data.to_string(), now(), id],
    )
    .map_err(|e| e.to_string())?;
    db.query_row(
        "SELECT id,database_id,data,sort,created,mtime FROM db_row WHERE id=?1",
        [id],
        |r| row_to_row(r),
    )
    .map_err(|e| e.to_string())
}

/// Merge patch into existing data (MCP update_task / partial cell edits).
pub fn patch_row(db: &Connection, id: i64, patch: Value) -> Result<Row, String> {
    let cur: String = db
        .query_row("SELECT data FROM db_row WHERE id=?1", [id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let mut base: Value = serde_json::from_str(&cur).unwrap_or(json!({}));
    if let (Value::Object(b), Value::Object(p)) = (&mut base, &patch) {
        for (k, v) in p {
            b.insert(k.clone(), v.clone());
        }
    }
    update_row(db, id, base)
}

pub fn move_row(db: &Connection, id: i64, sort: i64) -> Result<Row, String> {
    db.execute("UPDATE db_row SET sort=?1, mtime=?2 WHERE id=?3", params![sort, now(), id])
        .map_err(|e| e.to_string())?;
    db.query_row(
        "SELECT id,database_id,data,sort,created,mtime FROM db_row WHERE id=?1",
        [id],
        |r| row_to_row(r),
    )
    .map_err(|e| e.to_string())
}

/// Rewrites row order from an explicit id list (drag & drop in grid/board).
pub fn reorder_rows(db: &Connection, database_id: i64, ids: &[i64]) -> Result<Vec<Row>, String> {
    for (i, id) in ids.iter().enumerate() {
        db.execute(
            "UPDATE db_row SET sort=?1 WHERE id=?2 AND database_id=?3",
            params![i as i64, id, database_id],
        )
        .map_err(|e| e.to_string())?;
    }
    list_rows(db, database_id)
}

pub fn delete_row(db: &Connection, id: i64) -> Result<(), String> {
    db.execute("DELETE FROM db_row WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Removes a view (never the last one, so a database always stays openable).
pub fn delete_view(db: &Connection, id: i64) -> Result<(), String> {
    let db_id: i64 = db
        .query_row("SELECT database_id FROM db_view WHERE id=?1", [id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let n: i64 = db
        .query_row("SELECT COUNT(1) FROM db_view WHERE database_id=?1", [db_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if n <= 1 {
        return Err("至少保留一个视图".into());
    }
    db.execute("DELETE FROM db_view WHERE id=?1", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Ensure a default "任务" database exists (called on workspace open).
pub fn ensure_default_task_db(db: &Connection) -> Result<(), String> {
    ensure_schema(db)?;
    let n: i64 = db.query_row("SELECT COUNT(1) FROM db_meta", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if n == 0 {
        create_database(db, "任务", None, None)?;
    }
    // older workspaces: make sure every database has a calendar view when it has a date field
    let ids: Vec<i64> = {
        let mut st = db.prepare("SELECT id FROM db_meta").map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<i64>, _>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    for id in ids {
        ensure_calendar_view(db, id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        ensure_default_task_db(&c).unwrap();
        c
    }

    #[test]
    fn default_schema_and_fields() {
        let c = mem();
        let dbs = list_databases(&c).unwrap();
        assert_eq!(dbs.len(), 1);
        assert_eq!(dbs[0].name, "任务");
        let names: Vec<_> = dbs[0].fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["名称", "状态", "负责人", "优先级", "截止日期", "已完成"]);
        assert_eq!(dbs[0].views.len(), 3, "grid + board + calendar views");
        let status = dbs[0].fields.iter().find(|f| f.name == "状态").unwrap();
        let opts = status.config["options"].as_array().unwrap();
        assert_eq!(opts.len(), 3);
        let board = dbs[0].views.iter().find(|v| v.ty == "board").unwrap();
        assert_eq!(board.config["groupBy"].as_i64().unwrap(), status.id, "board groups by 状态");
    }

    #[test]
    fn row_crud_and_patch() {
        let c = mem();
        let db_id = list_databases(&c).unwrap()[0].id;
        let fields = list_fields(&c, db_id).unwrap();
        let name_f = &fields[0];
        let status_f = fields.iter().find(|f| f.name == "状态").unwrap();

        let r = create_row(&c, db_id, Some(json!({ name_f.id.to_string(): "写报告" }))).unwrap();
        assert_eq!(r.data[&name_f.id.to_string()], "写报告");

        // partial patch keeps other fields
        let p = patch_row(&c, r.id, json!({ status_f.id.to_string(): "doing" })).unwrap();
        assert_eq!(p.data[&status_f.id.to_string()], "doing");
        assert_eq!(p.data[&name_f.id.to_string()], "写报告", "patch must not drop fields");

        let full = update_row(&c, r.id, json!({ name_f.id.to_string(): "改名" })).unwrap();
        assert_eq!(full.data.as_object().unwrap().len(), 1, "full replace drops status");

        assert_eq!(list_rows(&c, db_id).unwrap().len(), 1);
        delete_row(&c, r.id).unwrap();
        assert_eq!(list_rows(&c, db_id).unwrap().len(), 0);
    }

    #[test]
    fn field_types_and_delete_cascade() {
        let c = mem();
        let db_id = list_databases(&c).unwrap()[0].id;
        let f = create_field(&c, db_id, "标签", "multi_select", Some(json!({"options":[{"id":"a","name":"前端"}]}))).unwrap();
        assert_eq!(f.ty, "multi_select");
        assert!(create_field(&c, db_id, "坏字段", "unknown_type", None).is_err(), "invalid type rejected");
        delete_field(&c, f.id).unwrap();
        assert!(list_fields(&c, db_id).unwrap().iter().all(|x| x.id != f.id));

        let extra = create_database(&c, "书籍", None, None).unwrap();
        assert_eq!(list_databases(&c).unwrap().len(), 2);
        delete_database(&c, extra.id).unwrap();
        assert_eq!(list_databases(&c).unwrap().len(), 1);
        assert_eq!(list_views(&c, extra.id).unwrap().len(), 0, "views cascade-deleted");
        assert_eq!(list_fields(&c, extra.id).unwrap().len(), 0, "fields cascade-deleted");
    }

    #[test]
    fn calendar_view_defaults_and_creation() {
        let c = mem();
        let dbs = list_databases(&c).unwrap();
        let db = &dbs[0];
        let cal = db.views.iter().find(|v| v.ty == "calendar").expect("default calendar view");
        let date_field = db.fields.iter().find(|f| f.ty == "date").unwrap();
        assert_eq!(cal.config["dateField"].as_i64().unwrap(), date_field.id, "calendar uses 截止日期");
        assert_eq!(db.views.len(), 3, "grid + board + calendar");

        // idempotent: ensuring again does not duplicate
        ensure_calendar_view(&c, db.id).unwrap();
        assert_eq!(list_views(&c, db.id).unwrap().len(), 3);

        // a database without a date field cannot get a calendar view
        let no_date = create_database(
            &c,
            "无日期",
            Some(vec![("名称".into(), "text".into(), json!({}))]),
            None,
        )
        .unwrap();
        assert!(create_view(&c, no_date.id, "日历", "calendar").is_err(), "calendar needs a date field");
        assert!(create_view(&c, no_date.id, "看板", "board").is_err(), "board needs a select field");
        let grid = create_view(&c, no_date.id, "表格 2", "grid").unwrap();
        assert_eq!(grid.ty, "grid");
    }

    #[test]
    fn field_and_row_reorder_persist() {
        let c = mem();
        let db_id = list_databases(&c).unwrap()[0].id;
        let before: Vec<String> = list_fields(&c, db_id).unwrap().iter().map(|f| f.name.clone()).collect();
        assert_eq!(before[0], "名称");

        // move 状态 (index 1) left → becomes first, order persisted through `sort`
        let status = list_fields(&c, db_id).unwrap()[1].clone();
        move_field(&c, status.id, -1).unwrap();
        let after: Vec<String> = list_fields(&c, db_id).unwrap().iter().map(|f| f.name.clone()).collect();
        assert_eq!(after[0], "状态");
        assert_eq!(after[1], "名称");
        let sorts: Vec<i64> = list_fields(&c, db_id).unwrap().iter().map(|f| f.sort).collect();
        assert_eq!(sorts, (0..sorts.len() as i64).collect::<Vec<_>>(), "sort renumbered 0..n");

        // out-of-range move is a no-op, not an error
        move_field(&c, status.id, -1).unwrap();
        assert_eq!(list_fields(&c, db_id).unwrap()[0].name, "状态");

        // row order follows the explicit id list
        let a = create_row(&c, db_id, Some(json!({"1": "甲"}))).unwrap();
        let b = create_row(&c, db_id, Some(json!({"1": "乙"}))).unwrap();
        let rows = reorder_rows(&c, db_id, &[b.id, a.id]).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, b.id, "乙 first after reorder");
        assert_eq!(rows[0].sort, 0);
        assert_eq!(rows[1].id, a.id);
        assert_eq!(rows[1].sort, 1);
    }

    #[test]
    fn convert_and_bulk_ops() {
        let c = mem();
        let db_id = list_databases(&c).unwrap()[0].id;
        let fields = list_fields(&c, db_id).unwrap();
        let name_f = fields.iter().find(|f| f.name == "名称").unwrap().clone();
        let status_f = fields.iter().find(|f| f.name == "状态").unwrap().clone();

        // text -> number keeps numbers, drops junk
        let ok = create_row(&c, db_id, Some(json!({ name_f.id.to_string(): "42" }))).unwrap();
        let bad = create_row(&c, db_id, Some(json!({ name_f.id.to_string(): "四十二" }))).unwrap();
        let converted = convert_field(&c, name_f.id, "number").unwrap();
        assert_eq!(converted.ty, "number");
        let rows = list_rows(&c, db_id).unwrap();
        let ok_row = rows.iter().find(|r| r.id == ok.id).unwrap();
        let bad_row = rows.iter().find(|r| r.id == bad.id).unwrap();
        assert_eq!(ok_row.data[&name_f.id.to_string()], 42.0, "numeric text converts");
        assert!(bad_row.data.get(&name_f.id.to_string()).is_none(), "non-numeric becomes empty");

        // number -> text round trip
        convert_field(&c, name_f.id, "text").unwrap();
        let rows = list_rows(&c, db_id).unwrap();
        assert_eq!(rows.iter().find(|r| r.id == ok.id).unwrap().data[&name_f.id.to_string()], "42.0");

        // text -> select keeps only known option ids
        let s = create_row(&c, db_id, None).unwrap();
        patch_row(&c, s.id, json!({ status_f.id.to_string(): "todo" })).unwrap();
        convert_field(&c, status_f.id, "text").unwrap();
        convert_field(&c, status_f.id, "select").unwrap();
        let rows = list_rows(&c, db_id).unwrap();
        let s_row = rows.iter().find(|r| r.id == s.id).unwrap();
        let mut want = json!({});
        want[&status_f.id.to_string()] = json!("todo");
        assert_eq!(s_row.data, want, "select conversion keeps valid option ids");

        // bulk patch + bulk delete
        patch_rows(&c, &[ok.id, bad.id], &json!({ status_f.id.to_string(): "done" })).unwrap();
        let rows = list_rows(&c, db_id).unwrap();
        assert!(rows
            .iter()
            .filter(|r| r.id == ok.id || r.id == bad.id)
            .all(|r| r.data[&status_f.id.to_string()] == "done"));
        delete_rows(&c, &[ok.id, bad.id]).unwrap();
        let left = list_rows(&c, db_id).unwrap();
        assert!(left.iter().all(|r| r.id != ok.id && r.id != bad.id));
    }
}
