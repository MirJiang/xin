//! Tauri commands (frontend <-> Rust), spec §6 MVP set.
use crate::ai::{self, Msg};
use crate::core::{AiSettings, Config, Core, FolderRow, PageRow};
use crate::search::Hit;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, State};

type Ctx<'a> = State<'a, Mutex<Core>>;

fn lock<'a>(ctx: &'a Ctx<'a>) -> Result<std::sync::MutexGuard<'a, Core>, String> {
    ctx.lock().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn workspace_get(ctx: Ctx) -> Result<Value, String> {
    let c = lock(&ctx)?;
    Ok(json!({
        "path": c.cfg.workspace,
        "default": crate::core::default_workspace().to_string_lossy(),
        "missing": c.missing_ws,
    }))
}

#[tauri::command]
pub fn workspace_open(ctx: Ctx, path: String) -> Result<Value, String> {
    let mut c = lock(&ctx)?;
    c.open_workspace(PathBuf::from(path))?;
    Ok(json!({ "path": c.cfg.workspace }))
}

#[tauri::command]
pub fn workspace_create(ctx: Ctx, path: String) -> Result<Value, String> {
    workspace_open(ctx, path)
}

#[tauri::command]
pub fn folder_list(ctx: Ctx) -> Result<Vec<FolderRow>, String> {
    lock(&ctx)?.folder_list()
}

#[tauri::command]
pub fn folder_create(ctx: Ctx, parent_id: Option<i64>, name: String) -> Result<FolderRow, String> {
    lock(&ctx)?.folder_create(parent_id, &name)
}

#[tauri::command]
pub fn folder_rename(ctx: Ctx, id: i64, name: String) -> Result<(), String> {
    lock(&ctx)?.folder_rename(id, &name)
}

#[tauri::command]
pub fn folder_move(ctx: Ctx, id: i64, parent_id: Option<i64>) -> Result<(), String> {
    lock(&ctx)?.folder_move(id, parent_id)
}

#[tauri::command]
pub fn folder_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.folder_delete(id)
}

#[tauri::command]
pub fn page_list(ctx: Ctx) -> Result<Vec<PageRow>, String> {
    lock(&ctx)?.page_list()
}

#[tauri::command]
pub fn page_create(ctx: Ctx, folder_id: Option<i64>, title: String, blocks: Option<Value>) -> Result<PageRow, String> {
    lock(&ctx)?.page_create(folder_id, &title, blocks)
}

#[tauri::command]
pub fn page_rename(ctx: Ctx, id: i64, title: String) -> Result<PageRow, String> {
    lock(&ctx)?.page_rename(id, &title)
}

#[tauri::command]
pub fn page_move(ctx: Ctx, id: i64, folder_id: Option<i64>) -> Result<PageRow, String> {
    lock(&ctx)?.page_move(id, folder_id)
}

#[tauri::command]
pub fn page_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.page_delete(id)
}

#[tauri::command]
pub fn page_purge(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.page_purge(id)
}

#[tauri::command]
pub fn page_set_icon(ctx: Ctx, id: i64, icon: Option<String>) -> Result<crate::core::PageRow, String> {
    lock(&ctx)?.page_set_icon(id, icon.as_deref())
}

#[tauri::command]
pub fn page_set_favorite(ctx: Ctx, id: i64, favorite: bool) -> Result<crate::core::PageRow, String> {
    lock(&ctx)?.page_set_favorite(id, favorite)
}

#[tauri::command]
pub fn page_set_cover(ctx: Ctx, id: i64, cover: Option<String>) -> Result<crate::core::PageRow, String> {
    lock(&ctx)?.page_set_cover(id, cover.as_deref())
}

#[tauri::command]
pub fn comments_list(ctx: Ctx, page_id: i64) -> Result<Vec<Value>, String> {
    lock(&ctx)?.comments_list(page_id)
}

#[tauri::command]
pub fn comment_add(ctx: Ctx, page_id: i64, content: String) -> Result<Value, String> {
    lock(&ctx)?.comment_add(page_id, &content)
}

#[tauri::command]
pub fn comment_resolve(ctx: Ctx, id: i64, resolved: bool) -> Result<(), String> {
    lock(&ctx)?.comment_resolve(id, resolved)
}

#[tauri::command]
pub fn comment_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.comment_delete(id)
}

#[tauri::command]
pub fn db_set_favorite(ctx: Ctx, id: i64, favorite: bool) -> Result<(), String> {
    lock(&ctx)?.db_set_favorite(id, favorite)
}

#[tauri::command]
pub fn trash_list(ctx: Ctx) -> Result<Vec<crate::core::TrashItem>, String> {
    lock(&ctx)?.trash_list()
}

#[tauri::command]
pub fn trash_restore(ctx: Ctx, kind: String, id: i64) -> Result<(), String> {
    lock(&ctx)?.trash_restore(&kind, id)
}

#[tauri::command]
pub fn trash_purge(ctx: Ctx, kind: String, id: i64) -> Result<(), String> {
    lock(&ctx)?.trash_purge(&kind, id)
}

#[tauri::command]
pub fn favorites_list(ctx: Ctx) -> Result<Vec<crate::core::TrashItem>, String> {
    lock(&ctx)?.favorites()
}

// ---------- sync (P3) ----------

#[tauri::command]
pub fn sync_status(ctx: Ctx) -> Result<crate::sync::SyncStatus, String> {
    lock(&ctx)?.sync_status()
}

#[tauri::command]
pub fn sync_init(ctx: Ctx) -> Result<crate::sync::SyncStatus, String> {
    lock(&ctx)?.sync_init()
}

#[tauri::command]
pub fn sync_set_remote(ctx: Ctx, url: String) -> Result<crate::sync::SyncStatus, String> {
    lock(&ctx)?.sync_set_remote(&url)
}

#[tauri::command]
pub fn sync_commit(ctx: Ctx, message: String) -> Result<crate::sync::SyncStatus, String> {
    lock(&ctx)?.sync_commit(&message)
}

#[tauri::command]
pub fn sync_pull(ctx: Ctx) -> Result<crate::sync::SyncStatus, String> {
    lock(&ctx)?.sync_pull()
}

#[tauri::command]
pub fn sync_push(ctx: Ctx) -> Result<crate::sync::SyncStatus, String> {
    lock(&ctx)?.sync_push()
}

#[tauri::command]
pub fn view_create(ctx: Ctx, db_id: i64, name: String, ty: String) -> Result<crate::db::View, String> {
    lock(&ctx)?.view_create(db_id, &name, &ty)
}

// ---------- attachments ----------

#[tauri::command]
pub fn attach_save(ctx: Ctx, filename: String, data: String) -> Result<String, String> {
    lock(&ctx)?.attach_save(&filename, &data)
}

#[tauri::command]
pub fn attach_path(ctx: Ctx, rel: String) -> Result<String, String> {
    lock(&ctx)?.attach_path(&rel)
}

// ---------- reminders ----------

#[tauri::command]
pub fn view_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.view_delete(id)
}

#[tauri::command]
pub fn due_tasks(ctx: Ctx) -> Result<Vec<Value>, String> {
    lock(&ctx)?.due_tasks()
}

// ---------- AI chat history ----------

#[tauri::command]
pub fn chat_session_open(ctx: Ctx, page_id: Option<i64>) -> Result<Value, String> {
    lock(&ctx)?.chat_session_open(page_id)
}

#[tauri::command]
pub fn chat_append(ctx: Ctx, session_id: i64, role: String, content: String) -> Result<(), String> {
    lock(&ctx)?.chat_append(session_id, &role, &content)
}

#[tauri::command]
pub fn chat_session_get(ctx: Ctx, id: i64) -> Result<Value, String> {
    lock(&ctx)?.chat_session_get(id)
}

#[tauri::command]
pub fn chat_sessions(ctx: Ctx) -> Result<Vec<Value>, String> {
    lock(&ctx)?.chat_sessions()
}

#[tauri::command]
pub fn chat_new_session(ctx: Ctx, page_id: Option<i64>) -> Result<i64, String> {
    lock(&ctx)?.chat_new_session(page_id)
}

#[tauri::command]
pub fn chat_clear(ctx: Ctx, session_id: i64) -> Result<(), String> {
    lock(&ctx)?.chat_clear(session_id)
}

// ---------- MCP permissions / approval queue ----------

#[tauri::command]
pub fn mcp_pending_list(ctx: Ctx) -> Result<Vec<Value>, String> {
    lock(&ctx)?.mcp_pending_list()
}

#[tauri::command]
pub fn mcp_pending_reject(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.mcp_pending_finish(id, "rejected", None)
}

/// Approve a queued MCP write: executes the same tool the agent asked for.
#[tauri::command]
pub fn mcp_pending_approve(ctx: Ctx, id: i64) -> Result<Value, String> {
    let c = lock(&ctx)?;
    let (tool, args, status) = c.mcp_pending_get(id)?;
    if status != "pending" {
        return Err(format!("该操作已处理（状态 {status}）"));
    }
    let out = crate::mcp::run_tool_approved(&c, &tool, &args)?;
    c.mcp_pending_finish(id, "approved", Some(&serde_json::to_string(&out).unwrap_or_default()))?;
    Ok(out)
}

#[tauri::command]
pub fn page_load(ctx: Ctx, id: i64) -> Result<Value, String> {
    let (row, blocks, md_text) = lock(&ctx)?.page_load(id)?;
    Ok(json!({ "page": row, "blocks": blocks, "markdown": md_text }))
}

#[tauri::command]
pub fn page_save(ctx: Ctx, id: i64, blocks: Value) -> Result<PageRow, String> {
    lock(&ctx)?.page_save(id, &blocks)
}

#[tauri::command]
pub fn page_export_md(ctx: Ctx, id: i64) -> Result<String, String> {
    let (_row, _blocks, md_text) = lock(&ctx)?.page_load(id)?;
    Ok(md_text)
}

#[tauri::command]
pub fn search_query(ctx: Ctx, text: String, limit: Option<usize>) -> Result<Vec<Hit>, String> {
    let c = lock(&ctx)?;
    let s = c.search.as_ref().ok_or("no workspace open")?;
    s.query(&text, limit.unwrap_or(20))
}

#[tauri::command]
pub fn search_reindex(ctx: Ctx) -> Result<(), String> {
    lock(&ctx)?.reindex()
}

// ---------- database domain (P2) ----------

#[tauri::command]
pub fn db_list(ctx: Ctx) -> Result<Vec<crate::db::Database>, String> {
    lock(&ctx)?.db_list()
}

#[tauri::command]
pub fn db_create(ctx: Ctx, name: String) -> Result<crate::db::Database, String> {
    lock(&ctx)?.db_create(&name)
}

#[tauri::command]
pub fn db_rename(ctx: Ctx, id: i64, name: String) -> Result<crate::db::Database, String> {
    lock(&ctx)?.db_rename(id, &name)
}

#[tauri::command]
pub fn db_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.db_delete(id)
}

#[tauri::command]
pub fn db_load(ctx: Ctx, id: i64) -> Result<Value, String> {
    let c = lock(&ctx)?;
    let meta = c.db_get(id)?;
    let rows = c.row_list(id)?;
    Ok(json!({ "database": meta, "rows": rows }))
}

#[tauri::command]
pub fn field_create(ctx: Ctx, db_id: i64, name: String, ty: String, config: Option<Value>) -> Result<crate::db::Field, String> {
    lock(&ctx)?.field_create(db_id, &name, &ty, config)
}

#[tauri::command]
pub fn field_update(ctx: Ctx, id: i64, name: Option<String>, config: Option<Value>) -> Result<crate::db::Field, String> {
    lock(&ctx)?.field_update(id, name.as_deref(), config)
}

#[tauri::command]
pub fn field_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.field_delete(id)
}

#[tauri::command]
pub fn field_convert(ctx: Ctx, id: i64, ty: String) -> Result<crate::db::Field, String> {
    lock(&ctx)?.field_convert(id, &ty)
}

#[tauri::command]
pub fn rows_delete(ctx: Ctx, ids: Vec<i64>) -> Result<(), String> {
    lock(&ctx)?.rows_delete(&ids)
}

#[tauri::command]
pub fn rows_patch(ctx: Ctx, ids: Vec<i64>, patch: Value) -> Result<(), String> {
    lock(&ctx)?.rows_patch(&ids, &patch)
}

#[tauri::command]
pub fn field_move(ctx: Ctx, id: i64, delta: i64) -> Result<Vec<crate::db::Field>, String> {
    lock(&ctx)?.field_move(id, delta)
}

#[tauri::command]
pub fn rows_reorder(ctx: Ctx, db_id: i64, ids: Vec<i64>) -> Result<Vec<crate::db::Row>, String> {
    lock(&ctx)?.rows_reorder(db_id, &ids)
}

#[tauri::command]
pub fn view_update(ctx: Ctx, id: i64, name: Option<String>, config: Option<Value>) -> Result<crate::db::View, String> {
    lock(&ctx)?.view_update(id, name.as_deref(), config)
}

#[tauri::command]
pub fn row_list(ctx: Ctx, db_id: i64) -> Result<Vec<crate::db::Row>, String> {
    lock(&ctx)?.row_list(db_id)
}

#[tauri::command]
pub fn row_create(ctx: Ctx, db_id: i64, data: Option<Value>) -> Result<crate::db::Row, String> {
    lock(&ctx)?.row_create(db_id, data)
}

#[tauri::command]
pub fn row_update(ctx: Ctx, id: i64, data: Value) -> Result<crate::db::Row, String> {
    lock(&ctx)?.row_update(id, data)
}

#[tauri::command]
pub fn row_patch(ctx: Ctx, id: i64, patch: Value) -> Result<crate::db::Row, String> {
    lock(&ctx)?.row_patch(id, patch)
}

#[tauri::command]
pub fn row_move(ctx: Ctx, id: i64, sort: i64) -> Result<crate::db::Row, String> {
    lock(&ctx)?.row_move(id, sort)
}

#[tauri::command]
pub fn row_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.row_delete(id)
}

#[tauri::command]
pub fn settings_get(ctx: Ctx) -> Result<Config, String> {
    Ok(lock(&ctx)?.cfg.clone())
}

#[tauri::command]
pub fn settings_set(ctx: Ctx, config: Config) -> Result<(), String> {
    let mut c = lock(&ctx)?;
    let ws_changed = config.workspace != c.cfg.workspace;
    c.cfg = config;
    c.save_config()?;
    if ws_changed {
        if let Some(ws) = c.cfg.workspace.clone() {
            c.open_workspace(PathBuf::from(ws))?;
        }
    }
    Ok(())
}

#[tauri::command]
pub fn ai_settings_get(ctx: Ctx) -> Result<AiSettings, String> {
    Ok(lock(&ctx)?.cfg.ai.clone())
}

#[tauri::command]
pub fn ai_settings_set(ctx: Ctx, ai: AiSettings) -> Result<(), String> {
    let mut c = lock(&ctx)?;
    c.cfg.ai = ai;
    c.save_config()
}

#[tauri::command]
pub async fn ai_chat(app: tauri::AppHandle, ctx: Ctx<'_>, stream_id: String, messages: Vec<Msg>) -> Result<String, String> {
    let cfg = lock(&ctx)?.cfg.ai.clone();
    let app2 = app.clone();
    let sid = stream_id.clone();
    // keep the context small: the newest turns matter for continuity
    let trimmed: Vec<Msg> = {
        let mut m = messages;
        let keep = 12;
        if m.len() > keep {
            m.split_off(m.len() - keep)
        } else {
            m
        }
    };
    let text = ai::chat_stream(&cfg, &stream_id, &trimmed, move |delta| {
        let _ = app2.emit("ai-delta", json!({ "id": sid, "delta": delta }));
    })
    .await?;
    let _ = app.emit("ai-done", json!({ "id": stream_id, "text": text }));
    Ok(text)
}

#[tauri::command]
pub fn ai_cancel(stream_id: String) -> Result<(), String> {
    ai::cancel(&stream_id);
    Ok(())
}

#[tauri::command]
pub async fn ai_models(ctx: Ctx<'_>) -> Result<Vec<String>, String> {
    let cfg = lock(&ctx)?.cfg.ai.clone();
    ai::list_models(&cfg).await
}

#[tauri::command]
pub async fn ai_task(ctx: Ctx<'_>, task: String, page_id: i64) -> Result<String, String> {
    let (cfg, md_text) = {
        let c = lock(&ctx)?;
        let (_row, _blocks, md_text) = c.page_load(page_id)?;
        (c.cfg.ai.clone(), md_text)
    };
    ai::chat_once(&cfg, &ai::task_messages(&task, &md_text)).await
}

pub fn all() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    tauri::generate_handler![
        workspace_get, workspace_open, workspace_create,
        folder_list, folder_create, folder_rename, folder_move, folder_delete,
        page_list, page_create, page_rename, page_move, page_delete,
        page_load, page_save, page_export_md,
        page_purge, page_set_icon, page_set_favorite, page_set_cover, db_set_favorite,
        trash_list, trash_restore, trash_purge, favorites_list, comments_list, comment_add, comment_resolve, comment_delete,
        sync_status, sync_init, sync_set_remote, sync_commit, sync_pull, sync_push,
        view_create, view_delete,
        mcp_pending_list, mcp_pending_reject, mcp_pending_approve,
        chat_session_open, chat_session_get, chat_append, chat_sessions, chat_new_session, chat_clear,
        due_tasks,
        attach_save, attach_path,
        search_query, search_reindex,
        db_list, db_create, db_rename, db_delete, db_load,
        field_create, field_update, field_delete, field_move, field_convert, view_update,
        row_list, row_create, row_update, row_patch, row_move, row_delete, rows_reorder,
        rows_delete, rows_patch,
        settings_get, settings_set, ai_settings_get, ai_settings_set,
        ai_chat, ai_cancel, ai_models, ai_task
    ]
}