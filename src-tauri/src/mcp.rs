//! MCP stdio server (JSON-RPC 2.0): `xin.exe --mcp`.
//! Tools: list_pages / read_page / create_page / update_page / search (spec §6).
use crate::core::Core;
use crate::md;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn tools() -> Value {
    json!([
        {
            "name": "list_pages",
            "description": "列出工作区页面（可按文件夹过滤），按最近修改排序",
            "inputSchema": { "type": "object", "properties": { "folder_id": { "type": "integer" } } }
        },
        {
            "name": "read_page",
            "description": "读取页面：markdown 镜像 + BlockNote blocks JSON（sidecar 为权威）",
            "inputSchema": { "type": "object", "properties": { "id": { "type": "integer" } }, "required": ["id"] }
        },
        {
            "name": "create_page",
            "description": "新建页面（markdown 内容会被转换为块）",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "folder_id": { "type": "integer" },
                    "markdown": { "type": "string" }
                },
                "required": ["title"]
            }
        },
        {
            "name": "update_page",
            "description": "更新页面内容：传 markdown 或 blocks JSON（二选一）",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "markdown": { "type": "string" },
                    "blocks": { "type": "array" }
                },
                "required": ["id"]
            }
        },
        {
            "name": "search",
            "description": "全文搜索（中文友好），返回 id/title/snippet",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" }, "limit": { "type": "integer" } },
                "required": ["query"]
            }
        },
        {
            "name": "db_list",
            "description": "列出数据库域（表格/看板）及其字段与行数",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_tasks",
            "description": "列出任务（默认『任务』库；可用 status 过滤状态名）",
            "inputSchema": {
                "type": "object",
                "properties": { "db_id": { "type": "integer" }, "status": { "type": "string" } }
            }
        },
        {
            "name": "create_task",
            "description": "新建任务。字段用人类可读名作文档 key（如 名称/状态/负责人/优先级/截止日期/已完成），也可用数字字段 id",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "db_id": { "type": "integer" },
                    "fields": { "type": "object", "description": "如 {\"名称\":\"写报告\",\"状态\":\"进行中\"}" }
                },
                "required": ["fields"]
            }
        },
        {
            "name": "update_task",
            "description": "更新任务字段（部分更新），或传 delete=true 删除",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "row_id": { "type": "integer" },
                    "fields": { "type": "object" },
                    "delete": { "type": "boolean" }
                },
                "required": ["row_id"]
            }
        },
        {
            "name": "mcp_permissions_get",
            "description": "查询当前 MCP 权限设置（启用/级别/逐工具开关/审批）",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_pending",
            "description": "列出等待人工审批的写入操作",
            "inputSchema": { "type": "object", "properties": { "status": { "type": "string" } } }
        }
    ])
}

/// Map agent-friendly field names to field ids; unknown keys are kept as-is.
fn resolve_task_fields(core: &Core, db_id: i64, fields: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    if let Some(obj) = fields.as_object() {
        for (k, v) in obj {
            match core.resolve_field(db_id, k)? {
                Some(fid) => {
                    out.insert(fid.to_string(), v.clone());
                }
                None => {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
    }
    Ok(Value::Object(out))
}

/// Executes a tool that a human already approved (bypasses policy/approval gates on purpose,
/// because the queue entry itself was authorized by the same settings that queued it).
pub fn run_tool_approved(core: &Core, name: &str, args: &Value) -> Result<Value, String> {
    dispatch(core, name, args)
}

fn call_tool(core: &Core, name: &str, args: &Value) -> Result<Value, String> {
    if core.ws.is_none() {
        if let Some(err) = &core.load_error {
            return Err(err.clone());
        }
        if let Some(missing) = &core.missing_ws {
            return Err(format!(
                "workspace not found: {missing} — fix config.json (workspace) or open a workspace in the app first"
            ));
        }
        return Err("no workspace open — set one in the app first".into());
    }
    // permission gate: coarse policy + per-tool overrides
    core.check_mcp_permission(name)?;
    // approval gate: write/destructive operations can be queued for a human
    if core.mcp_approval_on() && Core::tool_kind(name) != "read" && name != "list_pending" {
        let id = core.mcp_queue(name, args)?;
        return Ok(json!({
            "queued": true,
            "pending_id": id,
            "message": format!("写入操作「{name}」已进入待审批队列（#{id}），需在 Xin 设置 → MCP 权限 中批准后才会生效"),
        }));
    }
    dispatch(core, name, args)
}

fn dispatch(core: &Core, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "list_pages" => {
            let mut pages = core.page_list()?;
            if let Some(f) = args.get("folder_id").and_then(|v| v.as_i64()) {
                pages.retain(|p| p.folder_id == Some(f));
            }
            Ok(json!(pages))
        }
        "read_page" => {
            let id = args.get("id").and_then(|v| v.as_i64()).ok_or("id required")?;
            let (row, blocks, md_text) = core.page_load(id)?;
            Ok(json!({ "page": row, "markdown": md_text, "blocks": blocks }))
        }
        "create_page" => {
            let title = args.get("title").and_then(|v| v.as_str()).ok_or("title required")?;
            let folder = args.get("folder_id").and_then(|v| v.as_i64());
            let blocks = args.get("markdown").and_then(|v| v.as_str()).map(md::md_to_blocks);
            Ok(json!(core.page_create(folder, title, blocks)?))
        }
        "update_page" => {
            let id = args.get("id").and_then(|v| v.as_i64()).ok_or("id required")?;
            let blocks = if let Some(b) = args.get("blocks") {
                b.clone()
            } else if let Some(m) = args.get("markdown").and_then(|v| v.as_str()) {
                md::md_to_blocks(m)
            } else {
                return Err("markdown or blocks required".into());
            };
            Ok(json!(core.page_save(id, &blocks)?))
        }
        "search" => {
            let q = args.get("query").and_then(|v| v.as_str()).ok_or("query required")?;
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
            let s = core.search.as_ref().ok_or("no workspace open")?;
            Ok(json!(s.query(q, limit)?))
        }
        "db_list" => Ok(json!(core.db_list()?)),
        "list_tasks" => {
            let db_id = match args.get("db_id").and_then(|v| v.as_i64()) {
                Some(id) => id,
                None => core.task_db()?,
            };
            let meta = core.db_get(db_id)?;
            let mut rows = core.row_list(db_id)?;
            if let Some(status) = args.get("status").and_then(|v| v.as_str()) {
                let status_field = meta.fields.iter().find(|f| f.ty == "select").map(|f| f.id.to_string());
                if let Some(fid) = status_field {
                    rows.retain(|r| {
                        let v = &r.data[&fid];
                        match v {
                            Value::String(s) => s == status,
                            Value::Array(a) => a.iter().any(|x| x.as_str() == Some(status)),
                            _ => false,
                        }
                    });
                }
            }
            Ok(json!({ "database": meta, "rows": rows }))
        }
        "create_task" => {
            let db_id = match args.get("db_id").and_then(|v| v.as_i64()) {
                Some(id) => id,
                None => core.task_db()?,
            };
            let fields = args.get("fields").ok_or("fields required")?;
            let data = resolve_task_fields(core, db_id, fields)?;
            Ok(json!(core.row_create(db_id, Some(data))?))
        }
        "update_task" => {
            let row_id = args.get("row_id").and_then(|v| v.as_i64()).ok_or("row_id required")?;
            if args.get("delete").and_then(|v| v.as_bool()).unwrap_or(false) {
                core.row_delete(row_id)?;
                return Ok(json!({ "deleted": row_id }));
            }
            let row = core.row_get(row_id)?;
            let db_id = row.database_id;
            let fields = args.get("fields").ok_or("fields required")?;
            let patch = resolve_task_fields(core, db_id, fields)?;
            Ok(json!(core.row_patch(row_id, patch)?))
        }
        "mcp_permissions_get" => Ok(json!(core.cfg.mcp)),
        "list_pending" => {
            let mut items = core.mcp_pending_list()?;
            if let Some(st) = args.get("status").and_then(|v| v.as_str()) {
                items.retain(|i| i["status"].as_str() == Some(st));
            }
            Ok(json!(items))
        }
        _ => Err(format!("unknown tool: {name}")),
    }
}

pub fn run_stdio(mut core: Core) {
    // Never silently open an unrelated workspace: if the configured one is missing, surface it
    // on every tool call instead of mixing agent writes into the user's default workspace.
    if core.ws.is_none() && core.cfg.workspace.is_none() && core.missing_ws.is_none() {
        let _ = core.open_workspace(crate::core::default_workspace());
    }
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => Ok(json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "xin", "version": env!("CARGO_PKG_VERSION") }
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or(json!({}));
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match call_tool(&core, name, &args) {
                    Ok(v) => Ok(json!({ "content": [{ "type": "text", "text": serde_json::to_string(&v).unwrap() }] })),
                    Err(e) => Ok(json!({ "content": [{ "type": "text", "text": e }], "isError": true })),
                }
            }
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        // notifications (no id) get no response
        let Some(id) = id else { continue };
        let resp = match result {
            Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }),
            Err((code, msg)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } }),
        };
        let _ = writeln!(stdout, "{}", resp);
        let _ = stdout.flush();
    }
}