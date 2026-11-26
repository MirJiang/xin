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
        }
    ])
}

fn call_tool(core: &Core, name: &str, args: &Value) -> Result<Value, String> {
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
        _ => Err(format!("unknown tool: {name}")),
    }
}

pub fn run_stdio(mut core: Core) {
    if core.ws.is_none() && core.cfg.workspace.is_none() {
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