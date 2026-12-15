//! MCP stdio server (JSON-RPC 2.0).
//! Runs in the standalone `xin-mcp` binary; the desktop shell keeps `--mcp` only as a
//! backwards-compatible fallback. Tools: pages / search / database domain / status.
use crate::analysis;
use crate::core::Core;
use crate::mcp_host::build_id;
use crate::md;
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};

fn server_version() -> String {
    format!("{}+{}", env!("CARGO_PKG_VERSION"), build_id())
}

/// What the standalone binary should do before touching core/config state.
///
/// `--version` must stay side-effect free: probes run it against binaries whose
/// workspace may be in use, and `Core::load()` would open/migrate/purge it.
#[derive(Debug, PartialEq, Eq)]
pub enum StartupAction {
    Version,
    Serve,
}

pub fn startup_action(args: &[String]) -> StartupAction {
    if args.iter().any(|a| a == "--version" || a == "-V") {
        StartupAction::Version
    } else {
        StartupAction::Serve
    }
}

fn read_tool(name: &str, description: &str, schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
        "annotations": { "readOnlyHint": true, "openWorldHint": false }
    })
}

fn tools() -> Value {
    json!([
        read_tool(
            "list_pages",
            "列出工作区页面（可按文件夹过滤），按最近修改排序；默认最多 200 条",
            json!({ "type": "object", "properties": {
                "folder_id": { "type": "integer" },
                "limit": { "type": "integer", "description": "默认 200，上限 1000" },
                "offset": { "type": "integer" }
            }})
        ),
        read_tool(
            "list_folders",
            "列出文件夹树（id / parent_id / name），用于给 create_page 传 folder_id",
            json!({ "type": "object", "properties": {} })
        ),
        read_tool(
            "read_page",
            "读取页面：Markdown 正文 + 从正文生成的 BlockNote blocks JSON + 当前 rev",
            json!({ "type": "object", "properties": {
                "id": { "type": "integer" },
                "max_chars": { "type": "integer", "description": "markdown 截断长度，默认 100000" }
            }, "required": ["id"] })
        ),
        {
            "name": "create_page",
            "description": "新建页面（markdown 内容会被转换为块；适合纯文本/Markdown 新页）",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "folder_id": { "type": "integer" },
                    "markdown": { "type": "string" }
                },
                "required": ["title"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        },
        {
            "name": "update_page",
            "description": "更新页面内容：blocks（最保真）或 markdown（支持标题/粗斜体/删除线/行内码/链接/嵌套列表/任务列表/引用/代码块/图片；仍是整页替换）。传 expected_rev 可避免覆盖他人编辑",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "markdown": { "type": "string" },
                    "blocks": { "type": "array" },
                    "expected_rev": { "type": "integer", "description": "read_page 返回的 rev；不匹配则拒绝写入" }
                },
                "required": ["id"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        },
        read_tool(
            "search",
            "全文搜索（中文友好），返回 id/title/snippet；默认 20 条，上限 50",
            json!({ "type": "object", "properties": {
                "query": { "type": "string" },
                "limit": { "type": "integer" }
            }, "required": ["query"] })
        ),
        read_tool(
            "db_list",
            "列出数据库域（表格/看板）及其字段与行数",
            json!({ "type": "object", "properties": {} })
        ),
        read_tool(
            "ext_list",
            "列出用户接进应用的外部文件（原地打开，不复制）：id/名称/绝对路径/类型/大小/mtime/missing。只是引用，不读取内容",
            json!({ "type": "object", "properties": {
                "kind": { "type": "string", "description": "可选：按类型过滤（text/md/table/pdf/image/audio/video/office/unknown）" }
            }})
        ),
        read_tool(
            "ext_read",
            "读取某个已接入外部文件的文本（自动识别 UTF-8/GB18030 与换行符）。只对文本类有效；二进制/PDF/Office 请用应用内预览",
            json!({ "type": "object", "properties": {
                "id": { "type": "integer" },
                "max_chars": { "type": "integer", "description": "截断长度，默认 100000" }
            }, "required": ["id"] })
        ),
        read_tool(
            "list_tasks",
            "列出任务（默认『任务』库；可用 status 过滤状态名）；默认 100 条，上限 1000",
            json!({ "type": "object", "properties": {
                "db_id": { "type": "integer" },
                "status": { "type": "string" },
                "limit": { "type": "integer" }
            }})
        ),
        {
            "name": "create_task",
            "description": "新建任务。字段用人类可读名作文档 key（如 名称/状态/负责人/优先级/截止日期/已完成），也可用数字字段 id；未知字段会被拒绝",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "db_id": { "type": "integer" },
                    "fields": { "type": "object", "description": "如 {\"名称\":\"写报告\",\"状态\":\"进行中\"}" }
                },
                "required": ["fields"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        },
        {
            "name": "update_task",
            "description": "更新任务字段（部分更新）。delete=true 已废弃：请用 delete_task，且只有『全部』权限允许",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "row_id": { "type": "integer" },
                    "fields": { "type": "object" },
                    "delete": { "type": "boolean" }
                },
                "required": ["row_id"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        },
        {
            "name": "delete_task",
            "description": "永久删除任务（不可恢复，需要『全部』权限）",
            "inputSchema": {
                "type": "object",
                "properties": { "row_id": { "type": "integer" } },
                "required": ["row_id"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true }
        },
        read_tool(
            "mcp_permissions_get",
            "查询当前 MCP 权限设置（启用/级别/逐工具开关）；每次调用都会重读 config",
            json!({ "type": "object", "properties": {} })
        ),
        read_tool(
            "server_status",
            "当前 MCP 进程状态：构建、工作区、策略、可执行文件、pid",
            json!({ "type": "object", "properties": {} })
        ),
        read_tool(
            "list_projects",
            "列出 Xin 里登记的待分析项目（id/name/roots/folder/最近 run）",
            json!({ "type": "object", "properties": {} })
        ),
        {
            "name": "scan_project",
            "description": "确定性扫描项目的源码目录，返回 run_id 和候选模块（文件数/入口/样例）。已有等待确认的 run 默认复用",
            "inputSchema": { "type": "object", "properties": {
                "project_id": { "type": "integer" },
                "force": { "type": "boolean", "description": "为 true 时新建 run，不复用 pending" }
            }, "required": ["project_id"] },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        },
        {
            "name": "propose_modules",
            "description": "把确定性候选归并成业务模块（名称/说明/路径/置信度）。提交后请在对话里把清单发给用户看、问要不要调整；用户改主意可以再次调用覆盖提案；用户明确同意后再调用 confirm_modules。不要自己确认",
            "inputSchema": { "type": "object", "properties": {
                "run_id": { "type": "integer" },
                "modules": { "type": "array", "items": { "type": "object", "properties": {
                    "key": { "type": "string" },
                    "name": { "type": "string", "description": "中文业务名，如「登录鉴权」「订单创建」" },
                    "description": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" } },
                    "confidence": { "type": "string" }
                }, "required": ["key", "name"] } }
            }, "required": ["run_id", "modules"] },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        },
        {
            "name": "confirm_modules",
            "description": "用户在上面的对话里明确同意模块范围后才调用（不要自己决定；用户没同意时不要调用）。modules 只传用户改过的项（key + include/name），没提到的默认保留；调用前先把最终模块清单发给用户看。如果 run 已经是 running（用户可能直接点了 Xin 对话里的确认卡片），不要重复确认，直接用 get_module_map 继续",
            "inputSchema": { "type": "object", "properties": {
                "run_id": { "type": "integer" },
                "modules": { "type": "array", "items": { "type": "object", "properties": {
                    "key": { "type": "string" },
                    "name": { "type": "string" },
                    "include": { "type": "boolean" }
                }, "required": ["key"] } }
            }, "required": ["run_id"] },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        },
        read_tool(
            "get_module_map",
            "读取 run 的模块地图和确认状态；review_required=true 时说明用户还没在对话里确认，不要继续分析，先和用户对齐模块范围",
            json!({ "type": "object", "properties": { "run_id": { "type": "integer" } }, "required": ["run_id"] })
        ),
        {
            "name": "save_module_analysis",
            "description": "保存单个已确认模块的结构化分析（规则必须带 path/line 证据，证据仅后台校验），默认同时写纯中文业务文档，不展示代码位置、接口或数据表等实现细节。未确认的模块会被拒绝",
            "inputSchema": { "type": "object", "properties": {
                "run_id": { "type": "integer" },
                "module_key": { "type": "string" },
                "analysis": { "type": "object" },
                "write_doc": { "type": "boolean", "description": "默认 true；false 只存分析" }
            }, "required": ["run_id", "module_key", "analysis"] },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        },
        {
            "name": "write_project_doc",
            "description": "把一篇 Markdown 写入项目文档目录（按 doc_key 幂等更新；用户改过的页面会返回 DOC_CONFLICT，除非 force）",
            "inputSchema": { "type": "object", "properties": {
                "run_id": { "type": "integer" },
                "doc_key": { "type": "string", "description": "如 overview / glossary / flow/order-submit" },
                "title": { "type": "string" },
                "markdown": { "type": "string" },
                "expected_rev": { "type": "integer" },
                "force": { "type": "boolean" }
            }, "required": ["run_id", "doc_key", "title", "markdown"] },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        },
        read_tool(
            "get_analysis_status",
            "查看分析进度：模块总数/已分析/文档数/证据警告/下一步建议",
            json!({ "type": "object", "properties": { "run_id": { "type": "integer" } }, "required": ["run_id"] })
        )
    ])
}

/// Map agent-friendly field names to field ids; unknown keys are rejected with the valid list.
fn resolve_task_fields(core: &Core, db_id: i64, fields: &Value) -> Result<Value, String> {
    let obj = fields
        .as_object()
        .ok_or("fields must be an object")?;
    let meta = core.db_get(db_id)?;
    let valid = meta
        .fields
        .iter()
        .map(|f| format!("{}（id {}）", f.name, f.id))
        .collect::<Vec<_>>()
        .join("、");
    let mut out = Map::new();
    for (k, v) in obj {
        // Numeric keys are raw field ids (legacy agent convention).
        if let Ok(fid) = k.parse::<i64>() {
            if meta.fields.iter().any(|f| f.id == fid) {
                out.insert(fid.to_string(), v.clone());
                continue;
            }
        }
        match core.resolve_field(db_id, k)? {
            Some(fid) => {
                out.insert(fid.to_string(), v.clone());
            }
            None => {
                return Err(format!(
                    "未知任务字段「{k}」；可用字段：{valid}"
                ));
            }
        }
    }
    Ok(Value::Object(out))
}

fn tool_ok(value: Value) -> Value {
    json!({ "content": [{ "type": "text", "text": serde_json::to_string(&value).unwrap_or_default() }] })
}

fn tool_error(message: String) -> Value {
    json!({ "content": [{ "type": "text", "text": message }], "isError": true })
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
    // delete via update_task is legacy; keep it gated like the explicit delete_task tool.
    if name == "update_task"
        && args.get("delete").and_then(|v| v.as_bool()).unwrap_or(false)
        && core.cfg.mcp.policy != "all"
    {
        return Err(
            "永久删除需要「全部」权限；请改用 delete_task 工具，或在设置 → MCP 权限 放宽".into(),
        );
    }
    // permission gate: coarse policy + per-tool overrides. Allowed means allowed: no approval queue.
    core.check_mcp_permission(name)?;
    dispatch(core, name, args)
}

fn dispatch(core: &Core, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "list_pages" => {
            let mut pages = core.page_list()?;
            if let Some(f) = args.get("folder_id").and_then(|v| v.as_i64()) {
                pages.retain(|p| p.folder_id == Some(f));
            }
            let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .clamp(1, 1000) as usize;
            Ok(json!(pages.into_iter().skip(offset).take(limit).collect::<Vec<_>>()))
        }
        "list_folders" => Ok(json!(core.folder_list()?)),
        "read_page" => {
            let id = args.get("id").and_then(|v| v.as_i64()).ok_or("id required")?;
            let (row, blocks, md_text) = core.page_load(id)?;
            let max_chars = args
                .get("max_chars")
                .and_then(|v| v.as_u64())
                .unwrap_or(100_000)
                .clamp(1_000, 500_000) as usize;
            let (markdown, truncated) = if md_text.chars().count() > max_chars {
                (md_text.chars().take(max_chars).collect::<String>(), true)
            } else {
                (md_text, false)
            };
            Ok(json!({ "page": row, "markdown": markdown, "blocks": blocks, "truncated": truncated }))
        }
        "create_page" => {
            let title = args.get("title").and_then(|v| v.as_str()).ok_or("title required")?;
            let folder = args.get("folder_id").and_then(|v| v.as_i64());
            let blocks = args.get("markdown").and_then(|v| v.as_str()).map(md::md_to_blocks);
            Ok(json!(core.page_create(folder, title, blocks)?))
        }
        "update_page" => {
            let id = args.get("id").and_then(|v| v.as_i64()).ok_or("id required")?;
            let expected = args
                .get("expected_rev")
                .or_else(|| args.get("expectedRev"))
                .and_then(|v| v.as_i64());
            let blocks = if let Some(b) = args.get("blocks") {
                b.clone()
            } else if let Some(m) = args.get("markdown").and_then(|v| v.as_str()) {
                md::md_to_blocks(m)
            } else {
                return Err("markdown or blocks required".into());
            };
            Ok(json!(core.page_save(id, &blocks, expected)?))
        }
        "search" => {
            let q = args.get("query").and_then(|v| v.as_str()).ok_or("query required")?;
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(20)
                .clamp(1, 50) as usize;
            Ok(json!(core.search(q, None, limit)?))
        }
        "db_list" => Ok(json!(core.db_list()?)),
        // 外部文件（原地打开的文件）：只读，让 agent 能读用户明确"接进来"的那些文件。
        // 注意：这里只暴露 ext_file 表里已有的记录，不接受任意路径。
        "ext_list" => {
            let mut files = core.ext_list()?;
            if let Some(k) = args.get("kind").and_then(|v| v.as_str()) {
                files.retain(|f| f.kind == k);
            }
            Ok(json!(files))
        }
        "ext_read" => {
            let id = args.get("id").and_then(|v| v.as_i64()).ok_or("id required")?;
            let max_chars = args
                .get("max_chars")
                .and_then(|v| v.as_u64())
                .unwrap_or(100_000)
                .clamp(1_000, 500_000) as usize;
            let t = core.ext_read(id)?;
            let (text, truncated) = if t.text.chars().count() > max_chars {
                (t.text.chars().take(max_chars).collect::<String>(), true)
            } else {
                (t.text, false)
            };
            let meta = core.ext_meta(id)?;
            Ok(json!({
                "file": meta,
                "text": text,
                "enc": t.enc,
                "eol": t.eol,
                "truncated": truncated
            }))
        }
        "list_tasks" => {
            let db_id = match args.get("db_id").and_then(|v| v.as_i64()) {
                Some(id) => id,
                None => core.task_db()?,
            };
            let meta = core.db_get(db_id)?;
            let mut rows = core.row_list(db_id)?;
            if let Some(status) = args.get("status").and_then(|v| v.as_str()) {
                let status_field = meta
                    .fields
                    .iter()
                    .find(|f| f.name == "状态" && f.ty == "select")
                    .or_else(|| meta.fields.iter().find(|f| f.ty == "select"))
                    .map(|f| f.id.to_string())
                    .ok_or("该数据库没有 select 字段，无法按状态过滤")?;
                rows.retain(|r| {
                    let v = &r.data[&status_field];
                    match v {
                        Value::String(s) => s == status,
                        Value::Array(a) => a.iter().any(|x| x.as_str() == Some(status)),
                        _ => false,
                    }
                });
            }
            let total = rows.len();
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(100)
                .clamp(1, 1000) as usize;
            let truncated = rows.len() > limit;
            rows.truncate(limit);
            Ok(json!({ "database": meta, "rows": rows, "total": total, "truncated": truncated }))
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
        "delete_task" => {
            let row_id = args.get("row_id").and_then(|v| v.as_i64()).ok_or("row_id required")?;
            core.row_delete(row_id)?;
            Ok(json!({ "deleted": row_id }))
        }
        "mcp_permissions_get" => Ok(json!(core.cfg.mcp)),
        "server_status" => {
            let exe = std::env::current_exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            Ok(json!({
                "name": "xin",
                "version": env!("CARGO_PKG_VERSION"),
                "build": build_id(),
                "pid": std::process::id(),
                "exe": exe,
                "config": core.cfg_path.to_string_lossy(),
                "workspace": core.ws.as_ref().map(|p| p.to_string_lossy().to_string()),
                "missing_workspace": core.missing_ws,
                "load_error": core.load_error,
                "policy": core.cfg.mcp,
                "tools": tools().as_array().map(|a| a.len()).unwrap_or(0)
            }))
        }
        "list_projects" => Ok(json!(analysis::list_projects(core)?)),
        "scan_project" => Ok(analysis::scan_project(
            core,
            args.get("project_id").and_then(|v| v.as_i64()).ok_or("project_id required")?,
            args.get("force").and_then(|v| v.as_bool()).unwrap_or(false),
        )?),
        "propose_modules" => Ok(analysis::propose_modules(
            core,
            args.get("run_id").and_then(|v| v.as_i64()).ok_or("run_id required")?,
            args.get("modules").ok_or("modules required")?,
        )?),
        "confirm_modules" => Ok(analysis::confirm_from_overrides(
            core,
            args.get("run_id").and_then(|v| v.as_i64()).ok_or("run_id required")?,
            args.get("modules").unwrap_or(&Value::Null),
        )?),
        "get_module_map" => Ok(analysis::get_run(
            core,
            args.get("run_id").and_then(|v| v.as_i64()).ok_or("run_id required")?,
        )?),
        "save_module_analysis" => Ok(analysis::save_analysis(
            core,
            args.get("run_id").and_then(|v| v.as_i64()).ok_or("run_id required")?,
            args.get("module_key").and_then(|v| v.as_str()).ok_or("module_key required")?,
            args.get("analysis").ok_or("analysis required")?,
            args.get("write_doc").and_then(|v| v.as_bool()).unwrap_or(true),
        )?),
        "write_project_doc" => Ok(analysis::write_project_doc(
            core,
            args.get("run_id").and_then(|v| v.as_i64()).ok_or("run_id required")?,
            args.get("doc_key").and_then(|v| v.as_str()).ok_or("doc_key required")?,
            args.get("title").and_then(|v| v.as_str()).ok_or("title required")?,
            args.get("markdown").and_then(|v| v.as_str()).ok_or("markdown required")?,
            args.get("expected_rev").and_then(|v| v.as_i64()),
            args.get("force").and_then(|v| v.as_bool()).unwrap_or(false),
        )?),
        "get_analysis_status" => Ok(analysis::status(
            core,
            args.get("run_id").and_then(|v| v.as_i64()).ok_or("run_id required")?,
        )?),
        _ => Err(format!("unknown tool: {name}")),
    }
}

fn negotiate_protocol(params: &Value) -> &'static str {
    match params.get("protocolVersion").and_then(|v| v.as_str()) {
        Some("2025-06-18") => "2025-06-18",
        Some("2024-11-05") => "2024-11-05",
        _ => "2025-06-18",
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
            Err(_) => {
                let _ = writeln!(
                    stdout,
                    "{}",
                    json!({ "jsonrpc": "2.0", "id": Value::Null, "error": { "code": -32700, "message": "parse error" } })
                );
                let _ = stdout.flush();
                continue;
            }
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(json!({}));
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => {
                let ws = core
                    .ws
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| "未打开（请先在 Xin 里打开工作区）".into());
                Ok(json!({
                    "protocolVersion": negotiate_protocol(&params),
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "xin", "version": server_version() },
                    "instructions": format!(
                        "Xin 本地知识库 MCP。当前工作区：{ws}。写页面优先传 blocks；更新已有页面请带 expected_rev（read_page 返回），否则可能覆盖 GUI 未保存的编辑。永久删除任务请用 delete_task（需要「全部」权限）。项目分析流程：list_projects → scan_project → 读关键文件 → propose_modules（模块名用中文业务名） → 在对话里把模块清单发给用户、等用户正常对话确认或调整（不要提示去项目页，也不要自己确认；用户也可能直接点 Xin 对话里的确认卡片，那样 run 会先变 running）→ 用户明确同意后调用 confirm_modules（已经 running 就跳过）→ get_module_map → 逐模块 save_module_analysis → write_project_doc。"
                    )
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                // Policy/workspace config is re-read per call: tightening permissions in the
                // GUI takes effect immediately, and a workspace switch fails closed.
                if let Err(e) = core.reload_mcp_settings() {
                    Ok(tool_error(e))
                } else {
                    match call_tool(&core, name, &args) {
                        Ok(v) => Ok(tool_ok(v)),
                        Err(e) => Ok(tool_error(e)),
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_flag_is_recognized_anywhere() {
        assert_eq!(startup_action(&["--version".into()]), StartupAction::Version);
        assert_eq!(startup_action(&["-V".into()]), StartupAction::Version);
        assert_eq!(
            startup_action(&["--config".into(), "x".into(), "--version".into()]),
            StartupAction::Version
        );
        assert_eq!(startup_action(&[]), StartupAction::Serve);
        assert_eq!(startup_action(&["--mcp".into()]), StartupAction::Serve);
    }
}
