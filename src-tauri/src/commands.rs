//! Tauri commands (frontend <-> Rust), spec §6 MVP set.
use xin_core::agent_mcp;
use xin_core::analysis;
use xin_core::core::{Config, Core, FolderRow, PageRow};
use xin_core::local_agent;
use xin_core::search::Hit;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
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
pub fn db_set_favorite(ctx: Ctx, id: i64, favorite: bool) -> Result<(), String> {
    lock(&ctx)?.db_set_favorite(id, favorite)
}

#[tauri::command]
pub fn favorites_list(ctx: Ctx) -> Result<Vec<xin_core::core::NodeRef>, String> {
    lock(&ctx)?.favorites()
}

// ---------- database views ----------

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

// ---------- local agents (discovery + chat) ----------

#[tauri::command]
pub fn agent_catalog() -> Vec<local_agent::CatalogAgent> {
    local_agent::catalog()
}

#[tauri::command]
pub fn agent_discover(ctx: Ctx) -> Result<Value, String> {
    let mut c = lock(&ctx)?;
    let items = local_agent::discover(&c.cfg.agents.items);
    c.cfg.agents.items = items;
    if c.cfg.agents.default.is_empty() {
        if let Some(a) = c.cfg.agents.items.iter().find(|a| a.chat) {
            c.cfg.agents.default = a.id.clone();
        }
    }
    c.save_config()?;
    Ok(json!(c.cfg.agents))
}

#[tauri::command]
pub fn agent_add(ctx: Ctx, path: String) -> Result<Value, String> {
    let info = local_agent::probe(&path)?;
    let mut c = lock(&ctx)?;
    c.cfg.agents.items.retain(|a| !a.path.eq_ignore_ascii_case(&info.path));
    c.cfg.agents.items.push(info.clone());
    if c.cfg.agents.default.is_empty() && info.chat {
        c.cfg.agents.default = info.id.clone();
    }
    c.save_config()?;
    Ok(json!(c.cfg.agents))
}

#[tauri::command]
pub fn agent_remove(ctx: Ctx, id: String) -> Result<Value, String> {
    let mut c = lock(&ctx)?;
    c.cfg.agents.items.retain(|a| a.id != id);
    if c.cfg.agents.default == id {
        c.cfg.agents.default = c
            .cfg
            .agents
            .items
            .iter()
            .find(|a| a.chat)
            .map(|a| a.id.clone())
            .unwrap_or_default();
    }
    c.save_config()?;
    Ok(json!(c.cfg.agents))
}

#[tauri::command]
pub fn agent_set_default(ctx: Ctx, id: String) -> Result<Value, String> {
    let mut c = lock(&ctx)?;
    if !c.cfg.agents.items.iter().any(|a| a.id == id) {
        return Err(format!("agent {id} 不存在"));
    }
    c.cfg.agents.default = id;
    c.save_config()?;
    Ok(json!(c.cfg.agents))
}

#[tauri::command]
pub fn agent_models(ctx: Ctx, id: String) -> Result<Vec<String>, String> {
    let a = {
        let c = lock(&ctx)?;
        c.cfg
            .agents
            .items
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| format!("agent {id} 不存在"))?
    };
    local_agent::models_for(&a)
}

/// 设置 → 本地 Agent：这个 agent 的 xin MCP 现在是什么状态（只读配置，不起进程）。
#[tauri::command]
pub fn agent_mcp_status(ctx: Ctx, agent_id: String) -> Result<Value, String> {
    let agent = {
        let c = lock(&ctx)?;
        c.cfg
            .agents
            .items
            .iter()
            .find(|a| a.id == agent_id)
            .cloned()
            .ok_or_else(|| format!("agent {agent_id} 不存在"))?
    };
    Ok(agent_mcp::status(&agent))
}

/// 一键接入：写 agent 自己的 MCP 配置，然后立刻跑一遍校验（写完回读 + agent 自检 + MCP 握手）。
#[tauri::command]
pub async fn agent_mcp_install(ctx: Ctx<'_>, agent_id: String) -> Result<Value, String> {
    let agent = {
        let c = lock(&ctx)?;
        c.cfg
            .agents
            .items
            .iter()
            .find(|a| a.id == agent_id)
            .cloned()
            .ok_or_else(|| format!("agent {agent_id} 不存在"))?
    };
    tauri::async_runtime::spawn_blocking(move || agent_mcp::install(&agent))
        .await
        .map_err(|e| e.to_string())?
}

/// 重新校验：不改配置，只检查「配置里有 xin + agent 认到 + xin-mcp 能握手」。
#[tauri::command]
pub async fn agent_mcp_verify(ctx: Ctx<'_>, agent_id: String) -> Result<Value, String> {
    let agent = {
        let c = lock(&ctx)?;
        c.cfg
            .agents
            .items
            .iter()
            .find(|a| a.id == agent_id)
            .cloned()
            .ok_or_else(|| format!("agent {agent_id} 不存在"))?
    };
    tauri::async_runtime::spawn_blocking(move || Ok::<Value, String>(agent_mcp::verify(&agent)))
        .await
        .map_err(|e| e.to_string())?
}

/// 移除 xin MCP（不卸载 agent 本身）。
#[tauri::command]
pub async fn agent_mcp_remove(ctx: Ctx<'_>, agent_id: String) -> Result<Value, String> {
    let agent = {
        let c = lock(&ctx)?;
        c.cfg
            .agents
            .items
            .iter()
            .find(|a| a.id == agent_id)
            .cloned()
            .ok_or_else(|| format!("agent {agent_id} 不存在"))?
    };
    tauri::async_runtime::spawn_blocking(move || agent_mcp::remove(&agent))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn agent_chat(
    app: tauri::AppHandle,
    ctx: Ctx<'_>,
    stream_id: String,
    agent_id: String,
    prompt: String,
    cwd: String,
    resume: Option<String>,
    permission: String,
    model: Option<String>,
    with_mcp: Option<bool>,
    context: Option<Vec<String>>,
) -> Result<(), String> {
    let (agent, cwd) = {
        let c = lock(&ctx)?;
        let agent = c
            .cfg
            .agents
            .items
            .iter()
            .find(|a| a.id == agent_id)
            .cloned()
            .or_else(|| c.cfg.agents.items.iter().find(|a| a.chat).cloned())
            .ok_or_else(|| "还没有可用的本地 agent，请先在设置里发现/添加".to_string())?;
        let cwd = if cwd.trim().is_empty() {
            c.cfg
                .workspace
                .clone()
                .ok_or_else(|| "还没有打开工作区".to_string())?
        } else {
            cwd
        };
        (agent, cwd)
    };
    let app2 = app.clone();
    let sid = stream_id.clone();
    let emit: Arc<dyn Fn(local_agent::Event) + Send + Sync> = Arc::new(move |ev| {
        let name = match ev.kind.as_str() {
            "started" => "agent-started",
            "delta" => "agent-delta",
            "thinking" => "agent-thinking",
            "tool" => "agent-tool",
            "done" => "agent-done",
            _ => "agent-error",
        };
        let _ = app2.emit(
            name,
            json!({
                "id": sid,
                "sessionId": ev.session_id,
                "delta": ev.text,
                "text": ev.text,
                "name": ev.name,
                "detail": ev.detail,
                "error": ev.error,
                "cost": ev.cost,
                "usage": ev.usage,
            }),
        );
    });
    local_agent::start_turn(
        local_agent::TurnReq {
            stream_id,
            agent,
            prompt,
            cwd,
            resume,
            permission,
            model,
            with_mcp: with_mcp.unwrap_or(true),
            context: context.unwrap_or_default(),
        },
        emit,
    )
}

#[tauri::command]
pub fn agent_cancel(stream_id: String) -> Result<(), String> {
    local_agent::cancel(&stream_id);
    Ok(())
}

#[tauri::command]
pub fn agent_session_open(
    ctx: Ctx,
    page_id: Option<i64>,
    agent_id: String,
    cwd: String,
    permission: String,
) -> Result<Value, String> {
    lock(&ctx)?.agent_session_open(page_id, &agent_id, &cwd, &permission)
}

#[tauri::command]
pub fn agent_session_get(ctx: Ctx, id: i64) -> Result<Value, String> {
    lock(&ctx)?.agent_session_get(id)
}

#[tauri::command]
pub fn agent_session_new(
    ctx: Ctx,
    page_id: Option<i64>,
    agent_id: String,
    cwd: String,
    permission: String,
    model: Option<String>,
) -> Result<i64, String> {
    lock(&ctx)?.agent_session_new(page_id, &agent_id, &cwd, &permission, model.as_deref())
}

#[tauri::command]
pub fn agent_session_set_external(
    ctx: Ctx,
    id: i64,
    external_id: String,
    cwd: String,
    permission: String,
    model: Option<String>,
) -> Result<(), String> {
    lock(&ctx)?.agent_session_set_external(id, &external_id, &cwd, &permission, model.as_deref())
}

#[tauri::command]
pub fn agent_append(
    ctx: Ctx,
    session_id: i64,
    role: String,
    content: String,
    meta: Option<String>,
) -> Result<(), String> {
    lock(&ctx)?.agent_append(session_id, &role, &content, meta.as_deref())
}

#[tauri::command]
pub fn agent_sessions(ctx: Ctx, agent_id: Option<String>) -> Result<Vec<Value>, String> {
    lock(&ctx)?.agent_sessions(agent_id.as_deref())
}

#[tauri::command]
pub fn agent_clear(ctx: Ctx, session_id: i64) -> Result<(), String> {
    lock(&ctx)?.agent_clear(session_id)
}

// ---------- projects + project analysis ----------

fn unique_root_folder(c: &Core, name: &str) -> String {
    let base = name.trim();
    let base = if base.is_empty() { "项目" } else { base };
    let folders = c.folder_list().unwrap_or_default();
    let names: std::collections::HashSet<&str> = folders
        .iter()
        .filter(|f| f.parent_id.is_none())
        .map(|f| f.name.as_str())
        .collect();
    if !names.contains(base) {
        return base.to_string();
    }
    for n in 2..1000 {
        let cand = format!("{base} {n}");
        if !names.contains(cand.as_str()) {
            return cand;
        }
    }
    format!("{base} 2")
}

#[tauri::command]
pub fn project_list(ctx: Ctx) -> Result<Vec<Value>, String> {
    let c = lock(&ctx)?;
    analysis::list_projects(&c)
}

#[tauri::command]
pub fn project_add(
    ctx: Ctx,
    name: String,
    roots: Vec<String>,
    excludes: String,
    brief: String,
) -> Result<Value, String> {
    let c = lock(&ctx)?;
    let folder_name = unique_root_folder(&c, &name);
    let folder = c.folder_create(None, &folder_name)?;
    analysis::create_project(&c, &name, &roots, &excludes, &brief, folder.id)
}

#[tauri::command]
pub fn project_update(
    ctx: Ctx,
    id: i64,
    name: String,
    excludes: String,
    brief: String,
) -> Result<Value, String> {
    let c = lock(&ctx)?;
    analysis::update_project(&c, id, &name, &brief, &excludes)
}

#[tauri::command]
pub fn project_remove(ctx: Ctx, id: i64) -> Result<(), String> {
    let c = lock(&ctx)?;
    analysis::remove_project(&c, id)
}

#[tauri::command]
pub fn analysis_latest_run(ctx: Ctx, project_id: i64) -> Result<Option<Value>, String> {
    let c = lock(&ctx)?;
    analysis::latest_run(&c, project_id)
}

#[tauri::command]
pub fn analysis_get_run(ctx: Ctx, run_id: i64) -> Result<Value, String> {
    let c = lock(&ctx)?;
    analysis::get_run(&c, run_id)
}

/// 某个对话会话的待确认提案（卡片只属于发起它的会话，新会话不会看到旧卡片）。
#[tauri::command]
pub fn analysis_pending_runs(ctx: Ctx, session_id: i64) -> Result<Vec<Value>, String> {
    let c = lock(&ctx)?;
    analysis::pending_runs(&c, session_id)
}

/// 本轮对话里 agent 调过 scan/propose 之后，把新产生的 pending 提案归到当前会话。
#[tauri::command]
pub fn analysis_claim_runs(ctx: Ctx, session_id: i64, since: i64) -> Result<usize, String> {
    let c = lock(&ctx)?;
    analysis::claim_runs(&c, session_id, since)
}

#[tauri::command]
pub fn analysis_confirm_modules(ctx: Ctx, run_id: i64, modules: Value) -> Result<Value, String> {
    let c = lock(&ctx)?;
    analysis::confirm_modules(&c, run_id, &modules)
}

#[tauri::command]
pub fn analysis_project_docs(ctx: Ctx, project_id: i64) -> Result<Vec<Value>, String> {
    let c = lock(&ctx)?;
    analysis::project_docs(&c, project_id)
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

/// 用系统浏览器打开文档里的链接（只放行 http / https / mailto）。
/// 文档预览里只有 Ctrl+点击才会调到这里，从不让应用窗口自己跳转。
#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    let safe = xin_core::preview::external_url(&url)?;
    crate::dialog::open_url(&safe)
}

/// 大文件只读打开：返回总行数 / 编码 / 换行符（不读全文）
#[tauri::command]
pub fn ext_big_open(ctx: Ctx, id: i64) -> Result<xin_core::ext::BigFileInfo, String> {
    lock(&ctx)?.ext_big_open(id)
}

/// 大文件按 0 基行号取一批行（虚拟滚动按可视区要）
#[tauri::command]
pub fn ext_big_lines(
    ctx: Ctx,
    id: i64,
    start: i64,
    count: i64,
) -> Result<xin_core::ext::BigFileLines, String> {
    lock(&ctx)?.ext_big_lines(id, start, count)
}

#[tauri::command]
pub fn ext_big_write(
    ctx: Ctx,
    id: i64,
    edits: Vec<xin_core::ext::BigLineEdit>,
    expect_mtime: i64,
) -> Result<xin_core::ext::WriteOut, String> {
    lock(&ctx)?.ext_big_write(id, &edits, expect_mtime)
}

#[tauri::command]
pub fn ext_big_search(ctx: Ctx, id: i64, query: String, limit: Option<i64>) -> Result<Vec<xin_core::ext::BigSearchHit>, String> {
    lock(&ctx)?.ext_big_search(id, &query, limit.unwrap_or(100))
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

/// Office 富内容只读预览（docx/xlsx/pptx：链接、图片、表格、合并单元格及常用格式）。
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
        page_set_icon, page_set_favorite, db_set_favorite,
        favorites_list,
        view_create, view_delete,
        agent_discover, agent_add, agent_remove, agent_set_default, agent_chat, agent_cancel,
        agent_models, agent_catalog,        agent_session_open, agent_session_get, agent_session_new, agent_session_set_external,
        agent_mcp_status, agent_mcp_install, agent_mcp_verify, agent_mcp_remove,
        agent_append, agent_sessions, agent_clear,
        project_list, project_add, project_update, project_remove,
        analysis_latest_run, analysis_get_run, analysis_confirm_modules, analysis_project_docs,
        analysis_pending_runs, analysis_claim_runs,
        due_tasks,
        attach_save, attach_path,
        ext_adopt, ext_list, ext_meta, ext_read, ext_write, ext_forget, ext_pin,
        ext_big_open, ext_big_lines, ext_big_write, ext_big_search, open_url,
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
        settings_get, settings_set, app_paths, mcp_status, update_check, update_download, update_last_result, update_mark_healthy, update_install
    ]
}
