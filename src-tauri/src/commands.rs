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
    let text = ai::chat_stream(&cfg, &messages, move |delta| {
        let _ = app2.emit("ai-delta", json!({ "id": sid, "delta": delta }));
    })
    .await?;
    let _ = app.emit("ai-done", json!({ "id": stream_id, "text": text }));
    Ok(text)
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
        search_query, search_reindex,
        settings_get, settings_set, ai_settings_get, ai_settings_set,
        ai_chat, ai_task
    ]
}