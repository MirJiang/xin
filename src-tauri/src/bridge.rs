//! Dev/web bridge: `xin.exe --bridge [port]` serves the same core over HTTP so the
//! frontend can run in a plain browser (CDP-testable) without Tauri IPC.
//! POST /cmd/<name> {args} -> {ok, value|error}; GET /events -> SSE (ai-delta/ai-done).
use crate::ai::{self, Msg};
use crate::core::Core;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

type Bus = Arc<Mutex<Vec<std::sync::mpsc::Sender<String>>>>;

fn broadcast(bus: &Bus, event: &str, payload: Value) {
    let msg = json!({ "event": event, "payload": payload }).to_string();
    let mut subs = bus.lock().unwrap();
    subs.retain(|tx| tx.send(msg.clone()).is_ok());
}

fn g<'a>(args: &'a Value, key: &str) -> Option<&'a Value> {
    args.get(key).filter(|v| !v.is_null())
}
fn gi(args: &Value, key: &str) -> Option<i64> {
    g(args, key).and_then(|v| v.as_i64())
}
fn gs<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    g(args, key).and_then(|v| v.as_str())
}

fn dispatch(
    core: &Arc<Mutex<Core>>,
    rt: &tokio::runtime::Runtime,
    bus: &Bus,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let mut c = core.lock().map_err(|e| e.to_string())?;
    match name {
        "workspace_get" => Ok(json!({
            "path": c.cfg.workspace,
            "default": crate::core::default_workspace().to_string_lossy(),
            "missing": c.missing_ws
        })),
        "workspace_open" | "workspace_create" => {
            let p = gs(args, "path").ok_or("path required")?;
            c.open_workspace(std::path::PathBuf::from(p))?;
            Ok(json!({ "path": c.cfg.workspace }))
        }
        "folder_list" => Ok(json!(c.folder_list()?)),
        "folder_create" => Ok(json!(c.folder_create(gi(args, "parentId"), gs(args, "name").ok_or("name required")?)?)),
        "folder_rename" => { c.folder_rename(gi(args, "id").ok_or("id required")?, gs(args, "name").ok_or("name required")?)?; Ok(Value::Null) }
        "folder_move" => { c.folder_move(gi(args, "id").ok_or("id required")?, gi(args, "parentId"))?; Ok(Value::Null) }
        "folder_delete" => { c.folder_delete(gi(args, "id").ok_or("id required")?)?; Ok(Value::Null) }
        "page_list" => Ok(json!(c.page_list()?)),
        "page_create" => Ok(json!(c.page_create(gi(args, "folderId"), gs(args, "title").ok_or("title required")?, g(args, "blocks").cloned())?)),
        "page_rename" => Ok(json!(c.page_rename(gi(args, "id").ok_or("id required")?, gs(args, "title").ok_or("title required")?)?)),
        "page_move" => Ok(json!(c.page_move(gi(args, "id").ok_or("id required")?, gi(args, "folderId"))?)),
        "page_delete" => { c.page_delete(gi(args, "id").ok_or("id required")?)?; Ok(Value::Null) }
        "page_purge" => { c.page_purge(gi(args, "id").ok_or("id required")?)?; Ok(Value::Null) }
        "page_set_icon" => Ok(json!(c.page_set_icon(
            gi(args, "id").ok_or("id required")?,
            gs(args, "icon")
        )?)),
        "page_set_cover" => Ok(json!(c.page_set_cover(
            gi(args, "id").ok_or("id required")?,
            gs(args, "cover")
        )?)),
        "comments_list" => Ok(json!(c.comments_list(gi(args, "pageId").ok_or("pageId required")?)?)),
        "comment_add" => Ok(json!(c.comment_add(
            gi(args, "pageId").ok_or("pageId required")?,
            gs(args, "content").ok_or("content required")?
        )?)),
        "comment_resolve" => {
            c.comment_resolve(
                gi(args, "id").ok_or("id required")?,
                g(args, "resolved").and_then(|v| v.as_bool()).unwrap_or(true),
            )?;
            Ok(Value::Null)
        }
        "comment_delete" => {
            c.comment_delete(gi(args, "id").ok_or("id required")?)?;
            Ok(Value::Null)
        }
        "page_set_favorite" => Ok(json!(c.page_set_favorite(
            gi(args, "id").ok_or("id required")?,
            g(args, "favorite").and_then(|v| v.as_bool()).unwrap_or(false)
        )?)),
        "db_set_favorite" => {
            c.db_set_favorite(
                gi(args, "id").ok_or("id required")?,
                g(args, "favorite").and_then(|v| v.as_bool()).unwrap_or(false),
            )?;
            Ok(Value::Null)
        }
        "trash_list" => Ok(json!(c.trash_list()?)),
        "trash_restore" => {
            c.trash_restore(gs(args, "kind").ok_or("kind required")?, gi(args, "id").ok_or("id required")?)?;
            Ok(Value::Null)
        }
        "trash_purge" => {
            c.trash_purge(gs(args, "kind").ok_or("kind required")?, gi(args, "id").ok_or("id required")?)?;
            Ok(Value::Null)
        }
        "favorites_list" => Ok(json!(c.favorites()?)),
        "view_create" => Ok(json!(c.view_create(
            gi(args, "dbId").ok_or("dbId required")?,
            gs(args, "name").ok_or("name required")?,
            gs(args, "ty").ok_or("ty required")?
        )?)),
        "view_delete" => {
            c.view_delete(gi(args, "id").ok_or("id required")?)?;
            Ok(Value::Null)
        }
        "mcp_pending_list" => Ok(json!(c.mcp_pending_list()?)),
        "attach_save" => Ok(json!(c.attach_save(
            gs(args, "filename").unwrap_or("file"),
            gs(args, "data").ok_or("data required")?
        )?)),
        "attach_path" => Ok(json!(c.attach_path(gs(args, "rel").ok_or("rel required")?)?)),
        "due_tasks" => Ok(json!(c.due_tasks()?)),
        "chat_session_open" => Ok(c.chat_session_open(gi(args, "pageId"))?),
        "chat_session_get" => Ok(c.chat_session_get(gi(args, "id").ok_or("id required")?)?),
        "chat_append" => {
            c.chat_append(
                gi(args, "sessionId").ok_or("sessionId required")?,
                gs(args, "role").ok_or("role required")?,
                gs(args, "content").ok_or("content required")?,
            )?;
            Ok(Value::Null)
        }
        "chat_sessions" => Ok(json!(c.chat_sessions()?)),
        "chat_new_session" => Ok(json!(c.chat_new_session(gi(args, "pageId"))?)),
        "chat_clear" => {
            c.chat_clear(gi(args, "sessionId").ok_or("sessionId required")?)?;
            Ok(Value::Null)
        }
        "mcp_pending_reject" => {
            c.mcp_pending_finish(gi(args, "id").ok_or("id required")?, "rejected", None)?;
            Ok(Value::Null)
        }
        "mcp_pending_approve" => {
            let id = gi(args, "id").ok_or("id required")?;
            let (tool, targs, status) = c.mcp_pending_get(id)?;
            if status != "pending" {
                return Err(format!("该操作已处理（状态 {status}）"));
            }
            let out = crate::mcp::run_tool_approved(&c, &tool, &targs)?;
            c.mcp_pending_finish(id, "approved", Some(&out.to_string()))?;
            Ok(out)
        }
        "sync_status" => Ok(json!(c.sync_status()?)),
        "sync_init" => Ok(json!(c.sync_init()?)),
        "sync_set_remote" => Ok(json!(c.sync_set_remote(gs(args, "url").ok_or("url required")?)?)),
        "sync_commit" => Ok(json!(c.sync_commit(gs(args, "message").unwrap_or("xin: sync"))?)),
        "sync_pull" => Ok(json!(c.sync_pull()?)),
        "sync_push" => Ok(json!(c.sync_push()?)),
        "page_load" => {
            let (row, blocks, md) = c.page_load(gi(args, "id").ok_or("id required")?)?;
            Ok(json!({ "page": row, "blocks": blocks, "markdown": md }))
        }
        "page_save" => Ok(json!(c.page_save(gi(args, "id").ok_or("id required")?, g(args, "blocks").ok_or("blocks required")?)?)),
        "page_export_md" => Ok(json!(c.page_load(gi(args, "id").ok_or("id required")?)?.2)),
        "search_query" => {
            let s = c.search.as_ref().ok_or("no workspace open")?;
            Ok(json!(s.query(gs(args, "text").ok_or("text required")?, g(args, "limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize)?))
        }
        "search_reindex" => { c.reindex()?; Ok(Value::Null) }
        "db_list" => Ok(json!(c.db_list()?)),
        "db_create" => Ok(json!(c.db_create(gs(args, "name").ok_or("name required")?)?)),
        "db_rename" => Ok(json!(c.db_rename(gi(args, "id").ok_or("id required")?, gs(args, "name").ok_or("name required")?)?)),
        "db_delete" => { c.db_delete(gi(args, "id").ok_or("id required")?)?; Ok(Value::Null) }
        "db_load" => {
            let id = gi(args, "id").ok_or("id required")?;
            let meta = c.db_get(id)?;
            let rows = c.row_list(id)?;
            Ok(json!({ "database": meta, "rows": rows }))
        }
        "field_create" => Ok(json!(c.field_create(
            gi(args, "dbId").ok_or("dbId required")?,
            gs(args, "name").ok_or("name required")?,
            gs(args, "ty").ok_or("ty required")?,
            g(args, "config").cloned()
        )?)),
        "field_update" => Ok(json!(c.field_update(
            gi(args, "id").ok_or("id required")?,
            gs(args, "name"),
            g(args, "config").cloned()
        )?)),
        "field_delete" => { c.field_delete(gi(args, "id").ok_or("id required")?)?; Ok(Value::Null) }
        "field_move" => Ok(json!(c.field_move(
            gi(args, "id").ok_or("id required")?,
            gi(args, "delta").unwrap_or(1)
        )?)),
        "field_convert" => Ok(json!(c.field_convert(
            gi(args, "id").ok_or("id required")?,
            gs(args, "ty").ok_or("ty required")?
        )?)),
        "rows_delete" => {
            let ids: Vec<i64> = g(args, "ids")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
                .unwrap_or_default();
            c.rows_delete(&ids)?;
            Ok(Value::Null)
        }
        "rows_patch" => {
            let ids: Vec<i64> = g(args, "ids")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
                .unwrap_or_default();
            c.rows_patch(&ids, g(args, "patch").ok_or("patch required")?)?;
            Ok(Value::Null)
        }
        "rows_reorder" => {
            let ids: Vec<i64> = g(args, "ids")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
                .unwrap_or_default();
            Ok(json!(c.rows_reorder(gi(args, "dbId").ok_or("dbId required")?, &ids)?))
        }
        "view_update" => Ok(json!(c.view_update(
            gi(args, "id").ok_or("id required")?,
            gs(args, "name"),
            g(args, "config").cloned()
        )?)),
        "row_list" => Ok(json!(c.row_list(gi(args, "dbId").ok_or("dbId required")?)?)),
        "row_create" => Ok(json!(c.row_create(
            gi(args, "dbId").ok_or("dbId required")?,
            g(args, "data").cloned()
        )?)),
        "row_update" => Ok(json!(c.row_update(
            gi(args, "id").ok_or("id required")?,
            g(args, "data").ok_or("data required")?.clone()
        )?)),
        "row_patch" => Ok(json!(c.row_patch(
            gi(args, "id").ok_or("id required")?,
            g(args, "patch").ok_or("patch required")?.clone()
        )?)),
        "row_move" => Ok(json!(c.row_move(
            gi(args, "id").ok_or("id required")?,
            gi(args, "sort").ok_or("sort required")?
        )?)),
        "row_delete" => { c.row_delete(gi(args, "id").ok_or("id required")?)?; Ok(Value::Null) }
        "settings_get" => Ok(json!(c.cfg)),
        "settings_set" => {
            let cfg: crate::core::Config = serde_json::from_value(g(args, "config").cloned().ok_or("config required")?).map_err(|e| e.to_string())?;
            let ws_changed = cfg.workspace != c.cfg.workspace;
            c.cfg = cfg;
            c.save_config()?;
            if ws_changed {
                if let Some(ws) = c.cfg.workspace.clone() {
                    c.open_workspace(std::path::PathBuf::from(ws))?;
                }
            }
            Ok(Value::Null)
        }
        "ai_models" => Ok(json!(rt.block_on(crate::ai::list_models(&c.cfg.ai.clone()))?)),
        "ai_cancel" => {
            crate::ai::cancel(gs(args, "streamId").ok_or("streamId required")?);
            Ok(Value::Null)
        }
        "ai_settings_get" => Ok(json!(c.cfg.ai)),
        "ai_settings_set" => {
            c.cfg.ai = serde_json::from_value(g(args, "ai").cloned().ok_or("ai required")?).map_err(|e| e.to_string())?;
            c.save_config()?;
            Ok(Value::Null)
        }
        "ai_chat" => {
            let cfg = c.cfg.ai.clone();
            let sid = gs(args, "streamId").ok_or("streamId required")?.to_string();
            let messages: Vec<Msg> = serde_json::from_value(g(args, "messages").cloned().ok_or("messages required")?).map_err(|e| e.to_string())?;
            let mut trimmed = messages;
            if trimmed.len() > 12 {
                trimmed.split_off(trimmed.len() - 12);
            }
            drop(c);
            let bus2 = bus.clone();
            let sid2 = sid.clone();
            let sid_for_call = sid2.clone();
            let text = rt.block_on(ai::chat_stream(&cfg, &sid_for_call, &trimmed, move |delta| {
                broadcast(&bus2, "ai-delta", json!({ "id": sid2, "delta": delta }));
            }))?;
            broadcast(bus, "ai-done", json!({ "id": sid, "text": text }));
            Ok(json!(text))
        }
        "ai_task" => {
            let cfg = c.cfg.ai.clone();
            let (_r, _b, md) = c.page_load(gi(args, "pageId").ok_or("pageId required")?)?;
            let task = gs(args, "task").ok_or("task required")?.to_string();
            drop(c);
            Ok(json!(rt.block_on(ai::chat_once(&cfg, &ai::task_messages(&task, &md)))?))
        }
        _ => Err(format!("unknown command: {name}")),
    }
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

const CORS: &str = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: POST, GET, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\n";

fn handle(mut sock: TcpStream, core: Arc<Mutex<Core>>, rt: Arc<tokio::runtime::Runtime>, bus: Bus) {
    let mut reader = BufReader::new(match sock.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; len];
    if len > 0 && reader.read_exact(&mut body).is_err() {
        return;
    }
    if method == "OPTIONS" {
        let _ = write!(sock, "HTTP/1.1 204 No Content\r\n{}Content-Length: 0\r\n\r\n", CORS);
        return;
    }
    if path.starts_with("/file/") {
        let rel = &path["/file/".len()..];
        let rel = url_decode(rel);
        match core.lock().unwrap().attach_read(&rel) {
            Ok(bytes) => {
                let mime = if rel.ends_with(".png") {
                    "image/png"
                } else if rel.ends_with(".jpg") || rel.ends_with(".jpeg") {
                    "image/jpeg"
                } else if rel.ends_with(".gif") {
                    "image/gif"
                } else if rel.ends_with(".webp") {
                    "image/webp"
                } else if rel.ends_with(".svg") {
                    "image/svg+xml"
                } else if rel.ends_with(".pdf") {
                    "application/pdf"
                } else {
                    "application/octet-stream"
                };
                let _ = write!(
                    sock,
                    "HTTP/1.1 200 OK\r\n{}Content-Type: {}\r\nCache-Control: max-age=31536000\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    CORS, mime, bytes.len()
                );
                let _ = sock.write_all(&bytes);
            }
            Err(e) => {
                let body = format!("{{\"ok\":false,\"error\":{}}}", serde_json::json!(e));
                let _ = write!(
                    sock,
                    "HTTP/1.1 404 Not Found\r\n{}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    CORS, body.len(), body
                );
            }
        }
        return;
    }
    if path == "/events" {
        let _ = write!(sock, "HTTP/1.1 200 OK\r\n{}Content-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n", CORS);
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        bus.lock().unwrap().push(tx);
        for msg in rx {
            if write!(sock, "data: {}\n\n", msg).is_err() {
                break;
            }
            let _ = sock.flush();
        }
        return;
    }
    let name = path.strip_prefix("/cmd/").unwrap_or("");
    let args: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
    let result = dispatch(&core, &rt, &bus, name, &args);
    let payload = match result {
        Ok(v) => json!({ "ok": true, "value": v }),
        Err(e) => json!({ "ok": false, "error": e }),
    };
    let out = payload.to_string();
    let _ = write!(sock, "HTTP/1.1 200 OK\r\n{}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", CORS, out.len(), out);
}

pub fn run_bridge(core: Core, port: u16) {
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bridge bind");
    eprintln!("xin bridge on http://127.0.0.1:{port}");
    let core = Arc::new(Mutex::new(core));
    let rt = Arc::new(tokio::runtime::Runtime::new().expect("tokio rt"));
    let bus: Bus = Arc::new(Mutex::new(Vec::new()));
    for stream in listener.incoming() {
        let Ok(sock) = stream else { continue };
        let (c, r, b) = (core.clone(), rt.clone(), bus.clone());
        std::thread::spawn(move || handle(sock, c, r, b));
    }
}