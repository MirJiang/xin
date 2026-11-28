//! Human-readable export for the database domain (the only data that does not already
//! live in an open format on disk). Pages are Markdown files; databases are rows in
//! `index.sqlite`, so CSV/JSON is the useful escape hatch.
use crate::db::{Database, Field, Row};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// `dir/<name>.<ext>`, sanitized and de-duplicated (`-2`, `-3`, …). Returns an existing
/// path unchanged? No: callers always want a new file, so an occupied name gets a suffix.
pub fn unique_path(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let mut base: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    base = base.trim().trim_matches('.').to_string();
    if base.is_empty() {
        base = "database".into();
    }
    if base.chars().count() > 80 {
        base = base.chars().take(80).collect();
    }
    let mut path = dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{n}.{ext}"));
        n += 1;
    }
    path
}

/// CSV with a UTF-8 BOM and CRLF: Excel on Windows opens Chinese correctly only this way.
pub fn database_csv(db: &Database, rows: &[Row]) -> String {
    let mut out = String::from("\u{feff}");
    let header = db.fields.iter().map(|f| csv_cell(&f.name)).collect::<Vec<_>>();
    out.push_str(&header.join(","));
    out.push_str("\r\n");
    for row in rows {
        let cells = db
            .fields
            .iter()
            .map(|f| csv_cell(&field_text(f, &row.data)))
            .collect::<Vec<_>>();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// JSON keeps field types (numbers/booleans stay typed) and resolves select option ids
/// to their labels so the file is readable without the app.
pub fn database_json(db: &Database, rows: &[Row]) -> String {
    let fields = db
        .fields
        .iter()
        .map(|f| json!({ "id": f.id, "name": f.name, "type": f.ty }))
        .collect::<Vec<_>>();
    let rows = rows
        .iter()
        .map(|row| {
            let mut obj = Map::new();
            obj.insert("_id".into(), json!(row.id));
            for f in &db.fields {
                obj.insert(f.name.clone(), field_json(f, &row.data));
            }
            Value::Object(obj)
        })
        .collect::<Vec<_>>();
    serde_json::to_string_pretty(&json!({
        "database": { "id": db.id, "name": db.name },
        "fields": fields,
        "rows": rows,
    }))
    .unwrap_or_default()
}

/// Render the export content for `format` (`csv` or `json`).
pub fn render(db: &Database, rows: &[Row], format: &str) -> Result<String, String> {
    match format.to_ascii_lowercase().as_str() {
        "csv" => Ok(database_csv(db, rows)),
        "json" => Ok(database_json(db, rows)),
        _ => Err("导出格式只支持 csv / json".into()),
    }
}

/// Write `<库名>.csv|json` into `dir` (de-duplicated). The native folder picker is the
/// only part not covered here, so the file content/name logic stays unit-testable.
pub fn write_database(
    dir: &Path,
    db: &Database,
    rows: &[Row],
    format: &str,
) -> Result<PathBuf, String> {
    let fmt = format.to_ascii_lowercase();
    let ext = if fmt == "json" { "json" } else { "csv" };
    let path = unique_path(dir, &db.name, ext);
    let content = render(db, rows, &fmt)?;
    std::fs::write(&path, content).map_err(|e| format!("写入失败：{e}"))?;
    Ok(path)
}

fn option_name(field: &Field, id: &str) -> String {
    field
        .config
        .get("options")
        .and_then(|v| v.as_array())
        .and_then(|opts| {
            opts.iter()
                .find(|o| o.get("id").and_then(|v| v.as_str()) == Some(id))
        })
        .and_then(|o| o.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or(id)
        .to_string()
}

fn raw<'a>(field: &Field, data: &'a Value) -> Option<&'a Value> {
    let key = field.id.to_string();
    data.get(key.as_str()).filter(|v| !v.is_null())
}

/// Plain text for CSV / snippets.
fn field_text(field: &Field, data: &Value) -> String {
    let Some(v) = raw(field, data) else {
        return String::new();
    };
    match field.ty.as_str() {
        "select" => v.as_str().map(|id| option_name(field, id)).unwrap_or_default(),
        "multi_select" => {
            let ids = v.as_array().cloned().unwrap_or_default();
            ids.iter()
                .filter_map(|x| x.as_str())
                .map(|id| option_name(field, id))
                .collect::<Vec<_>>()
                .join("；")
        }
        "checkbox" => {
            if v.as_bool().unwrap_or(false) {
                "true".into()
            } else {
                "false".into()
            }
        }
        _ => match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        },
    }
}

/// Typed value for JSON export.
fn field_json(field: &Field, data: &Value) -> Value {
    let Some(v) = raw(field, data) else {
        return Value::Null;
    };
    match field.ty.as_str() {
        "select" => v
            .as_str()
            .map(|id| Value::String(option_name(field, id)))
            .unwrap_or(Value::Null),
        "multi_select" => Value::Array(
            v.as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter_map(|x| x.as_str())
                .map(|id| Value::String(option_name(field, id)))
                .collect(),
        ),
        _ => v.clone(),
    }
}

fn csv_cell(s: &str) -> String {
    let needs_quotes = s.chars().any(|c| matches!(c, ',' | '"' | '\n' | '\r'));
    if needs_quotes {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(id: i64, name: &str, ty: &str, options: Value) -> Field {
        Field {
            id,
            database_id: 1,
            name: name.into(),
            ty: ty.into(),
            config: if options.is_null() { json!({}) } else { json!({ "options": options }) },
            sort: id,
        }
    }

    fn database() -> Database {
        Database {
            id: 1,
            name: "任务".into(),
            created: 0,
            mtime: 0,
            folder_id: None,
            fields: vec![
                field(1, "名称", "text", Value::Null),
                field(2, "状态", "select", json!([
                    { "id": "todo", "name": "待办" },
                    { "id": "done", "name": "完成" }
                ])),
                field(3, "标签", "multi_select", json!([
                    { "id": "a", "name": "前端" },
                    { "id": "b", "name": "紧急" }
                ])),
                field(4, "完成", "checkbox", Value::Null),
                field(5, "估计", "number", Value::Null),
            ],
            views: vec![],
            row_count: 1,
            favorite: false,
        }
    }

    fn row() -> Row {
        Row {
            id: 7,
            database_id: 1,
            data: json!({
                "1": "写报告, 并复查",
                "2": "done",
                "3": ["a", "b"],
                "4": true,
                "5": 3.5
            }),
            sort: 0,
            created: 0,
            mtime: 0,
        }
    }

    #[test]
    fn csv_has_bom_header_and_resolved_options() {
        let out = database_csv(&database(), &[row()]);
        assert!(out.starts_with('\u{feff}'));
        assert!(out.contains("名称,状态,标签,完成,估计\r\n"));
        assert!(out.contains("前端；紧急"), "{out}");
        assert!(out.contains("\"写报告, 并复查\""), "comma must be quoted: {out}");
        assert!(out.contains(",true,3.5\r\n"), "{out}");
    }

    #[test]
    fn csv_escapes_quotes_and_newlines() {
        assert_eq!(csv_cell("a\"b"), "\"a\"\"b\"");
        assert_eq!(csv_cell("a\nb"), "\"a\nb\"");
        assert_eq!(csv_cell("plain"), "plain");
    }

    #[test]
    fn json_resolves_option_names_and_keeps_types() {
        let out = database_json(&database(), &[row()]);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["rows"][0]["状态"], "完成");
        assert_eq!(v["rows"][0]["标签"][1], "紧急");
        assert_eq!(v["rows"][0]["完成"], true);
        assert_eq!(v["rows"][0]["估计"], 3.5);
        assert_eq!(v["fields"][1]["type"], "select");
    }

    #[test]
    fn missing_values_are_empty() {
        let out = database_csv(&database(), &[Row {
            id: 8,
            database_id: 1,
            data: json!({}),
            sort: 0,
            created: 0,
            mtime: 0,
        }]);
        assert!(out.ends_with(",,,,\r\n"), "{out}");
    }

    #[test]
    fn unique_path_sanitizes_and_dedupes() {
        let dir = std::env::temp_dir().join(format!(
            "xin-export-name-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let a = unique_path(&dir, "任务/计划: 2026", "csv");
        assert_eq!(a.file_name().unwrap().to_string_lossy(), "任务_计划_ 2026.csv");
        std::fs::write(&a, "x").unwrap();
        let b = unique_path(&dir, "任务/计划: 2026", "csv");
        assert!(b.to_string_lossy().ends_with("-2.csv"), "{b:?}");
        let c = unique_path(&dir, "..", "json");
        assert_eq!(c.file_name().unwrap().to_string_lossy(), "database.json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_database_creates_a_readable_file() {
        let dir = std::env::temp_dir().join(format!(
            "xin-export-write-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let csv = write_database(&dir, &database(), &[row()], "csv").unwrap();
        let bytes = std::fs::read(&csv).unwrap();
        assert_eq!(&bytes[..3], &[0xef, 0xbb, 0xbf], "UTF-8 BOM for Excel");
        let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
        assert!(text.contains("前端；紧急"), "{text}");

        let json_path = write_database(&dir, &database(), &[row()], "json").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(json_path).unwrap()).unwrap();
        assert_eq!(v["rows"][0]["状态"], "完成");

        assert!(write_database(&dir, &database(), &[row()], "xml").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
