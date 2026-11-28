//! Tauri commands (frontend <-> Rust), spec §6 MVP set.
use xin_core::ai::{self, Msg};
use xin_core::core::{AiProvider, AiSettings, Config, Core, FolderRow, PageRow};
use xin_core::search::Hit;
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
        "default": xin_core::core::default_workspace().to_string_lossy(),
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
pub fn page_set_icon(ctx: Ctx, id: i64, icon: Option<String>) -> Result<xin_core::core::PageRow, String> {
    lock(&ctx)?.page_set_icon(id, icon.as_deref())
}

#[tauri::command]
pub fn page_set_favorite(ctx: Ctx, id: i64, favorite: bool) -> Result<xin_core::core::PageRow, String> {
    lock(&ctx)?.page_set_favorite(id, favorite)
}

#[tauri::command]
pub fn page_set_cover(ctx: Ctx, id: i64, cover: Option<String>) -> Result<xin_core::core::PageRow, String> {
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
pub fn favorites_list(ctx: Ctx) -> Result<Vec<xin_core::core::NodeRef>, String> {
    lock(&ctx)?.favorites()
}

// ---------- sync (P3) ----------

#[tauri::command]
pub fn sync_status(ctx: Ctx) -> Result<xin_core::sync::SyncStatus, String> {
    lock(&ctx)?.sync_status()
}

#[tauri::command]
pub fn sync_init(ctx: Ctx) -> Result<xin_core::sync::SyncStatus, String> {
    lock(&ctx)?.sync_init()
}

#[tauri::command]
pub fn sync_set_remote(ctx: Ctx, url: String) -> Result<xin_core::sync::SyncStatus, String> {
    lock(&ctx)?.sync_set_remote(&url)
}

#[tauri::command]
pub fn sync_commit(ctx: Ctx, message: String) -> Result<xin_core::sync::SyncStatus, String> {
    lock(&ctx)?.sync_commit(&message)
}

#[tauri::command]
pub fn sync_pull(ctx: Ctx) -> Result<xin_core::sync::SyncStatus, String> {
    lock(&ctx)?.sync_pull()
}

#[tauri::command]
pub fn sync_push(ctx: Ctx) -> Result<xin_core::sync::SyncStatus, String> {
    lock(&ctx)?.sync_push()
}

#[tauri::command]
pub fn view_create(ctx: Ctx, db_id: i64, name: String, ty: String) -> Result<xin_core::db::View, String> {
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

#[tauri::command]
pub fn page_load(ctx: Ctx, id: i64) -> Result<Value, String> {
    let (row, blocks, md_text) = lock(&ctx)?.page_load(id)?;
    Ok(json!({ "page": row, "blocks": blocks, "markdown": md_text }))
}

/// Lightweight revision probe for the editor's external-change banner.
#[tauri::command]
pub fn page_rev(ctx: Ctx, id: i64) -> Result<Value, String> {
    let p = lock(&ctx)?.page_get(id)?;
    Ok(json!({ "id": p.id, "rev": p.rev, "mtime": p.mtime }))
}

#[tauri::command]
pub fn page_save(ctx: Ctx, id: i64, blocks: Value, expected_rev: Option<i64>) -> Result<PageRow, String> {
    lock(&ctx)?.page_save(id, &blocks, expected_rev)
}

#[tauri::command]
pub fn page_export_md(ctx: Ctx, id: i64) -> Result<String, String> {
    let (_row, _blocks, md_text) = lock(&ctx)?.page_load(id)?;
    Ok(md_text)
}

#[tauri::command]
pub fn search_query(
    ctx: Ctx,
    text: String,
    limit: Option<usize>,
    folder_ids: Option<Vec<i64>>,
) -> Result<Vec<Hit>, String> {
    let c = lock(&ctx)?;
    c.search(&text, folder_ids.as_deref(), limit.unwrap_or(20))
}

/// 外部文件搜索缓存没有索引可重建；这里只清空文本缓存，下一次搜索按需重抽。
#[tauri::command]
pub fn ext_text_rebuild(ctx: Ctx) -> Result<usize, String> {
    lock(&ctx)?.rebuild_ext_text_cache()
}

/// 导出数据库为 CSV/JSON：选一个文件夹，写一个 <库名>.csv/json（重名自动加序号）。
#[tauri::command]
pub fn db_export(ctx: Ctx, id: i64, format: String) -> Result<Value, String> {
    let (db, rows) = {
        let c = lock(&ctx)?;
        (c.db_get(id)?, c.row_list(id)?)
    };
    let fmt = format.to_ascii_lowercase();
    // 原生文件夹对话框可能停留很久，先把 core 锁放掉。
    let Some(dir) = crate::dialog::pick_folder()? else {
        return Err("已取消导出".into());
    };
    let path = xin_core::export::write_database(std::path::Path::new(&dir), &db, &rows, &fmt)?;
    Ok(json!({ "path": path.to_string_lossy(), "rows": rows.len(), "fields": db.fields.len() }))
}

// ---------- database domain (P2) ----------

#[tauri::command]
pub fn db_list(ctx: Ctx) -> Result<Vec<xin_core::db::Database>, String> {
    lock(&ctx)?.db_list()
}

#[tauri::command]
pub fn db_create(ctx: Ctx, name: String, folder_id: Option<i64>) -> Result<xin_core::db::Database, String> {
    lock(&ctx)?.db_create(&name, folder_id)
}

#[tauri::command]
pub fn db_rename(ctx: Ctx, id: i64, name: String) -> Result<xin_core::db::Database, String> {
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
pub fn field_create(ctx: Ctx, db_id: i64, name: String, ty: String, config: Option<Value>) -> Result<xin_core::db::Field, String> {
    lock(&ctx)?.field_create(db_id, &name, &ty, config)
}

#[tauri::command]
pub fn field_update(ctx: Ctx, id: i64, name: Option<String>, config: Option<Value>) -> Result<xin_core::db::Field, String> {
    lock(&ctx)?.field_update(id, name.as_deref(), config)
}

#[tauri::command]
pub fn field_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.field_delete(id)
}

#[tauri::command]
pub fn field_convert(ctx: Ctx, id: i64, ty: String) -> Result<xin_core::db::Field, String> {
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
pub fn field_move(ctx: Ctx, id: i64, delta: i64) -> Result<Vec<xin_core::db::Field>, String> {
    lock(&ctx)?.field_move(id, delta)
}

#[tauri::command]
pub fn rows_reorder(ctx: Ctx, db_id: i64, ids: Vec<i64>) -> Result<Vec<xin_core::db::Row>, String> {
    lock(&ctx)?.rows_reorder(db_id, &ids)
}

#[tauri::command]
pub fn view_update(ctx: Ctx, id: i64, name: Option<String>, config: Option<Value>) -> Result<xin_core::db::View, String> {
    lock(&ctx)?.view_update(id, name.as_deref(), config)
}

#[tauri::command]
pub fn row_list(ctx: Ctx, db_id: i64) -> Result<Vec<xin_core::db::Row>, String> {
    lock(&ctx)?.row_list(db_id)
}

#[tauri::command]
pub fn row_create(ctx: Ctx, db_id: i64, data: Option<Value>) -> Result<xin_core::db::Row, String> {
    lock(&ctx)?.row_create(db_id, data)
}

#[tauri::command]
pub fn row_update(ctx: Ctx, id: i64, data: Value) -> Result<xin_core::db::Row, String> {
    lock(&ctx)?.row_update(id, data)
}

#[tauri::command]
pub fn row_patch(ctx: Ctx, id: i64, patch: Value) -> Result<xin_core::db::Row, String> {
    lock(&ctx)?.row_patch(id, patch)
}

#[tauri::command]
pub fn row_move(ctx: Ctx, id: i64, sort: i64) -> Result<xin_core::db::Row, String> {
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

/// 给「一键复制 MCP 配置」用的本机路径：独立 xin-mcp 命令 + 配置文件位置。
#[tauri::command]
pub fn app_paths() -> Result<Value, String> {
    Ok(xin_core::mcp_host::app_paths_value())
}

/// 只读诊断：暂存副本 / 安装目录 sidecar / 正在运行的 MCP 各自的版本。
/// 版本优先读 `.version` marker，缺失才用 `--version` 探测（3s、关 stdin、有缓存）。
#[tauri::command]
pub fn mcp_status() -> Result<Value, String> {
    Ok(xin_core::mcp_host::mcp_status())
}

/// Update source + signing key of this build (release builds only trust the compiled key).
fn update_source() -> Result<(String, String), String> {
    let endpoint = xin_core::update::endpoint()
        .ok_or("未配置更新源（设置 XIN_UPDATE_ENDPOINT，或在构建时注入）")?;
    let key = xin_core::update::public_key_b64()
        .ok_or("当前构建未配置更新公钥（构建时设置 XIN_UPDATE_PUBKEY）")?;
    Ok((endpoint, key))
}

/// Download + verify + unpack, forwarding download progress to the page as
/// `update-progress` events (`{phase, downloaded, total, percent}`).
async fn download_with_events(
    app: &tauri::AppHandle,
    endpoint: &str,
    key: &str,
) -> Result<xin_core::update::StagedUpdate, String> {
    let mut last_percent = u64::MAX;
    let staged = xin_core::update::download_and_stage_with(endpoint, key, |downloaded, total| {
        let percent = if total == 0 { 0 } else { (downloaded * 100 / total).min(100) };
        if percent != last_percent {
            last_percent = percent;
            let _ = app.emit(
                "update-progress",
                json!({
                    "phase": "downloading",
                    "downloaded": downloaded,
                    "total": total,
                    "percent": percent,
                }),
            );
        }
    })
    .await?;
    Ok(staged)
}

#[tauri::command]
pub async fn update_check() -> Result<Value, String> {
    let (endpoint, key) = update_source()?;
    let info = xin_core::update::check(&endpoint, &key).await?;
    serde_json::to_value(info).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_last_result() -> Result<Value, String> {
    Ok(xin_core::update::last_result().unwrap_or(Value::Null))
}

#[tauri::command]
pub fn update_mark_healthy() -> Result<bool, String> {
    xin_core::update::mark_healthy()
}

/// Step 1 of the two-step update flow: download and stage only. The app keeps running,
/// so the user decides when to restart into the new version.
#[tauri::command]
pub async fn update_download(app: tauri::AppHandle) -> Result<Value, String> {
    let (endpoint, key) = update_source()?;
    let staged = download_with_events(&app, &endpoint, &key).await?;
    serde_json::to_value(staged).map_err(|e| e.to_string())
}

/// Step 2: install the staged package (spawn the helper, then quit). Passing no version
/// — or a version that is no longer staged — downloads first, which keeps the old
/// one-click behaviour working.
#[tauri::command]
pub async fn update_install(app: tauri::AppHandle, version: Option<String>) -> Result<Value, String> {
    let (endpoint, key) = update_source()?;
    let dry_run = std::env::var("XIN_UPDATE_DRY_RUN").as_deref() == Ok("1");
    // Fail before an 18 MB download when the current install location cannot self-update.
    let install_dir = if dry_run {
        None
    } else {
        Some(xin_core::update::install_dir()?)
    };
    let staged = match version.as_deref().and_then(xin_core::update::staged_update) {
        Some(staged) => staged,
        None => download_with_events(&app, &endpoint, &key).await?,
    };
    // A stale or edited version argument must never downgrade the app.
    if !xin_core::update::version_is_newer(&staged.version, xin_core::update::current_version())? {
        return Err(format!("{} 不比当前版本新，已取消安装", staged.version));
    }
    if dry_run {
        return Ok(json!(staged));
    }
    xin_core::update::spawn_apply(&staged, &install_dir.unwrap())?;
    app.exit(0);
    Ok(json!({ "started": true, "version": staged.version }))
}

#[tauri::command]
pub fn ai_settings_get(ctx: Ctx) -> Result<AiSettings, String> {
    Ok(lock(&ctx)?.cfg.ai.clone())
}

#[tauri::command]
pub fn ai_settings_set(ctx: Ctx, ai: AiSettings) -> Result<(), String> {
    let mut c = lock(&ctx)?;
    let mut ai = ai;
    // 前端传来的列表可能为空（删到最后一条）→ 兜底成默认 provider，避免下次启动没有可用服务
    ai.normalize();
    c.cfg.ai = ai;
    c.save_config()
}

/// 选出这次请求要用的 provider；`model` 非空时临时覆盖（AI 面板里可以随手换模型）。
fn resolve_provider(
    core: &Core,
    provider_id: Option<&str>,
    model: Option<&str>,
) -> Result<AiProvider, String> {
    let mut p = core.cfg.ai.resolve(provider_id)?;
    if let Some(m) = model.map(str::trim).filter(|m| !m.is_empty()) {
        p.model = m.to_string();
    }
    Ok(p)
}

#[tauri::command]
pub async fn ai_chat(
    app: tauri::AppHandle,
    ctx: Ctx<'_>,
    stream_id: String,
    provider_id: Option<String>,
    model: Option<String>,
    messages: Vec<Msg>,
) -> Result<String, String> {
    let provider = {
        let c = lock(&ctx)?;
        resolve_provider(&c, provider_id.as_deref(), model.as_deref())?
    };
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
    let text = ai::chat_stream(&provider, &stream_id, &trimmed, move |delta| {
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
pub async fn ai_models(ctx: Ctx<'_>, provider_id: Option<String>) -> Result<Vec<String>, String> {
    let provider = {
        let c = lock(&ctx)?;
        c.cfg.ai.resolve(provider_id.as_deref())?
    };
    ai::list_models(&provider).await
}

/// 用「还没保存」的表单配置试拉模型列表，方便先验证 key / 地址是否可用。
#[tauri::command]
pub async fn ai_models_probe(provider: AiProvider) -> Result<Vec<String>, String> {
    ai::list_models(&provider).await
}

#[tauri::command]
pub async fn ai_task(
    ctx: Ctx<'_>,
    task: String,
    page_id: i64,
    provider_id: Option<String>,
    model: Option<String>,
) -> Result<String, String> {
    let (provider, md_text) = {
        let c = lock(&ctx)?;
        let (_row, _blocks, md_text) = c.page_load(page_id)?;
        (
            resolve_provider(&c, provider_id.as_deref(), model.as_deref())?,
            md_text,
        )
    };
    ai::chat_once(&provider, &ai::task_messages(&task, &md_text)).await
}

// ---------- 外部文件（原地打开 / 编辑 / 记住） ----------

#[tauri::command]
pub fn ext_adopt(ctx: Ctx, paths: Vec<String>) -> Result<xin_core::ext::ExtAdopt, String> {
    lock(&ctx)?.ext_adopt(&paths)
}

#[tauri::command]
pub fn ext_list(ctx: Ctx) -> Result<Vec<xin_core::ext::ExtFile>, String> {
    lock(&ctx)?.ext_list()
}

#[tauri::command]
pub fn ext_meta(ctx: Ctx, id: i64) -> Result<xin_core::ext::ExtFile, String> {
    lock(&ctx)?.ext_meta(id)
}

#[tauri::command]
pub fn ext_read(ctx: Ctx, id: i64) -> Result<xin_core::ext::ExtText, String> {
    lock(&ctx)?.ext_read(id)
}

#[tauri::command]
pub fn ext_write(
    ctx: Ctx,
    id: i64,
    text: String,
    enc: Option<String>,
    eol: Option<String>,
    expect_mtime: i64,
    expect_hash: Option<String>,
) -> Result<xin_core::ext::WriteOut, String> {
    lock(&ctx)?.ext_write(
        id,
        &text,
        enc.as_deref(),
        eol.as_deref(),
        expect_mtime,
        expect_hash.as_deref(),
    )
}

#[tauri::command]
pub fn ext_forget(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.ext_forget(id)
}

#[tauri::command]
pub fn ext_pin(ctx: Ctx, id: i64, pinned: bool) -> Result<xin_core::ext::ExtFile, String> {
    lock(&ctx)?.ext_pin(id, pinned)
}

/// 文件被移动/改名后重新指向（id 不变，页签不用重开）
#[tauri::command]
pub fn ext_relocate(ctx: Ctx, id: i64, path: String) -> Result<xin_core::ext::ExtFile, String> {
    lock(&ctx)?.ext_relocate(id, &path)
}

#[tauri::command]
pub fn ext_reveal(ctx: Ctx, id: i64) -> Result<(), String> {
    let p = lock(&ctx)?.ext_path(id)?;
    crate::dialog::reveal(&p)
}

#[tauri::command]
pub fn ext_open_default(ctx: Ctx, id: i64) -> Result<(), String> {
    let p = lock(&ctx)?.ext_path(id)?;
    crate::dialog::open_default(&p)
}

/// 系统「打开文件」对话框；返回路径，前端再走 `ext_adopt` 统一入库。
/// 用户取消返回空数组。
#[tauri::command]
pub fn ext_open_dialog() -> Result<Vec<String>, String> {
    crate::dialog::pick_files()
}

/// Markdown → 安全 HTML（外部 md 可能是别人的文件，Rust 侧已过滤原始 HTML 与危险链接）
#[tauri::command]
pub fn md_to_html(md: String) -> String {
    xin_core::preview::md_to_html(&md)
}

/// CSV/TSV → 行×列（行列都有上限，防止超大文件拖死界面）
#[tauri::command]
pub fn csv_parse(text: String) -> Vec<Vec<String>> {
    xin_core::preview::csv_parse(&text, 5000, 100)
}

/// 源码 → 只读高亮 HTML（所有字符都已转义，标签全部由内核生成）
#[tauri::command]
pub fn ext_highlight(text: String, fmt: String) -> String {
    xin_core::preview::highlight(&text, &fmt)
}

/// Office 只读近似预览（docx 段落/表格、xlsx 单元格、pptx 文本）。
/// 旧版 .doc/.xls/.ppt 返回 EXT_UNSUPPORTED，前端提示用系统程序打开。
#[tauri::command]
pub fn ext_office_preview(ctx: Ctx, id: i64) -> Result<xin_core::office::OfficePreview, String> {
    let path = lock(&ctx)?.ext_path(id)?;
    read_office(&path)
}

/// bridge 模式与命令共用
pub fn read_office(path: &std::path::Path) -> Result<xin_core::office::OfficePreview, String> {
    let fmt = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let meta = std::fs::metadata(path).map_err(|e| format!("读不到文件：{e}"))?;
    if meta.len() > 64 * 1024 * 1024 {
        return Err("EXT_TOO_LARGE:文件太大，预览请用系统程序打开".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读不到文件：{e}"))?;
    xin_core::office::parse(&fmt, &bytes)
}

/// 本地资源服务的地址与本次启动的 token（图片/视频/PDF 预览用）
#[tauri::command]
pub fn assets_info() -> Option<Value> {
    xin_core::assets::current().map(|(base, token)| json!({ "base": base, "token": token }))
}

#[tauri::command]
pub fn tabs_save(ctx: Ctx, tabs: Vec<xin_core::ext::OpenTab>) -> Result<(), String> {
    lock(&ctx)?.tabs_save(&tabs)
}

#[tauri::command]
pub fn tabs_list(ctx: Ctx) -> Result<Vec<xin_core::ext::OpenTab>, String> {
    lock(&ctx)?.tabs_list()
}

/// 工作区里散落的非页面文件（`pages/` 下除 .md/.json 之外的）
#[tauri::command]
pub fn ws_files(ctx: Ctx, limit: Option<usize>) -> Result<Vec<xin_core::ext::WsFile>, String> {
    lock(&ctx)?.ws_files(limit.unwrap_or(200))
}

/// 拖入时探一下路径（文件/文件夹各几个、第一个叫什么），用于显示拖动提示，只读不接入
#[tauri::command]
pub fn drop_probe(paths: Vec<String>) -> xin_core::ext::DropProbe {
    xin_core::ext::probe_paths(&paths)
}

/// 自从 `since`（毫秒）以来发生变化的文件路径（事件层，`notify` 去抖后的结果）。
/// 空字符串代表"可能漏了事件，请做一次全量校准"。
#[tauri::command]
pub fn fs_recent(since: i64, max: Option<usize>) -> Vec<String> {
    xin_core::watcher::recent(since, max.unwrap_or(128))
}

// ---------- 接入的文件夹（轻量 vault） ----------

/// 系统「选择文件夹」对话框；返回路径（取消是 None），前端再走 `vault_add`
#[tauri::command]
pub fn vault_pick() -> Result<Option<String>, String> {
    crate::dialog::pick_folder()
}

#[tauri::command]
pub fn vault_add(ctx: Ctx, path: String) -> Result<xin_core::ext::ExtFolder, String> {
    lock(&ctx)?.vault_add(&path)
}

#[tauri::command]
pub fn vault_list(ctx: Ctx) -> Result<Vec<xin_core::ext::ExtFolder>, String> {
    lock(&ctx)?.vault_list()
}

#[tauri::command]
pub fn vault_remove(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.vault_remove(id)
}

/// 删除已接入文件夹里的东西（文件或子目录，移到回收站）
#[tauri::command]
pub fn vault_delete(ctx: Ctx, path: String) -> Result<(), String> {
    lock(&ctx)?.vault_delete(&path)
}

/// 删除外部文件本身（移到回收站）+ 移除记录
#[tauri::command]
pub fn ext_delete(ctx: Ctx, id: i64) -> Result<(), String> {
    lock(&ctx)?.ext_delete(id)
}

/// 删除工作区里散落的文件（移到回收站）
#[tauri::command]
pub fn ws_delete(ctx: Ctx, path: String) -> Result<(), String> {
    lock(&ctx)?.ws_delete(&path)
}

/// 列一个目录的直接子项（只允许在已接入的文件夹里翻）
#[tauri::command]
pub fn vault_children(
    ctx: Ctx,
    path: String,
    limit: Option<usize>,
) -> Result<xin_core::ext::VaultChildren, String> {
    lock(&ctx)?.vault_children(&path, limit.unwrap_or(300))
}

pub fn all() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    tauri::generate_handler![
        workspace_get, workspace_open, workspace_create,
        folder_list, folder_create, folder_rename, folder_move, folder_delete,
        page_list, page_create, page_rename, page_move, page_delete,
        page_load, page_save, page_export_md, page_rev,
        page_set_icon, page_set_favorite, page_set_cover, db_set_favorite,
        favorites_list, comments_list, comment_add, comment_resolve, comment_delete,
        sync_status, sync_init, sync_set_remote, sync_commit, sync_pull, sync_push,
        view_create, view_delete,
        chat_session_open, chat_session_get, chat_append, chat_sessions, chat_new_session, chat_clear,
        due_tasks,
        attach_save, attach_path,
        ext_adopt, ext_list, ext_meta, ext_read, ext_write, ext_forget, ext_pin,
        ext_reveal, ext_open_default, ext_open_dialog, ext_relocate, assets_info,
        md_to_html, csv_parse, ext_highlight, ext_office_preview,
        tabs_save, tabs_list, ws_files, fs_recent, drop_probe,
        vault_pick, vault_add, vault_list, vault_remove, vault_children,
        vault_delete, ext_delete, ws_delete,
        search_query, ext_text_rebuild,
        db_list, db_create, db_rename, db_delete, db_load, db_export,
        field_create, field_update, field_delete, field_move, field_convert, view_update,
        row_list, row_create, row_update, row_patch, row_move, row_delete, rows_reorder,
        rows_delete, rows_patch,
        settings_get, settings_set, app_paths, mcp_status, update_check, update_download, update_last_result, update_mark_healthy, update_install, ai_settings_get, ai_settings_set,
        ai_chat, ai_cancel, ai_models, ai_models_probe, ai_task
    ]
}