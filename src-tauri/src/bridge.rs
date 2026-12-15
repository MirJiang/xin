//! Dev/web bridge: `xin.exe --bridge [port]` serves the same core over HTTP so the
//! frontend can run in a plain browser (CDP-testable) without Tauri IPC.
//! POST /cmd/<name> {args} -> {ok, value|error}; GET /events -> SSE (agent events).
use xin_core::agent_mcp;
use xin_core::analysis;
use xin_core::core::Core;
use xin_core::local_agent;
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

fn unique_root_folder(c: &Core, name: &str) -> String {
    let base = {
        let n = name.trim();
        if n.is_empty() { "项目" } else { n }
    };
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
            "default": xin_core::core::default_workspace().to_string_lossy(),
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
        "page_set_icon" => Ok(json!(c.page_set_icon(
            gi(args, "id").ok_or("id required")?,
            gs(args, "icon")
        )?)),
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
        "attach_save" => Ok(json!(c.attach_save(
            gs(args, "filename").unwrap_or("file"),
            gs(args, "data").ok_or("data required")?
        )?)),
        "attach_path" => Ok(json!(c.attach_path(gs(args, "rel").ok_or("rel required")?)?)),
        "ext_adopt" => {
            let paths: Vec<String> =
                serde_json::from_value(g(args, "paths").cloned().unwrap_or_else(|| json!([])))
                    .unwrap_or_default();
            Ok(json!(c.ext_adopt(&paths)?))
        }
        "ext_list" => Ok(json!(c.ext_list()?)),
        "ext_meta" => Ok(json!(c.ext_meta(gi(args, "id").ok_or("id required")?)?)),
        "ext_read" => Ok(json!(c.ext_read(gi(args, "id").ok_or("id required")?)?)),
        // 浏览器调试模式下链接由前端 window.open 直接打开，这里不再开系统程序
        "open_url" => Err("bridge 模式下链接由浏览器直接打开".into()),
        "ext_big_open" => Ok(json!(c.ext_big_open(gi(args, "id").ok_or("id required")?)?)),
        "ext_big_lines" => Ok(json!(c.ext_big_lines(
            gi(args, "id").ok_or("id required")?,
            gi(args, "start").ok_or("start required")?,
            gi(args, "count").ok_or("count required")?,
        )?)),
        "ext_big_write" => {
            let edits: Vec<xin_core::ext::BigLineEdit> = serde_json::from_value(g(args, "edits").cloned().unwrap_or_else(|| json!([]))).unwrap_or_default();
            Ok(json!(c.ext_big_write(gi(args, "id").ok_or("id required")?, &edits, gi(args, "expectMtime").ok_or("expectMtime required")?)?))
        }
        "ext_big_search" => Ok(json!(c.ext_big_search(
            gi(args, "id").ok_or("id required")?,
            gs(args, "query").ok_or("query required")?,
            gi(args, "limit").unwrap_or(100),
        )?)),
        "ext_write" => Ok(json!(c.ext_write(
            gi(args, "id").ok_or("id required")?,
            gs(args, "text").ok_or("text required")?,
            gs(args, "enc"),
            gs(args, "eol"),
            gi(args, "expectMtime").ok_or("expectMtime required")?,
            gs(args, "expectHash"),
        )?)),
        "ext_forget" => {
            c.ext_forget(gi(args, "id").ok_or("id required")?)?;
            Ok(Value::Null)
        }
        "ext_pin" => Ok(json!(c.ext_pin(
            gi(args, "id").ok_or("id required")?,
            g(args, "pinned").and_then(|v| v.as_bool()).unwrap_or(false),
        )?)),
        "ext_reveal" | "ext_open_default" => Err("bridge 模式下不启动系统窗口".into()),
        "ext_relocate" => Ok(json!(c.ext_relocate(
            gi(args, "id").ok_or("id required")?,
            gs(args, "path").ok_or("path required")?,
        )?)),        "ext_open_dialog" => Err("bridge 模式下没有系统对话框，请直接把路径传给 ext_adopt".into()),
        "assets_info" => Ok(match xin_core::assets::current() {
            Some((base, token)) => json!({ "base": base, "token": token }),
            None => Value::Null,
        }),
        "md_to_html" => Ok(json!(xin_core::preview::md_to_html(
            gs(args, "md").ok_or("md required")?
        ))),
        "csv_parse" => Ok(json!(xin_core::preview::csv_parse(
            gs(args, "text").ok_or("text required")?,
            5000,
            100
        ))),
        "ext_highlight" => Ok(json!(xin_core::preview::highlight(
            gs(args, "text").ok_or("text required")?,
            gs(args, "fmt").unwrap_or("")
        ))),
        "ext_office_preview" => {
            let p = c.ext_path(gi(args, "id").ok_or("id required")?)?;
            Ok(json!(crate::commands::read_office(&p)?))
        }
        "tabs_save" => {
            let tabs: Vec<xin_core::ext::OpenTab> =
                serde_json::from_value(g(args, "tabs").cloned().unwrap_or_else(|| json!([])))
                    .unwrap_or_default();
            c.tabs_save(&tabs)?;
            Ok(Value::Null)
        }
        "tabs_list" => Ok(json!(c.tabs_list()?)),
        "ws_files" => Ok(json!(c.ws_files(
            gi(args, "limit").unwrap_or(200).clamp(1, 1000) as usize
        )?)),
        "drop_probe" => {
            let paths: Vec<String> = args
                .get("paths")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            Ok(json!(xin_core::ext::probe_paths(&paths)))
        }        "fs_recent" => Ok(json!(xin_core::watcher::recent(
            gi(args, "since").unwrap_or(0),
            gi(args, "max").unwrap_or(128).clamp(1, 512) as usize
        ))),
        "vault_pick" => Err("bridge 模式下没有系统对话框；直接调用 vault_add 传路径".into()),
        "vault_add" => Ok(json!(c.vault_add(gs(args, "path").ok_or("path required")?)?)),
        "vault_list" => Ok(json!(c.vault_list()?)),
        "vault_remove" => {
            c.vault_remove(gi(args, "id").ok_or("id required")?)?;
            Ok(Value::Null)
        }
        "vault_children" => Ok(json!(c.vault_children(
            gs(args, "path").ok_or("path required")?,
            gi(args, "limit").unwrap_or(300).clamp(1, 2000) as usize
        )?)),
        "vault_delete" => {
            c.vault_delete(gs(args, "path").ok_or("path required")?)?;
            Ok(Value::Null)
        }
        "ext_delete" => {
            c.ext_delete(gi(args, "id").ok_or("id required")?)?;
            Ok(Value::Null)
        }
        "ws_delete" => {
            c.ws_delete(gs(args, "path").ok_or("path required")?)?;
            Ok(Value::Null)
        }
        "due_tasks" => Ok(json!(c.due_tasks()?)),
        "agent_catalog" => Ok(json!(local_agent::catalog())),
        "agent_discover" => {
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
        "agent_add" => {
            let info = local_agent::probe(gs(args, "path").ok_or("path required")?)?;
            c.cfg.agents.items.retain(|a| !a.path.eq_ignore_ascii_case(&info.path));
            c.cfg.agents.items.push(info.clone());
            if c.cfg.agents.default.is_empty() && info.chat {
                c.cfg.agents.default = info.id;
            }
            c.save_config()?;
            Ok(json!(c.cfg.agents))
        }
        "agent_remove" => {
            let id = gs(args, "id").ok_or("id required")?;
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
        "agent_set_default" => {
            let id = gs(args, "id").ok_or("id required")?;
            if !c.cfg.agents.items.iter().any(|a| a.id == id) {
                return Err(format!("agent {id} 不存在"));
            }
            c.cfg.agents.default = id.to_string();
            c.save_config()?;
            Ok(json!(c.cfg.agents))
        }
        "agent_models" => {
            let id = gs(args, "id").ok_or("id required")?;
            let a = c
                .cfg
                .agents
                .items
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .ok_or_else(|| format!("agent {id} 不存在"))?;
            drop(c);
            Ok(json!(local_agent::models_for(&a)?))
        }
        "agent_mcp_status" | "agent_mcp_install" | "agent_mcp_verify" | "agent_mcp_remove" => {
            let id = gs(args, "agentId").ok_or("agentId required")?;
            let a = c
                .cfg
                .agents
                .items
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .ok_or_else(|| format!("agent {id} 不存在"))?;
            Ok(match name {
                "agent_mcp_status" => agent_mcp::status(&a),
                "agent_mcp_install" => agent_mcp::install(&a)?,
                "agent_mcp_verify" => agent_mcp::verify(&a),
                _ => agent_mcp::remove(&a)?,
            })
        }
        "agent_chat" => {
            let agent_id = gs(args, "agentId").unwrap_or("");
            let agent = c
                .cfg
                .agents
                .items
                .iter()
                .find(|a| a.id == agent_id)
                .cloned()
                .or_else(|| c.cfg.agents.items.iter().find(|a| a.chat).cloned())
                .ok_or("还没有可用的本地 agent")?;
            let cwd = gs(args, "cwd")
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
                .or_else(|| c.cfg.workspace.clone())
                .ok_or("还没有打开工作区")?;
            let stream_id = gs(args, "streamId").ok_or("streamId required")?.to_string();
            let bus2 = bus.clone();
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
                let payload = json!({
                    "id": sid,
                    "sessionId": ev.session_id,
                    "delta": ev.text,
                    "text": ev.text,
                    "name": ev.name,
                    "detail": ev.detail,
                    "error": ev.error,
                    "cost": ev.cost,
                    "usage": ev.usage,
                });
                broadcast(&bus2, name, payload);
            });
            local_agent::start_turn(
                local_agent::TurnReq {
                    stream_id,
                    agent,
                    prompt: gs(args, "prompt").ok_or("prompt required")?.to_string(),
                    cwd,
                    resume: gs(args, "resume").map(|s| s.to_string()),
                    permission: gs(args, "permission").unwrap_or("doc").to_string(),
                    model: gs(args, "model").map(|s| s.to_string()),
                    with_mcp: g(args, "withMcp")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    context: g(args, "context")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default(),
                },
                emit,
            )?;
            Ok(Value::Null)
        }
        "agent_cancel" => {
            local_agent::cancel(gs(args, "streamId").ok_or("streamId required")?);
            Ok(Value::Null)
        }
        "agent_session_open" => Ok(c.agent_session_open(
            gi(args, "pageId"),
            gs(args, "agentId").ok_or("agentId required")?,
            gs(args, "cwd").unwrap_or(""),
            gs(args, "permission").unwrap_or("doc"),
        )?),
        "agent_session_get" => Ok(c.agent_session_get(gi(args, "id").ok_or("id required")?)?),
        "agent_session_new" => Ok(json!(c.agent_session_new(
            gi(args, "pageId"),
            gs(args, "agentId").ok_or("agentId required")?,
            gs(args, "cwd").unwrap_or(""),
            gs(args, "permission").unwrap_or("doc"),
            gs(args, "model"),
        )?)),
        "agent_session_set_external" => {
            c.agent_session_set_external(
                gi(args, "id").ok_or("id required")?,
                gs(args, "externalId").ok_or("externalId required")?,
                gs(args, "cwd").unwrap_or(""),
                gs(args, "permission").unwrap_or("doc"),
                gs(args, "model"),
            )?;
            Ok(Value::Null)
        }
        "agent_append" => {
            c.agent_append(
                gi(args, "sessionId").ok_or("sessionId required")?,
                gs(args, "role").ok_or("role required")?,
                gs(args, "content").ok_or("content required")?,
                gs(args, "meta"),
            )?;
            Ok(Value::Null)
        }
        "agent_sessions" => Ok(json!(c.agent_sessions(gs(args, "agentId"))?)),
        "agent_clear" => {
            c.agent_clear(gi(args, "sessionId").ok_or("sessionId required")?)?;
            Ok(Value::Null)
        }
        "project_list" => Ok(json!(analysis::list_projects(&c)?)),
        "project_add" => {
            let name = gs(args, "name").ok_or("name required")?;
            let roots: Vec<String> = g(args, "roots")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let folder_name = unique_root_folder(&c, name);
            let folder = c.folder_create(None, &folder_name)?;
            Ok(json!(analysis::create_project(
                &c,
                name,
                &roots,
                gs(args, "excludes").unwrap_or(""),
                gs(args, "brief").unwrap_or(""),
                folder.id
            )?))
        }
        "project_update" => Ok(json!(analysis::update_project(
            &c,
            gi(args, "id").ok_or("id required")?,
            gs(args, "name").ok_or("name required")?,
            gs(args, "brief").unwrap_or(""),
            gs(args, "excludes").unwrap_or("")
        )?)),
        "project_remove" => {
            analysis::remove_project(&c, gi(args, "id").ok_or("id required")?)?;
            Ok(Value::Null)
        }
        "analysis_latest_run" => Ok(json!(analysis::latest_run(
            &c,
            gi(args, "projectId").ok_or("projectId required")?
        )?)),
        "analysis_get_run" => Ok(json!(analysis::get_run(
            &c,
            gi(args, "runId").ok_or("runId required")?
        )?)),
        "analysis_pending_runs" => Ok(json!(analysis::pending_runs(
            &c,
            gi(args, "sessionId").ok_or("sessionId required")?
        )?)),
        "analysis_claim_runs" => Ok(json!(analysis::claim_runs(
            &c,
            gi(args, "sessionId").ok_or("sessionId required")?,
            gi(args, "since").ok_or("since required")?
        )?)),
        "analysis_confirm_modules" => Ok(json!(analysis::confirm_modules(
            &c,
            gi(args, "runId").ok_or("runId required")?,
            g(args, "modules").ok_or("modules required")?
        )?)),
        "analysis_project_docs" => Ok(json!(analysis::project_docs(
            &c,
            gi(args, "projectId").ok_or("projectId required")?
        )?)),
        "scan_project" => Ok(json!(analysis::scan_project(
            &c,
            gi(args, "projectId").ok_or("projectId required")?,
            g(args, "force").and_then(|v| v.as_bool()).unwrap_or(false)
        )?)),
        "propose_modules" => Ok(json!(analysis::propose_modules(
            &c,
            gi(args, "runId").ok_or("runId required")?,
            g(args, "modules").ok_or("modules required")?
        )?)),
        "save_module_analysis" => Ok(json!(analysis::save_analysis(
            &c,
            gi(args, "runId").ok_or("runId required")?,
            gs(args, "moduleKey").ok_or("moduleKey required")?,
            g(args, "analysis").ok_or("analysis required")?,
            g(args, "writeDoc").and_then(|v| v.as_bool()).unwrap_or(true)
        )?)),
        "write_project_doc" => Ok(json!(analysis::write_project_doc(
            &c,
            gi(args, "runId").ok_or("runId required")?,
            gs(args, "docKey").ok_or("docKey required")?,
            gs(args, "title").ok_or("title required")?,
            gs(args, "markdown").ok_or("markdown required")?,
            gi(args, "expectedRev"),
            g(args, "force").and_then(|v| v.as_bool()).unwrap_or(false)
        )?)),
        "get_analysis_status" => Ok(json!(analysis::status(
            &c,
            gi(args, "runId").ok_or("runId required")?
        )?)),

        "page_load" => {
            let (row, blocks, md) = c.page_load(gi(args, "id").ok_or("id required")?)?;
            Ok(json!({ "page": row, "blocks": blocks, "markdown": md }))
        }
        "page_rev" => {
            let p = c.page_get(gi(args, "id").ok_or("id required")?)?;
            Ok(json!({ "id": p.id, "rev": p.rev, "mtime": p.mtime }))
        }
        "page_save" => Ok(json!(c.page_save(
            gi(args, "id").ok_or("id required")?,
            g(args, "blocks").ok_or("blocks required")?,
            gi(args, "expectedRev").or_else(|| gi(args, "expected_rev"))
        )?)),
        "page_export_md" => Ok(json!(c.page_load(gi(args, "id").ok_or("id required")?)?.2)),
        "search_query" => {
            let folder_ids = g(args, "folderIds")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_i64()).collect::<Vec<_>>());
            Ok(json!(c.search(
                gs(args, "text").ok_or("text required")?,
                folder_ids.as_deref(),
                g(args, "limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize
            )?))
        }
        "ext_text_rebuild" => Ok(json!(c.rebuild_ext_text_cache()?)),
        "db_list" => Ok(json!(c.db_list()?)),
        "db_create" => Ok(json!(c.db_create(
            gs(args, "name").ok_or("name required")?,
            gi(args, "folderId")
        )?)),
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
        "app_paths" => Ok(xin_core::mcp_host::app_paths_value()),
        "mcp_status" => Ok(xin_core::mcp_host::mcp_status()),
        "update_check" => {
            let endpoint = xin_core::update::endpoint().ok_or("未配置更新源")?;
            let key = xin_core::update::public_key_b64().ok_or("未配置更新公钥")?;
            let info = rt.block_on(xin_core::update::check(&endpoint, &key))?;
            serde_json::to_value(info).map_err(|e| e.to_string())
        }
        "update_last_result" => Ok(xin_core::update::last_result().unwrap_or(Value::Null)),
        "update_mark_healthy" => Ok(json!(xin_core::update::mark_healthy()?)),
        // Browser mode mirrors the desktop two-step flow: this can download and stage, but
        // installing (replacing binaries + restarting) only happens in the desktop app.
        "update_download" | "update_install" => {
            let endpoint = xin_core::update::endpoint().ok_or("未配置更新源")?;
            let key = xin_core::update::public_key_b64().ok_or("未配置更新公钥")?;
            let staged = match gs(args, "version").and_then(xin_core::update::staged_update) {
                Some(staged) if name == "update_install" => staged,
                _ => {
                    drop(c);
                    rt.block_on(xin_core::update::download_and_stage_with(&endpoint, &key, |downloaded, total| {
                        let percent = if total == 0 { 0 } else { (downloaded * 100 / total).min(100) };
                        broadcast(bus, "update-progress", json!({
                            "phase": "downloading",
                            "downloaded": downloaded,
                            "total": total,
                            "percent": percent,
                        }));
                    }))?
                }
            };
            if name == "update_install" && std::env::var("XIN_UPDATE_DRY_RUN").as_deref() != Ok("1") {
                return Err("Web 模式不支持自动替换；请在桌面版中安装更新".into());
            }
            serde_json::to_value(staged).map_err(|e| e.to_string())
        }
        "settings_set" => {
            let cfg: xin_core::core::Config = serde_json::from_value(g(args, "config").cloned().ok_or("config required")?).map_err(|e| e.to_string())?;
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
