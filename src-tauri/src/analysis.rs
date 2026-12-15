//! Project analysis state: registered project roots, deterministic module scan,
//! agent module proposals, human confirmation, evidence checks and doc import.
//!
//! Xin does not run an agent here: external agents (or the embedded local agent)
//! call these functions through MCP; the GUI only confirms the module scope.
use crate::core::Core;
use crate::md;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn hash(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}")
}

fn row_str(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn roots_of(core: &Core, project_id: i64) -> Result<Vec<String>, String> {
    let db = core.db()?;
    let mut st = db
        .prepare("SELECT path FROM project_root WHERE project_id=?1 ORDER BY sort,id")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([project_id], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn project_get(core: &Core, id: i64) -> Result<Value, String> {
    let db = core.db()?;
    let (name, brief, folder_id, excludes, created, mtime): (
        String,
        Option<String>,
        Option<i64>,
        String,
        i64,
        i64,
    ) = db
        .query_row(
            "SELECT name,brief,folder_id,excludes,created,mtime FROM project WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .map_err(|e| format!("project {id} not found: {e}"))?;
    let roots = roots_of(core, id)?
        .into_iter()
        .map(|r| r.strip_prefix(r"\\?\").unwrap_or(&r).to_string())
        .collect::<Vec<_>>();
    let folder_name: Option<String> = folder_id
        .and_then(|fid| {
            db.query_row("SELECT name FROM folder WHERE id=?1", [fid], |r| r.get::<_, String>(0))
                .ok()
        });
    let last_run: Option<i64> = db
        .query_row(
            "SELECT id FROM analysis_run WHERE project_id=?1 ORDER BY id DESC LIMIT 1",
            [id],
            |r| r.get(0),
        )
        .ok();
    Ok(json!({
        "id": id,
        "name": name,
        "brief": brief,
        "folder_id": folder_id,
        "folder_name": folder_name,
        "excludes": excludes,
        "roots": roots,
        "created": created,
        "mtime": mtime,
        "last_run_id": last_run,
    }))
}

pub fn list_projects(core: &Core) -> Result<Vec<Value>, String> {
    let db = core.db()?;
    let mut st = db
        .prepare("SELECT id FROM project ORDER BY mtime DESC,id DESC")
        .map_err(|e| e.to_string())?;
    let ids = st
        .query_map([], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    ids.into_iter().map(|id| project_get(core, id)).collect()
}

pub fn create_project(
    core: &Core,
    name: &str,
    roots: &[String],
    excludes: &str,
    brief: &str,
    folder_id: i64,
) -> Result<Value, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("项目名不能为空".into());
    }
    if roots.is_empty() {
        return Err("至少需要一个源码目录".into());
    }
    for r in roots {
        if !Path::new(r).is_dir() {
            return Err(format!("目录不存在：{r}"));
        }
    }
    let db = core.db()?;
    let t = now();
    db.execute(
        "INSERT INTO project(name,brief,folder_id,excludes,created,mtime) VALUES(?1,?2,?3,?4,?5,?5)",
        params![name, brief, folder_id, excludes, t],
    )
    .map_err(|e| e.to_string())?;
    let id = db.last_insert_rowid();
    for (i, r) in roots.iter().enumerate() {
        let p = PathBuf::from(r)
            .canonicalize()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| r.clone());
        let p = p.strip_prefix(r"\\?\").unwrap_or(&p).to_string();
        db.execute(
            "INSERT OR IGNORE INTO project_root(project_id,path,sort) VALUES(?1,?2,?3)",
            params![id, p, i as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    project_get(core, id)
}

pub fn update_project(
    core: &Core,
    id: i64,
    name: &str,
    brief: &str,
    excludes: &str,
) -> Result<Value, String> {
    let db = core.db()?;
    db.execute(
        "UPDATE project SET name=?1,brief=?2,excludes=?3,mtime=?4 WHERE id=?5",
        params![name.trim(), brief, excludes, now(), id],
    )
    .map_err(|e| e.to_string())?;
    project_get(core, id)
}

pub fn remove_project(core: &Core, id: i64) -> Result<(), String> {
    let db = core.db()?;
    let runs: Vec<i64> = {
        let mut st = db
            .prepare("SELECT id FROM analysis_run WHERE project_id=?1")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([id], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    for rid in runs {
        db.execute("DELETE FROM analysis_module WHERE run_id=?1", [rid])
            .map_err(|e| e.to_string())?;
    }
    db.execute("DELETE FROM analysis_run WHERE project_id=?1", [id])
        .map_err(|e| e.to_string())?;
    db.execute("DELETE FROM project_doc WHERE project_id=?1", [id])
        .map_err(|e| e.to_string())?;
    db.execute("DELETE FROM project_root WHERE project_id=?1", [id])
        .map_err(|e| e.to_string())?;
    db.execute("DELETE FROM project WHERE id=?1", [id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn excluded_dirs(excludes: &str) -> HashSet<String> {
    let mut set: HashSet<String> = [
        ".git",
        "node_modules",
        "target",
        "dist",
        "build",
        "out",
        ".next",
        ".nuxt",
        ".venv",
        "venv",
        "__pycache__",
        ".idea",
        ".vscode",
        "vendor",
        "coverage",
        "logs",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for part in excludes.split([',', '\n', ';']) {
        let p = part.trim();
        if !p.is_empty() {
            set.insert(p.to_string());
        }
    }
    set
}

fn code_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "java"
            | "kt"
            | "kts"
            | "go"
            | "py"
            | "cs"
            | "rb"
            | "php"
            | "c"
            | "cc"
            | "cpp"
            | "h"
            | "hpp"
            | "swift"
            | "m"
            | "mm"
            | "scala"
            | "dart"
            | "ex"
            | "exs"
            | "erl"
            | "clj"
            | "lua"
            | "sql"
            | "vue"
            | "svelte"
    )
}

fn walk_code(root: &Path, rel: &str, out: &mut Vec<String>, skipped: &HashSet<String>, depth: usize) {
    if depth > 7 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || skipped.contains(&name) {
            continue;
        }
        let p = ent.path();
        let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if p.is_dir() {
            walk_code(&p, &r, out, skipped, depth + 1);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if code_ext(ext) {
                if let Ok(meta) = ent.metadata() {
                    if meta.len() <= 2 * 1024 * 1024 {
                        out.push(r);
                    }
                }
            }
        }
    }
}

fn module_key(rel: &str) -> String {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() <= 1 {
        return "root".into();
    }
    let src = parts.iter().position(|p| {
        matches!(
            *p,
            "src" | "app" | "internal" | "lib" | "pkg" | "cmd" | "modules" | "services" | "packages"
        )
    });
    let mut start = src.map(|i| i + 1).unwrap_or(0);
    while start < parts.len()
        && matches!(
            parts[start],
            "main" | "java" | "kotlin" | "com" | "cn" | "org" | "net" | "io" | "build" | "gen"
        )
    {
        start += 1;
    }
    let end = (start + 2).min(parts.len() - 1); // directories only
    if start >= end {
        return "root".into();
    }
    parts[start..end].join("/")
}

/// 自动生成的模块名（来自目录名）翻成中文，翻不出来再退回原来的英文写法。
fn translate_word(w: &str) -> Option<&'static str> {
    Some(match w {
        "auth" | "authentication" | "authorize" | "authorization" | "login" | "signin" => "登录鉴权",
        "user" | "users" => "用户",
        "account" | "accounts" => "账号",
        "member" | "members" => "成员",
        "order" | "orders" => "订单",
        "billing" | "bill" | "bills" => "计费",
        "invoice" | "invoices" => "发票",
        "payment" | "payments" | "pay" => "支付",
        "cart" | "shopping" => "购物车",
        "product" | "products" | "goods" | "item" | "items" | "sku" => "商品",
        "inventory" | "stock" => "库存",
        "warehouse" => "仓储",
        "customer" | "customers" | "client" | "clients" => "客户",
        "supplier" | "suppliers" | "vendor" | "vendors" => "供应商",
        "contract" | "contracts" => "合同",
        "finance" | "financial" => "财务",
        "settlement" => "结算",
        "refund" | "refunds" => "退款",
        "report" | "reports" => "报表",
        "statistics" | "stats" => "统计",
        "analysis" => "分析",
        "dashboard" => "看板",
        "admin" => "后台",
        "manage" | "management" => "管理",
        "permission" | "permissions" => "权限",
        "role" | "roles" => "角色",
        "file" | "files" => "文件",
        "upload" | "uploads" => "上传",
        "download" | "downloads" => "下载",
        "storage" => "存储",
        "search" | "query" => "搜索",
        "notice" | "notices" | "notification" | "notifications" => "通知",
        "message" | "messages" => "消息",
        "chat" => "会话",
        "task" | "tasks" | "job" | "jobs" => "任务",
        "schedule" | "scheduler" => "调度",
        "project" | "projects" => "项目",
        "log" | "logs" | "logging" => "日志",
        "monitor" | "monitoring" => "监控",
        "config" | "configs" | "configuration" | "settings" => "配置",
        "common" | "shared" => "公共",
        "util" | "utils" | "helper" | "helpers" => "工具",
        "core" => "核心",
        "api" | "apis" => "接口",
        "route" | "routes" | "router" | "routers" => "路由",
        "controller" | "controllers" => "控制器",
        "handler" | "handlers" => "处理器",
        "service" | "services" => "服务",
        "model" | "models" => "模型",
        "entity" | "entities" => "实体",
        "domain" => "领域",
        "db" | "database" | "databases" => "数据库",
        "dao" | "mapper" | "mappers" | "repository" | "repositories" => "数据访问",
        "web" | "webapp" | "frontend" | "front" => "前端",
        "backend" | "server" => "后端",
        "ui" => "界面",
        "view" | "views" | "page" | "pages" => "页面",
        "lib" | "libs" => "库",
        "module" | "modules" => "模块",
        "test" | "tests" | "spec" | "specs" => "测试",
        "delivery" => "配送",
        "logistics" => "物流",
        "ship" | "shipping" => "运输",
        "workflow" => "流程",
        "process" | "processes" => "流程",
        "audit" => "审计",
        "review" => "评审",
        "approval" | "approvals" => "审批",
        "center" => "中心",
        "profile" => "资料",
        "info" => "信息",
        "data" => "数据",
        "list" => "列表",
        "detail" => "详情",
        "export" => "导出",
        "import" => "导入",
        "gateway" => "网关",
        "proxy" => "代理",
        "cache" => "缓存",
        "queue" => "队列",
        "doc" | "docs" | "document" | "documents" => "文档",
        "demo" | "example" | "examples" | "sample" | "samples" => "示例",
        "app" => "应用",
        "main" => "主程序",
        _ => return None,
    })
}

/// `order-service` / `userCenter` → ["order","service"] / ["user","center"]
fn split_words(seg: &str) -> Vec<String> {
    let chars: Vec<char> = seg.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    let mut prev_upper = false;
    for (i, &c) in chars.iter().enumerate() {
        if c == '-' || c == '_' || c == ' ' || c == '.' {
            if !cur.is_empty() {
                words.push(cur.to_lowercase());
                cur.clear();
            }
            prev_lower = false;
            prev_upper = false;
            continue;
        }
        if c.is_uppercase() {
            let next_lower = chars.get(i + 1).map(|n| n.is_lowercase()).unwrap_or(false);
            if !cur.is_empty() && (prev_lower || (prev_upper && next_lower)) {
                words.push(cur.to_lowercase());
                cur.clear();
            }
        }
        cur.push(c);
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        prev_upper = c.is_uppercase();
    }
    if !cur.is_empty() {
        words.push(cur.to_lowercase());
    }
    words
}

fn pretty_name(key: &str) -> String {
    let last = key.rsplit('/').next().unwrap_or(key);
    let words = split_words(last);
    if !words.is_empty() {
        let mut zh = String::new();
        let mut all = true;
        for w in &words {
            match translate_word(w) {
                Some(t) => zh.push_str(t),
                None => {
                    all = false;
                    break;
                }
            }
        }
        if all && !zh.is_empty() {
            return zh;
        }
    }
    let s = last.replace(['-', '_'], " ");
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Root".into(),
    }
}

fn is_entry(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    let stem = file.split('.').next().unwrap_or(file);
    matches!(
        stem,
        "main" | "index" | "app" | "server" | "route" | "routes" | "router" | "controller" | "handler"
    ) || lower.contains("/routes/")
        || lower.contains("/controllers/")
        || lower.contains("/handlers/")
}

fn scan_roots(roots: &[String], excludes: &str) -> Vec<Value> {
    let skipped = excluded_dirs(excludes);
    let mut groups: BTreeMap<String, (i64, Vec<String>, Vec<String>)> = BTreeMap::new();
    for root in roots {
        let mut files = Vec::new();
        walk_code(Path::new(root), "", &mut files, &skipped, 0);
        for rel in files {
            let key = module_key(&rel);
            let e = groups.entry(key).or_default();
            e.0 += 1;
            if e.1.len() < 8 {
                e.1.push(rel.clone());
            }
            if e.2.len() < 5 && is_entry(&rel) {
                e.2.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    for (key, (count, samples, entries)) in groups {
        if count == 0 {
            continue;
        }
        let name = pretty_name(&key);
        let desc = format!(
            "扫描到约 {count} 个源码文件{}",
            if entries.is_empty() {
                String::new()
            } else {
                format!("；入口候选：{}", entries.join(", "))
            }
        );
        out.push(json!({
            "key": key,
            "name": name,
            "description": desc,
            "paths": if key == "root" { json!(["."]) } else { json!([key]) },
            "file_count": count,
            "confidence": if entries.is_empty() { "medium" } else { "high" },
            "entries": entries,
            "samples": samples,
        }));
    }
    out.sort_by(|a, b| {
        b["file_count"].as_i64().unwrap_or(0).cmp(&a["file_count"].as_i64().unwrap_or(0))
    });
    out.truncate(80);
    out
}

pub fn scan_project(core: &Core, project_id: i64, force: bool) -> Result<Value, String> {
    let db = core.db()?;
    if !force {
        if let Ok(id) = db.query_row(
            "SELECT id FROM analysis_run WHERE project_id=?1 AND status='pending_review' ORDER BY id DESC LIMIT 1",
            [project_id],
            |r| r.get::<_, i64>(0),
        ) {
            return get_run(core, id);
        }
    }
    let project = project_get(core, project_id)?;
    let roots: Vec<String> = project["roots"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    if roots.is_empty() {
        return Err("项目没有源码目录".into());
    }
    let excludes = row_str(&project, "excludes");
    let t = now();
    // 同一个项目重新扫描：旧提案直接作废，避免出现多张重复的「待确认」卡片
    db.execute(
        "UPDATE analysis_run SET status='superseded',updated=?1,note='被新的扫描提案取代' WHERE project_id=?2 AND status='pending_review'",
        params![t, project_id],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO analysis_run(project_id,stage,status,created,updated) VALUES(?1,'module_review','pending_review',?2,?2)",
        params![project_id, t],
    )
    .map_err(|e| e.to_string())?;
    let run_id = db.last_insert_rowid();
    let candidates = scan_roots(&roots, &excludes);
    for c in &candidates {
        let key = row_str(c, "key");
        if key.is_empty() {
            continue;
        }
        db.execute(
            "INSERT OR REPLACE INTO analysis_module(run_id,key,name,description,paths,file_count,confidence,status,updated)
             VALUES(?1,?2,?3,?4,?5,?6,?7,'proposed',?8)",
            params![
                run_id,
                key,
                row_str(c, "name"),
                row_str(c, "description"),
                c["paths"].to_string(),
                c["file_count"].as_i64().unwrap_or(0),
                row_str(c, "confidence"),
                t
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    db.execute(
        "UPDATE analysis_run SET updated=?1,note=?2 WHERE id=?3",
        params![t, format!("确定性扫描 {} 个候选模块", candidates.len()), run_id],
    )
    .map_err(|e| e.to_string())?;
    get_run(core, run_id)
}

fn get_module_rows(core: &Core, run_id: i64) -> Result<Vec<Value>, String> {
    let db = core.db()?;
    let mut st = db
        .prepare(
            "SELECT id,key,name,description,paths,file_count,confidence,status,analysis,warnings,updated
             FROM analysis_module WHERE run_id=?1 ORDER BY file_count DESC,id",
        )
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([run_id], |r| {
            let paths = r.get::<_, String>(4)?;
            let analysis = r.get::<_, Option<String>>(8)?;
            let warnings = r.get::<_, Option<String>>(9)?;
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "key": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?,
                "description": r.get::<_, Option<String>>(3)?,
                "paths": serde_json::from_str::<Value>(&paths).unwrap_or(json!([])),
                "file_count": r.get::<_, i64>(5)?,
                "confidence": r.get::<_, Option<String>>(6)?,
                "status": r.get::<_, String>(7)?,
                "analysis": analysis.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                "warnings": warnings.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                "updated": r.get::<_, i64>(10)?,
            }))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn get_run(core: &Core, run_id: i64) -> Result<Value, String> {
    let db = core.db()?;
    let (project_id, stage, status, note, created, updated, confirmed_at): (
        i64,
        String,
        String,
        Option<String>,
        i64,
        i64,
        Option<i64>,
    ) = db
        .query_row(
            "SELECT project_id,stage,status,note,created,updated,confirmed_at FROM analysis_run WHERE id=?1",
            [run_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .map_err(|e| format!("run {run_id} not found: {e}"))?;
    let project = project_get(core, project_id)?;
    let docs: Vec<Value> = {
        let mut st = db
            .prepare("SELECT doc_key,title,page_id,updated FROM project_doc WHERE project_id=?1 ORDER BY doc_key")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([project_id], |r| {
                Ok(json!({
                    "doc_key": r.get::<_, String>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "page_id": r.get::<_, Option<i64>>(2)?,
                    "updated": r.get::<_, i64>(3)?,
                }))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    Ok(json!({
        "id": run_id,
        "project": project,
        "stage": stage,
        "status": status,
        "note": note,
        "created": created,
        "updated": updated,
        "confirmed_at": confirmed_at,
        "modules": get_module_rows(core, run_id)?,
        "docs": docs,
    }))
}

pub fn latest_run(core: &Core, project_id: i64) -> Result<Option<Value>, String> {
    let db = core.db()?;
    let id: Option<i64> = db
        .query_row(
            "SELECT id FROM analysis_run WHERE project_id=?1 ORDER BY id DESC LIMIT 1",
            [project_id],
            |r| r.get(0),
        )
        .ok();
    id.map(|id| get_run(core, id)).transpose()
}

/// 某个对话会话下的待确认提案。卡片只属于发起它的那个会话：
/// 新会话/别的会话都看不到，重新打开原会话还能看到。
pub fn pending_runs(core: &Core, chat_session_id: i64) -> Result<Vec<Value>, String> {
    let ids: Vec<i64> = {
        let db = core.db()?;
        let mut st = db
            .prepare(
                "SELECT r.id FROM analysis_run r
                 WHERE r.status='pending_review' AND r.chat_session_id=?1
                   AND r.id=(SELECT MAX(r2.id) FROM analysis_run r2
                             WHERE r2.project_id=r.project_id AND r2.status='pending_review')
                 ORDER BY r.updated DESC, r.id DESC LIMIT 20",
            )
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([chat_session_id], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    ids.into_iter().map(|id| get_run(core, id)).collect()
}

/// 把本轮对话里刚更新过的 pending 提案归到当前会话（agent 调了 scan/propose 之后）。
/// `since` 是这一轮开始的时间（秒）；只抢这一轮之后更新过的 pending run，
/// 避免把别的会话正在确认的提案抢走。
pub fn claim_runs(core: &Core, chat_session_id: i64, since: i64) -> Result<usize, String> {
    let db = core.db()?;
    let n = db
        .execute(
            "UPDATE analysis_run SET chat_session_id=?1 WHERE status='pending_review' AND updated>=?2",
            params![chat_session_id, since],
        )
        .map_err(|e| e.to_string())?;
    Ok(n)
}

fn normalize_rel(p: &str) -> Result<String, String> {
    let p = p.replace('\\', "/");
    if p.starts_with('/') || p.contains(':') {
        return Err(format!("只接受项目内相对路径：{p}"));
    }
    let mut out = Vec::new();
    for seg in p.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(format!("路径不能跳出项目：{p}"));
        }
        out.push(seg);
    }
    if out.is_empty() {
        Ok(".".into())
    } else {
        Ok(out.join("/"))
    }
}

fn count_files_in(core: &Core, project_id: i64, rel: &str) -> Result<i64, String> {
    let roots = roots_of(core, project_id)?;
    let mut n = 0;
    for root in roots {
        let p = Path::new(&root).join(rel);
        if p.is_file() {
            n += 1;
        } else if p.is_dir() {
            let mut files = Vec::new();
            walk_code(&p, "", &mut files, &HashSet::new(), 0);
            n += files.len() as i64;
        }
    }
    Ok(n)
}

pub fn propose_modules(core: &Core, run_id: i64, modules: &Value) -> Result<Value, String> {
    let db = core.db()?;
    let (project_id, status): (i64, String) = db
        .query_row(
            "SELECT project_id,status FROM analysis_run WHERE id=?1",
            [run_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("run {run_id} not found: {e}"))?;
    if status != "pending_review" {
        return Err("这个 run 已经进入分析/完成，不能再改模块提案；要重来请重新 scan_project".into());
    }
    let arr = modules
        .as_array()
        .ok_or_else(|| "modules 必须是数组".to_string())?;
    if arr.len() > 80 {
        return Err("模块太多（上限 80），先合并".into());
    }
    db.execute("DELETE FROM analysis_module WHERE run_id=?1", [run_id])
        .map_err(|e| e.to_string())?;
    let t = now();
    for m in arr {
        let key = normalize_rel(&row_str(m, "key"))?;
        if key == "." {
            return Err("模块 key 不能为空".into());
        }
        let name = {
            let n = row_str(m, "name");
            if n.is_empty() {
                pretty_name(&key)
            } else {
                n
            }
        };
        let paths = m
            .get("paths")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_else(|| vec![json!(key)]);
        let mut rels = Vec::new();
        for p in &paths {
            if let Some(s) = p.as_str() {
                rels.push(normalize_rel(s)?);
            }
        }
        let mut file_count = 0;
        for r in &rels {
            file_count += count_files_in(core, project_id, r)?;
        }
        db.execute(
            "INSERT OR REPLACE INTO analysis_module(run_id,key,name,description,paths,file_count,confidence,status,updated)
             VALUES(?1,?2,?3,?4,?5,?6,?7,'proposed',?8)",
            params![
                run_id,
                key,
                name,
                row_str(m, "description"),
                json!(rels).to_string(),
                file_count,
                row_str(m, "confidence"),
                t
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    db.execute(
        "UPDATE analysis_run SET status='pending_review',stage='module_review',updated=?1,note=?2 WHERE id=?3",
        params![t, format!("等待人工确认 {} 个模块", arr.len()), run_id],
    )
    .map_err(|e| e.to_string())?;
    // 同一项目只保留一份有效提案：旧 run（比如扫了两次留下的）标成 superseded
    db.execute(
        "UPDATE analysis_run SET status='superseded',updated=?1,note='被更新的模块提案取代' WHERE project_id=?2 AND status='pending_review' AND id<>?3",
        params![t, project_id, run_id],
    )
    .map_err(|e| e.to_string())?;
    get_run(core, run_id)
}

/// 对话里确认模块范围：以当前提案为底，只应用用户改过的项。
/// `overrides` 里没提到的模块默认保留（include=true），这样用户在对话里说
/// 「把 xx 去掉」时，agent 只传这一条就够了，不用把整张表重新列一遍。
pub fn confirm_from_overrides(core: &Core, run_id: i64, overrides: &Value) -> Result<Value, String> {
    let run = get_run(core, run_id)?;
    let mut list: Vec<Value> = Vec::new();
    for m in run["modules"].as_array().cloned().unwrap_or_default() {
        let key = row_str(&m, "key");
        let mut include = true;
        let mut name = row_str(&m, "name");
        if let Some(arr) = overrides.as_array() {
            if let Some(o) = arr.iter().find(|o| row_str(o, "key") == key) {
                include = o.get("include").and_then(|v| v.as_bool()).unwrap_or(true);
                let n = row_str(o, "name");
                if !n.trim().is_empty() {
                    name = n;
                }
            }
        }
        list.push(json!({ "key": key, "name": name, "include": include }));
    }
    if list.is_empty() {
        return Err("这个 run 还没有模块提案".into());
    }
    confirm_modules(core, run_id, &json!(list))
}

pub fn confirm_modules(core: &Core, run_id: i64, modules: &Value) -> Result<Value, String> {
    let db = core.db()?;
    let status: String = db
        .query_row("SELECT status FROM analysis_run WHERE id=?1", [run_id], |r| r.get(0))
        .map_err(|e| format!("run {run_id} not found: {e}"))?;
    if status != "pending_review" {
        return Err("这个 run 已经确认过/正在分析，不能重复确认".into());
    }
    let arr = modules
        .as_array()
        .ok_or_else(|| "modules 必须是数组".to_string())?;
    let t = now();
    let mut kept = 0;
    for m in arr {
        let key = row_str(m, "key");
        if key.is_empty() {
            continue;
        }
        let include = m.get("include").and_then(|v| v.as_bool()).unwrap_or(true);
        let name = row_str(m, "name");
        if include {
            if !name.trim().is_empty() {
                db.execute(
                    "UPDATE analysis_module SET name=?1,status='confirmed',updated=?2 WHERE run_id=?3 AND key=?4",
                    params![name.trim(), t, run_id, key],
                )
                .map_err(|e| e.to_string())?;
            } else {
                db.execute(
                    "UPDATE analysis_module SET status='confirmed',updated=?1 WHERE run_id=?2 AND key=?3",
                    params![t, run_id, key],
                )
                .map_err(|e| e.to_string())?;
            }
            kept += 1;
        } else {
            db.execute(
                "UPDATE analysis_module SET status='excluded',updated=?1 WHERE run_id=?2 AND key=?3",
                params![t, run_id, key],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    if kept == 0 {
        return Err("至少保留一个模块".into());
    }
    db.execute(
        "UPDATE analysis_run SET stage='analysis',status='running',confirmed_at=?1,updated=?1,note=?2 WHERE id=?3",
        params![t, format!("人工确认 {kept} 个模块"), run_id],
    )
    .map_err(|e| e.to_string())?;
    get_run(core, run_id)
}

fn collect_evidence(value: &Value, out: &mut Vec<(String, i64, Option<String>)>) {
    match value {
        Value::Object(map) => {
            if let Some(p) = map.get("path").and_then(|v| v.as_str()) {
                if let Some(line) = map.get("line").and_then(|v| v.as_i64()) {
                    let quote = map.get("quote").and_then(|v| v.as_str()).map(|s| s.to_string());
                    out.push((p.to_string(), line, quote));
                }
            }
            for v in map.values() {
                collect_evidence(v, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_evidence(v, out);
            }
        }
        _ => {}
    }
}

fn validate_evidence(core: &Core, project_id: i64, analysis: &Value) -> Vec<String> {
    let roots = roots_of(core, project_id).unwrap_or_default();
    let mut ev = Vec::new();
    collect_evidence(analysis, &mut ev);
    let mut warnings = Vec::new();
    for (p, line, quote) in ev.into_iter().take(200) {
        let rel = p.replace('\\', "/");
        let mut found: Option<PathBuf> = None;
        for root in &roots {
            let candidate = if Path::new(&rel).is_absolute() {
                PathBuf::from(&rel)
            } else {
                Path::new(root).join(&rel)
            };
            if candidate.is_file() {
                found = Some(candidate);
                break;
            }
        }
        let Some(path) = found else {
            warnings.push(format!("证据文件不存在：{p}"));
            continue;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let n = text.lines().count() as i64;
        if line < 1 || line > n {
            warnings.push(format!("证据行号越界：{p}:{line}（共 {n} 行）"));
            continue;
        }
        if let Some(q) = quote.filter(|q| !q.trim().is_empty()) {
            let q = q.trim();
            let hit = text.lines().nth((line - 1) as usize).map(|l| l.contains(q)).unwrap_or(false)
                || text.lines().any(|l| l.contains(q));
            if !hit {
                warnings.push(format!("证据引文未找到：{p}:{line}"));
            }
        }
    }
    warnings
}

fn md_escape(s: &str) -> String {
    s.trim().to_string()
}

fn render_module(project: &str, module: &Value, a: &Value, _warnings: &[String]) -> String {
    let name = row_str(module, "name");
    let mut out = format!("# {name}\n\n> 项目：{project} · 由 agent 分析生成\n\n");
    let purpose = row_str(a, "purpose");
    if !purpose.is_empty() {
        out.push_str("## 职责\n\n");
        out.push_str(&purpose);
        out.push_str("\n\n");
    }
    if let Some(list) = a.get("responsibilities").and_then(|v| v.as_array()) {
        if !list.is_empty() {
            out.push_str("## 负责范围\n\n");
            for x in list {
                if let Some(s) = x.as_str() {
                    out.push_str(&format!("- {}\n", md_escape(s)));
                }
            }
            out.push('\n');
        }
    }
    if let Some(list) = a.get("business_rules").and_then(|v| v.as_array()) {
        if !list.is_empty() {
            out.push_str("## 业务规则\n\n");
            for (i, x) in list.iter().enumerate() {
                let rule = row_str(x, "rule");
                if rule.is_empty() {
                    continue;
                }
                out.push_str(&format!("### {}. {}\n\n", i + 1, rule));
            }
        }
    }
    if let Some(list) = a.get("business_objects").and_then(|v| v.as_array()) {
        if !list.is_empty() {
            out.push_str("## 业务对象\n\n");
            for x in list {
                let name = row_str(x, "name");
                let description = row_str(x, "description");
                if !name.is_empty() || !description.is_empty() {
                    let text = if description.is_empty() { name } else { format!("{name}：{description}") };
                    out.push_str(&format!("- {}\n", md_escape(&text)));
                }
            }
            out.push('\n');
        }
    }
    if let Some(list) = a.get("dependencies").and_then(|v| v.as_array()) {
        if !list.is_empty() {
            out.push_str("## 与其他业务的关系\n\n");
            for x in list {
                let dependency = row_str(x, "module");
                let why = row_str(x, "why");
                if !dependency.is_empty() || !why.is_empty() {
                    let text = if why.is_empty() { dependency } else { format!("{dependency}：{why}") };
                    out.push_str(&format!("- {}\n", md_escape(&text)));
                }
            }
            out.push('\n');
        }
    }
    if let Some(list) = a.get("edge_cases").and_then(|v| v.as_array()) {
        if !list.is_empty() {
            out.push_str("## 边界与异常\n\n");
            for x in list {
                if let Some(s) = x.get("case").and_then(|v| v.as_str()) {
                    out.push_str(&format!("- {}\n", md_escape(s)));
                }
            }
            out.push('\n');
        }
    }
    if let Some(list) = a.get("open_questions").and_then(|v| v.as_array()) {
        if !list.is_empty() {
            out.push_str("## 待确认\n\n");
            for x in list {
                if let Some(s) = x.as_str() {
                    out.push_str(&format!("- {}\n", md_escape(s)));
                }
            }
            out.push('\n');
        }
    }
    out
}

fn ensure_title(markdown: &str, title: &str) -> String {
    if markdown.trim_start().starts_with("# ") {
        markdown.to_string()
    } else {
        format!("# {title}\n\n{markdown}")
    }
}

fn subfolder(core: &Core, parent: i64, name: &str) -> Result<i64, String> {
    let folders = core.folder_list()?;
    if let Some(f) = folders
        .iter()
        .find(|f| f.parent_id == Some(parent) && f.name == name)
    {
        return Ok(f.id);
    }
    Ok(core.folder_create(Some(parent), name)?.id)
}

fn write_doc_inner(
    core: &Core,
    project_id: i64,
    doc_key: &str,
    title: &str,
    markdown: &str,
    expected_rev: Option<i64>,
    force: bool,
) -> Result<Value, String> {
    let db = core.db()?;
    let folder_id: Option<i64> = db
        .query_row("SELECT folder_id FROM project WHERE id=?1", [project_id], |r| r.get(0))
        .map_err(|e| format!("project {project_id} not found: {e}"))?;
    let folder_id = folder_id.ok_or("项目没有文档目录，请到设置里重新创建/绑定")?;
    let parent = if doc_key.starts_with("module/") {
        subfolder(core, folder_id, "模块")?
    } else if doc_key.starts_with("flow/") {
        subfolder(core, folder_id, "业务流")?
    } else {
        folder_id
    };
    let existing: Option<(i64, Option<i64>, Option<i64>)> = db
        .query_row(
            "SELECT id,page_id,page_rev FROM project_doc WHERE project_id=?1 AND doc_key=?2",
            params![project_id, doc_key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    let existing = existing.and_then(|(id, pid, rev)| pid.filter(|p| *p > 0).map(|p| (id, p, rev)));
    let blocks = md::md_to_blocks(&ensure_title(markdown, title));
    let (page_id, rev, action) = if let Some((_doc_id, page_id, stored_rev)) = existing {
        let (page, _, _) = core.page_load(page_id)?;
        if let Some(exp) = expected_rev {
            if page.rev != exp {
                return Err(format!("DOC_CONFLICT:{}", page.rev));
            }
        } else if !force {
            if let Some(stored) = stored_rev {
                if page.rev != stored {
                    return Err(format!("DOC_CONFLICT:{}", page.rev));
                }
            }
        }
        let saved = core.page_save(page_id, &blocks, Some(page.rev))?;
        (page_id, saved.rev, "updated")
    } else {
        let p = core.page_create(Some(parent), title, Some(blocks))?;
        (p.id, p.rev, "created")
    };
    let t = now();
    db.execute(
        "INSERT INTO project_doc(project_id,doc_key,title,page_id,content_hash,page_rev,updated)
         VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(project_id,doc_key) DO UPDATE SET
           title=excluded.title,page_id=excluded.page_id,content_hash=excluded.content_hash,
           page_rev=excluded.page_rev,updated=excluded.updated",
        params![project_id, doc_key, title, page_id, hash(markdown), rev, t],
    )
    .map_err(|e| e.to_string())?;
    Ok(json!({ "page_id": page_id, "rev": rev, "action": action, "doc_key": doc_key }))
}

pub fn save_analysis(
    core: &Core,
    run_id: i64,
    module_key: &str,
    analysis: &Value,
    write_doc: bool,
) -> Result<Value, String> {
    let db = core.db()?;
    let (project_id, status): (i64, String) = db
        .query_row(
            "SELECT project_id,status FROM analysis_run WHERE id=?1",
            [run_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("run {run_id} not found: {e}"))?;
    if status != "running" && status != "done" {
        return Err("模块范围还没确认，先让用户在 Xin 里确认".into());
    }
    let (module_id, module_name, module_status): (i64, String, String) = db
        .query_row(
            "SELECT id,name,status FROM analysis_module WHERE run_id=?1 AND key=?2",
            params![run_id, module_key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| format!("module {module_key} not found: {e}"))?;
    if module_status != "confirmed" && module_status != "analyzed" {
        return Err("这个模块没有在范围确认里保留".into());
    }
    let warnings = validate_evidence(core, project_id, analysis);
    let t = now();
    db.execute(
        "UPDATE analysis_module SET analysis=?1,warnings=?2,status='analyzed',updated=?3 WHERE id=?4",
        params![
            analysis.to_string(),
            json!(warnings).to_string(),
            t,
            module_id
        ],
    )
    .map_err(|e| e.to_string())?;
    let project = project_get(core, project_id)?;
    let mut doc = Value::Null;
    if write_doc {
        let pname = row_str(&project, "name");
        let md_text = render_module(&pname, &json!({"name": module_name}), analysis, &warnings);
        doc = write_doc_inner(
            core,
            project_id,
            &format!("module/{module_key}"),
            &module_name,
            &md_text,
            None,
            false,
        )?;
    }
    let total: i64 = db
        .query_row(
            "SELECT COUNT(1) FROM analysis_module WHERE run_id=?1",
            [run_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let done: i64 = db
        .query_row(
            "SELECT COUNT(1) FROM analysis_module WHERE run_id=?1 AND status IN ('analyzed','excluded')",
            [run_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if done >= total {
        db.execute(
            "UPDATE analysis_run SET status='done',stage='done',updated=?1 WHERE id=?2",
            params![t, run_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(json!({ "ok": true, "warnings": warnings, "doc": doc, "module": module_key }))
}

pub fn write_project_doc(
    core: &Core,
    run_id: i64,
    doc_key: &str,
    title: &str,
    markdown: &str,
    expected_rev: Option<i64>,
    force: bool,
) -> Result<Value, String> {
    let db = core.db()?;
    let status: String = db
        .query_row("SELECT status FROM analysis_run WHERE id=?1", [run_id], |r| r.get(0))
        .map_err(|e| format!("run {run_id} not found: {e}"))?;
    if status != "running" && status != "done" {
        return Err("模块范围还没确认，不能写文档".into());
    }
    let project_id: i64 = db
        .query_row("SELECT project_id FROM analysis_run WHERE id=?1", [run_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    write_doc_inner(core, project_id, doc_key, title, markdown, expected_rev, force)
}

pub fn project_docs(core: &Core, project_id: i64) -> Result<Vec<Value>, String> {
    let db = core.db()?;
    let mut st = db
        .prepare("SELECT doc_key,title,page_id,page_rev,updated FROM project_doc WHERE project_id=?1 ORDER BY doc_key")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([project_id], |r| {
            Ok(json!({
                "doc_key": r.get::<_, String>(0)?,
                "title": r.get::<_, String>(1)?,
                "page_id": r.get::<_, Option<i64>>(2)?,
                "page_rev": r.get::<_, Option<i64>>(3)?,
                "updated": r.get::<_, i64>(4)?,
            }))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn status(core: &Core, run_id: i64) -> Result<Value, String> {
    let run = get_run(core, run_id)?;
    let mut done = 0;
    let mut total = 0;
    let mut analyzed = 0;
    let mut warnings = 0;
    if let Some(mods) = run["modules"].as_array() {
        for m in mods {
            let s = row_str(m, "status");
            if s == "excluded" {
                continue;
            }
            total += 1;
            if s == "analyzed" {
                analyzed += 1;
                done += 1;
            }
            if let Some(w) = m["warnings"].as_array() {
                warnings += w.len();
            }
        }
    }
    let _ = done;
    let docs = run["docs"].as_array().map(|a| a.len()).unwrap_or(0);
    Ok(json!({
        "run_id": run_id,
        "stage": run["stage"],
        "status": run["status"],
        "modules_total": total,
        "modules_analyzed": analyzed,
        "docs": docs,
        "warnings": warnings,
        "next": if run["status"] == "superseded" {
            "这个提案已被更新的扫描/提案取代；重新 list_projects → scan_project 再开始"
        } else if run["status"] == "pending_review" {
            "等待用户在对话里确认模块范围；用户明确同意后调用 confirm_modules，再继续分析"
        } else if analyzed < total {
            "继续逐模块调用 save_module_analysis"
        } else {
            "模块已完成；可写总览/业务流/术语，或调用 get_analysis_status 检查覆盖率"
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_doc_only_renders_business_content() {
        let analysis = json!({
            "purpose": "管理货主与物流公司之间的运输询价和报价",
            "responsibilities": ["组织报价并按规则确定中标单位"],
            "entry_points": [{ "path": "src/order/controller.rs", "line": 8, "why": "业务入口" }],
            "business_rules": [{ "rule": "报价截止后不能再报价", "evidence": [{ "path": "src/order/service.rs", "line": 20, "quote": "deadline" }] }],
            "business_objects": [{ "name": "询价单", "description": "货主提出的运输采购需求" }],
            "dependencies": [{ "module": "运输调度", "why": "公布后进入运输安排" }],
            "edge_cases": [{ "case": "截止前报价失败时可重新提交" }],
            "open_questions": []
        });
        let doc = render_module("示例项目", &json!({ "name": "询价与报价" }), &analysis, &["src/order/service.rs:20 引文警告".to_string()]);
        assert!(doc.contains("管理货主与物流公司之间的运输询价和报价"));
        assert!(doc.contains("报价截止后不能再报价"));
        assert!(doc.contains("与其他业务的关系"));
        assert!(doc.contains("询价单：货主提出的运输采购需求"));
        assert!(doc.contains("运输调度：公布后进入运输安排"));
        for hidden in ["src/", "controller.rs", "service.rs", "order_id", "关键入口", "证据警告", "数据与模型"] {
            assert!(!doc.contains(hidden), "文档不应展示实现细节：{hidden}\n{doc}");
        }
    }

    #[test]
    fn auto_module_names_are_chinese() {
        assert_eq!(pretty_name("auth"), "登录鉴权");
        assert_eq!(pretty_name("orders"), "订单");
        assert_eq!(pretty_name("billing"), "计费");
        assert_eq!(pretty_name("src/payment"), "支付");
        // kebab / snake / camel 组合也能翻
        assert_eq!(pretty_name("order-service"), "订单服务");
        assert_eq!(pretty_name("user_center"), "用户中心");
        assert_eq!(pretty_name("userCenter"), "用户中心");
        // 翻不出来就保留原来的英文写法，不硬造
        assert_eq!(pretty_name("foo-bar"), "Foo bar");
        assert_eq!(pretty_name("xyz"), "Xyz");
        // 空 key 的兜底不变
        assert_eq!(pretty_name("root"), "Root");
    }
}
