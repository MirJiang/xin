//! 一键把 Xin MCP 接进本机 agent 自己的配置，并校验是不是真的装成功了。
//!
//! 背景：Xin 对话只给 Claude Code 用 `--mcp-config` 临时注入 xin MCP；OpenCode 等
//! agent 得在它自己的配置里登记 xin（`mcp` / `mcpServers` 字段）。让用户自己去翻
//! `~/.config/opencode/opencode.jsonc` 找字段既不现实也不好验证，所以这里把
//! 「找到配置 → 写一条 xin → 让 agent 自己认一遍 → 再和 xin-mcp 握手」做成一个动作。
//!
//! 校验分三层，任何一层失败都能指出是哪一步：
//! 1. 配置文件：回读确认 `xin` 条目存在，且指向当前这份 xin-mcp；
//! 2. agent 自检：对已知有非交互命令的 CLI（opencode mcp list）跑一遍，看它是否认到 xin；
//! 3. MCP 握手：直接拉起 xin-mcp，发 `initialize` + `tools/list`，确认服务真的能用。
//!
//! 写配置前会先备份到 `%LOCALAPPDATA%\xin\agent-mcp\`，不覆盖原文件的历史版本。
use crate::core::AgentInfo;
use crate::local_agent;
use crate::mcp_host;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const CLI_TIMEOUT: Duration = Duration::from_secs(20);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fmt {
    /// `mcp.xin = { type: "local", command: [exe, args...], enabled: true }`
    OpenCode,
    /// `mcpServers.xin = { command, args }`（Gemini / Qwen / Cursor 共用）
    JsonMcp,
    /// `[mcp_servers.xin] command = "..."; args = []`（Codex）
    CodexToml,
}

/// kind → (写入格式, 配置位置的说法)
fn spec(kind: &str) -> Option<(Fmt, &'static str)> {
    match kind {
        "opencode" => Some((Fmt::OpenCode, "OpenCode 全局配置")),
        "gemini" => Some((Fmt::JsonMcp, "Gemini CLI 用户设置")),
        "qwen" => Some((Fmt::JsonMcp, "Qwen Code 用户设置")),
        "cursor" => Some((Fmt::JsonMcp, "Cursor 用户 MCP 配置")),
        "codex" => Some((Fmt::CodexToml, "Codex 全局配置")),
        _ => None,
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 每个 agent 的 MCP 配置文件位置。不存在的按它自己的默认文件名新建。
fn config_path(home: &Path, kind: &str) -> Option<(PathBuf, Fmt, &'static str)> {
    let (fmt, label) = spec(kind)?;
    let path = match kind {
        "opencode" => {
            // 用户可能已经有 opencode.json 或 opencode.jsonc，优先改已有的那个
            let dir = home.join(".config").join("opencode");
            let json = dir.join("opencode.json");
            let jsonc = dir.join("opencode.jsonc");
            if json.is_file() {
                json
            } else if jsonc.is_file() {
                jsonc
            } else {
                json
            }
        }
        "gemini" => home.join(".gemini").join("settings.json"),
        "qwen" => home.join(".qwen").join("settings.json"),
        "cursor" => home.join(".cursor").join("mcp.json"),
        "codex" => home.join(".codex").join("config.toml"),
        _ => return None,
    };
    Some((path, fmt, label))
}

struct Launch {
    exe: String,
    args: Vec<String>,
}

/// 本次安装/校验使用的 xin-mcp 启动方式（会顺带把稳定副本刷新到最新）。
fn launch() -> Launch {
    let l = mcp_host::stage_mcp();
    Launch {
        exe: l.path,
        args: l.args,
    }
}

fn check(name: &str, ok: bool, detail: impl Into<String>) -> Value {
    json!({ "name": name, "ok": ok, "detail": detail.into() })
}

/// 设置页/弹层用的轻量状态：只读配置，不启动任何进程。
pub fn status(agent: &AgentInfo) -> Value {
    if agent.kind == "claude" {
        return json!({
            "kind": agent.kind,
            "supported": true,
            "auto": true,
            "installable": false,
            "installed": false,
            "stale": false,
            "config_path": Value::Null,
            "config_label": "",
            "command": Value::Null,
            "note": "Claude Code 在 Xin 里对话时由 --mcp-config 自动注入 xin MCP，不用手动接入。",
        });
    }
    let Some((path, fmt, label)) = config_path(&home_dir(), &agent.kind) else {
        return json!({
            "kind": agent.kind,
            "supported": false,
            "auto": false,
            "installable": false,
            "installed": false,
            "stale": false,
            "config_path": Value::Null,
            "config_label": "",
            "command": Value::Null,
            "note": "这个 agent 还没有已知的 MCP 配置位置，可以到「MCP 权限」页复制配置手动加。",
        });
    };
    let current = launch();
    let entry = read_config_entry(&path, fmt);
    let (installed, current_cmd, error) = match &entry {
        Ok(Some(cmd)) => (true, Some(cmd.clone()), None),
        Ok(None) => (false, None, None),
        Err(e) => (false, None, Some(e.clone())),
    };
    let stale = current_cmd
        .as_deref()
        .map(|c| !c.eq_ignore_ascii_case(&current.exe))
        .unwrap_or(false);
    json!({
        "kind": agent.kind,
        "supported": true,
        "auto": false,
        "installable": true,
        "installed": installed,
        "stale": stale,
        "config_path": path.to_string_lossy(),
        "config_label": label,
        "command": current.exe,
        "note": if installed {
            if stale { "配置里已有 xin，但指向旧的 xin-mcp，建议重新接入。" } else { "已接入 Xin MCP。" }
        } else {
            "还没有接入 Xin MCP。"
        },
        "error": error,
    })
}

/// 写配置 + 立刻校验，返回的 JSON 里带 `checks` / `summary`，前端直接展示。
pub fn install(agent: &AgentInfo) -> Result<Value, String> {
    if agent.kind == "claude" {
        return Err("Claude Code 由 Xin 对话自动注入 xin MCP，不需要写配置".into());
    }
    let Some((path, fmt, _)) = config_path(&home_dir(), &agent.kind) else {
        return Err(format!("还没有 {} 的 MCP 配置位置，请到「MCP 权限」页复制配置手动加", agent.name));
    };
    let launch = launch();
    if !Path::new(&launch.exe).is_file() {
        return Err(format!("找不到 xin-mcp：{}", launch.exe));
    }
    backup_config(&path, &agent.kind)?;
    match fmt {
        Fmt::OpenCode => write_json_config(&path, &launch, Fmt::OpenCode)?,
        Fmt::JsonMcp => write_json_config(&path, &launch, Fmt::JsonMcp)?,
        Fmt::CodexToml => write_codex_toml(&path, &launch)?,
    }
    Ok(verify(agent))
}

/// 重新校验（不改配置）：是否已接入 + 指向是否正确 + agent 自检 + MCP 握手。
pub fn verify(agent: &AgentInfo) -> Value {
    if agent.kind == "claude" {
        return json!({
            "kind": agent.kind,
            "supported": true,
            "auto": true,
            "installed": false,
            "ok": true,
            "checks": [],
            "summary": "Claude Code 在 Xin 里由 --mcp-config 自动注入 xin MCP，不需要接入。",
        });
    }
    let Some((path, fmt, label)) = config_path(&home_dir(), &agent.kind) else {
        return json!({
            "kind": agent.kind,
            "supported": false,
            "auto": false,
            "installed": false,
            "ok": false,
            "checks": [],
            "summary": "这个 agent 还没有已知的 MCP 配置位置。",
        });
    };
    let launch = launch();
    let mut checks: Vec<Value> = Vec::new();
    let mut installed = false;
    match read_config_entry(&path, fmt) {
        Ok(Some(cmd)) => {
            installed = true;
            let same = cmd.eq_ignore_ascii_case(&launch.exe);
            checks.push(check(
                "配置文件",
                same,
                if same {
                    format!("{label}（{}）已登记 xin → {}", path.display(), launch.exe)
                } else {
                    format!(
                        "{} 里的 xin 指向 {}，和当前 xin-mcp（{}）不一致，建议重新接入",
                        path.display(),
                        cmd,
                        launch.exe
                    )
                },
            ));
        }
        Ok(None) => checks.push(check(
            "配置文件",
            false,
            format!("{} 里还没有 xin 条目", path.display()),
        )),
        Err(e) => checks.push(check("配置文件", false, e)),
    }
    match handshake(&launch.exe, &launch.args) {
        Ok(n) => checks.push(check(
            "MCP 握手",
            true,
            format!("xin-mcp 启动成功，initialize / tools/list 都通过，共 {n} 个工具"),
        )),
        Err(e) => checks.push(check("MCP 握手", false, e)),
    }
    if let Some(text) = cli_self_check(agent) {
        checks.push(text);
    }
    let ok = checks.iter().all(|c| c.get("ok").and_then(|x| x.as_bool()).unwrap_or(false));
    let summary = if ok {
        if let Some(n) = checks
            .iter()
            .find(|c| c.get("name").and_then(|v| v.as_str()) == Some("MCP 握手"))
            .and_then(|c| c.get("detail"))
            .and_then(|d| d.as_str())
        {
            let tools = n
                .split("共 ")
                .nth(1)
                .and_then(|s| s.split(' ').next())
                .unwrap_or("");
            if agent.kind == "opencode" {
                format!("接入成功，校验通过：opencode 识别到 xin（connected），xin-mcp 握手正常（{tools} 个工具）")
            } else {
                format!("接入成功，校验通过：配置已写入，xin-mcp 握手正常（{tools} 个工具）")
            }
        } else {
            "接入成功，校验通过".to_string()
        }
    } else {
        let failed: Vec<&str> = checks
            .iter()
            .filter(|c| c.get("ok").and_then(|x| x.as_bool()) != Some(true))
            .filter_map(|c| c.get("name").and_then(|n| n.as_str()))
            .collect();
        format!("校验未通过：{}", failed.join("、"))
    };
    json!({
        "kind": agent.kind,
        "supported": true,
        "auto": false,
        "installed": installed,
        "ok": ok,
        "config_path": path.to_string_lossy(),
        "config_label": label,
        "command": launch.exe,
        "checks": checks,
        "summary": summary,
    })
}

/// 把 xin 从 agent 配置里去掉（不卸载 agent）。
pub fn remove(agent: &AgentInfo) -> Result<Value, String> {
    if agent.kind == "claude" {
        return Err("Claude Code 由 Xin 对话自动注入，没有可移除的配置".into());
    }
    let Some((path, fmt, _)) = config_path(&home_dir(), &agent.kind) else {
        return Err(format!("还没有 {} 的 MCP 配置位置", agent.name));
    };
    if path.is_file() {
        backup_config(&path, &agent.kind)?;
        match fmt {
            Fmt::OpenCode | Fmt::JsonMcp => remove_json_entry(&path, fmt)?,
            Fmt::CodexToml => {
                let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                std::fs::write(&path, remove_codex_block(&raw)).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(status(agent))
}

// ---------- 配置读写 ----------

fn backup_config(path: &Path, kind: &str) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let dir = mcp_host::data_dir().join("agent-mcp");
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建备份目录：{e}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "config".into());
    let dst = dir.join(format!("{kind}-{stamp}-{name}.bak"));
    std::fs::copy(path, &dst).map_err(|e| format!("无法备份 {}：{e}", path.display()))?;
    Ok(())
}

fn is_jsonc(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().eq_ignore_ascii_case("jsonc"))
        .unwrap_or(false)
}

fn read_json(path: &Path) -> Result<Value, String> {
    if !path.is_file() {
        return Ok(json!({}));
    }
    let raw = std::fs::read_to_string(path).map_err(|e| format!("读不了 {}：{e}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(json!({}));
    }
    let cleaned = if is_jsonc(path) { strip_jsonc(&raw) } else { raw };
    serde_json::from_str::<Value>(&cleaned).map_err(|e| format!("{} 不是合法 JSON：{e}", path.display()))
}

fn write_json(path: &Path, root: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
    }
    let mut text = serde_json::to_string_pretty(root).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(path, text).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

fn write_json_config(path: &Path, launch: &Launch, fmt: Fmt) -> Result<(), String> {
    let mut root = read_json(path)?;
    let obj = root
        .as_object_mut()
        .ok_or_else(|| format!("{} 的顶层不是对象，先手动修一下", path.display()))?;
    match fmt {
        Fmt::OpenCode => {
            let mut cmds = vec![launch.exe.clone()];
            cmds.extend(launch.args.iter().cloned());
            let slot = obj.entry("mcp").or_insert_with(|| json!({}));
            if !slot.is_object() {
                *slot = json!({});
            }
            slot.as_object_mut()
                .unwrap()
                .insert("xin".into(), json!({ "type": "local", "command": cmds, "enabled": true }));
        }
        _ => {
            let slot = obj.entry("mcpServers").or_insert_with(|| json!({}));
            if !slot.is_object() {
                *slot = json!({});
            }
            slot.as_object_mut().unwrap().insert(
                "xin".into(),
                json!({ "command": launch.exe, "args": launch.args }),
            );
        }
    }
    write_json(path, &root)
}

fn remove_json_entry(path: &Path, fmt: Fmt) -> Result<(), String> {
    let mut root = read_json(path)?;
    if let Some(obj) = root.as_object_mut() {
        let key = if fmt == Fmt::OpenCode { "mcp" } else { "mcpServers" };
        if let Some(Value::Object(map)) = obj.get_mut(key) {
            map.remove("xin");
            if map.is_empty() {
                obj.remove(key);
            }
        }
    }
    write_json(path, &root)
}

/// 读配置里已有的 xin 命令；返回 None 表示没接。
fn read_config_entry(path: &Path, fmt: Fmt) -> Result<Option<String>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    match fmt {
        Fmt::OpenCode => {
            let root = read_json(path)?;
            let command = root.get("mcp").and_then(|m| m.get("xin")).and_then(|x| x.get("command"));
            let out = match command {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Array(a)) => a.first().and_then(|v| v.as_str()).map(str::to_string),
                _ => None,
            };
            Ok(out)
        }
        Fmt::JsonMcp => {
            let root = read_json(path)?;
            Ok(root
                .get("mcpServers")
                .and_then(|m| m.get("xin"))
                .and_then(|x| x.get("command"))
                .and_then(|v| v.as_str())
                .map(str::to_string))
        }
        Fmt::CodexToml => {
            let raw = std::fs::read_to_string(path).map_err(|e| format!("读不了 {}：{e}", path.display()))?;
            Ok(codex_toml_command(&raw))
        }
    }
}

// ---------- JSONC ----------

/// JSONC → JSON：去掉 // 与 /* */ 注释、去掉尾逗号（字符串里的内容原样保留）。
fn strip_jsonc(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut in_str = false;
    let mut esc = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push(c);
                i += 1;
            }
            '/' if chars.get(i + 1) == Some(&'/') => {
                i += 2;
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
            }
            ',' => {
                // 尾逗号：后面（跳过空白）直接是 } 或 ] 就去掉
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if matches!(chars.get(j), Some(&'}') | Some(&']')) {
                    i += 1;
                } else {
                    out.push(c);
                    i += 1;
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

// ---------- Codex TOML ----------

fn toml_str(s: &str) -> String {
    if !s.contains('\'') && !s.contains('\n') && !s.contains('\r') {
        format!("'{s}'")
    } else {
        let mut out = String::from("\"");
        for c in s.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                other => out.push(other),
            }
        }
        out.push('"');
        out
    }
}

/// 段头是不是 `[mcp_servers.xin]` 或它的子表（`[mcp_servers.xin.env]`）。
fn is_codex_xin_header(trimmed: &str) -> bool {
    trimmed == "[mcp_servers.xin]" || trimmed.starts_with("[mcp_servers.xin.")
}

fn remove_codex_block(raw: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            skipping = is_codex_xin_header(t);
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn write_codex_toml(path: &Path, launch: &Launch) -> Result<(), String> {
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    let mut text = remove_codex_block(&raw);
    text = text.trim_end().to_string();
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str("[mcp_servers.xin]\n");
    text.push_str(&format!("command = {}\n", toml_str(&launch.exe)));
    let args: Vec<String> = launch.args.iter().map(|a| toml_str(a)).collect();
    text.push_str(&format!("args = [{}]\n", args.join(", ")));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建 {}：{e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

fn parse_toml_str(v: &str) -> Option<String> {
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        return Some(v[1..v.len() - 1].to_string());
    }
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let inner = &v[1..v.len() - 1];
        let mut out = String::new();
        let mut esc = false;
        for c in inner.chars() {
            if esc {
                match c {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else {
                out.push(c);
            }
        }
        return Some(out);
    }
    None
}

fn codex_toml_command(raw: &str) -> Option<String> {
    let mut in_section = false;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_section = t == "[mcp_servers.xin]";
            continue;
        }
        if !in_section {
            continue;
        }
        let Some(rest) = t.strip_prefix("command") else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        if let Some(v) = parse_toml_str(rest.trim()) {
            return Some(v);
        }
    }
    None
}

// ---------- 校验 ----------

/// 直接拉起 xin-mcp 做一次 initialize + tools/list 握手；返回工具数量。
fn handshake(exe: &str, args: &[String]) -> Result<usize, String> {
    let path = Path::new(exe);
    if !path.is_file() {
        return Err(format!("xin-mcp 不存在：{exe}"));
    }
    let mut cmd = Command::new(path);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    local_agent::quiet(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 xin-mcp：{e}"))?;
    let mut stdin = child.stdin.take().ok_or("xin-mcp 的 stdin 打不开")?;
    let req = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"xin-verify","version":"1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        "\n"
    );
    if let Err(e) = stdin.write_all(req.as_bytes()) {
        let _ = child.kill();
        return Err(format!("写入 MCP 握手失败：{e}"));
    }
    let _ = stdin.flush();
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        return Err("xin-mcp 的 stdout 打不开".into());
    };
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.clone()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut tools: Option<usize> = None;
    let mut server_error: Option<String> = None;
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(line) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                if let Some(err) = v.get("error") {
                    server_error = Some(err.to_string());
                    break;
                }
                if v.get("id").and_then(|x| x.as_i64()) == Some(2) {
                    if let Some(list) = v.get("result").and_then(|r| r.get("tools")).and_then(|t| t.as_array()) {
                        tools = Some(list.len());
                        break;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    if let Some(err) = server_error {
        return Err(format!("MCP 返回错误：{err}"));
    }
    tools.ok_or_else(|| "握手超时：xin-mcp 没有返回 tools/list".to_string())
}

/// 跑 agent 自己的非交互 MCP 检查命令；只支持已经真机确认过的 CLI。
fn cli_self_check(agent: &AgentInfo) -> Option<Value> {
    let args: &[&str] = match agent.kind.as_str() {
        "opencode" => &["mcp", "list"],
        _ => return None,
    };
    let path = PathBuf::from(&agent.path);
    if !path.is_file() {
        return Some(check(
            "agent 自检",
            false,
            format!("agent 可执行文件不存在：{}", agent.path),
        ));
    }
    let mut cmd = local_agent::command_for(&path);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    local_agent::quiet(&mut cmd);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(cmd.output());
    });
    let out = match rx.recv_timeout(CLI_TIMEOUT) {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            return Some(check("agent 自检", false, format!("自检启动失败：{e}")));
        }
        Err(_) => {
            return Some(check(
                "agent 自检",
                false,
                format!("自检超时（{}s）", CLI_TIMEOUT.as_secs()),
            ));
        }
    };
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let lower = text.to_ascii_lowercase();
    let has_xin = lower.contains("xin");
    let connected = lower.contains("connected") || text.contains('✓');
    if has_xin && connected {
        Some(check(
            "agent 自检",
            true,
            "opencode mcp list：xin connected（agent 自己认到了）",
        ))
    } else {
        let snippet: String = text.trim().chars().take(240).collect();
        Some(check(
            "agent 自检",
            false,
            format!(
                "agent 没有认到 xin{}：{}",
                if has_xin { "（未连接）" } else { "" },
                snippet
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xin-agent-mcp-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn jsonc_strips_comments_but_keeps_urls_and_strings() {
        let src = r#"{
  // 注释
  "url": "https://opencode.ai/config.json",
  "s": "a // b /* c */",
  /* 块注释 */
  "n": 1,
}"#;
        let cleaned = strip_jsonc(src);
        let v: Value = serde_json::from_str(&cleaned).unwrap();
        assert_eq!(v["url"], json!("https://opencode.ai/config.json"));
        assert_eq!(v["s"], json!("a // b /* c */"));
        assert_eq!(v["n"], json!(1));
    }

    #[test]
    fn opencode_config_roundtrip() {
        let dir = tmpdir("oc");
        let path = dir.join("opencode.jsonc");
        std::fs::write(
            &path,
            r#"{
  "$schema": "https://opencode.ai/config.json",
  "provider": { "x": { "options": { "baseURL": "https://a/b" } } },
}
"#,
        )
        .unwrap();
        let launch = Launch {
            exe: r"C:\tools\xin-mcp.exe".into(),
            args: vec![],
        };
        write_json_config(&path, &launch, Fmt::OpenCode).unwrap();
        assert_eq!(
            read_config_entry(&path, Fmt::OpenCode).unwrap().as_deref(),
            Some(r"C:\tools\xin-mcp.exe")
        );
        let v: Value = serde_json::from_str(&strip_jsonc(&std::fs::read_to_string(&path).unwrap())).unwrap();
        assert_eq!(v["mcp"]["xin"]["type"], json!("local"));
        assert_eq!(v["mcp"]["xin"]["command"][0], json!(r"C:\tools\xin-mcp.exe"));
        assert_eq!(v["provider"]["x"]["options"]["baseURL"], json!("https://a/b"));
        remove_json_entry(&path, Fmt::OpenCode).unwrap();
        assert!(read_config_entry(&path, Fmt::OpenCode).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_toml_writes_reads_and_removes() {
        let dir = tmpdir("codex");
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "model = \"gpt-5\"\n\n[mcp_servers.other]\ncommand = 'other.exe'\n",
        )
        .unwrap();
        let launch = Launch {
            exe: r"C:\Users\a b\xin-mcp.exe".into(),
            args: vec![],
        };
        write_codex_toml(&path, &launch).unwrap();
        assert_eq!(
            read_config_entry(&path, Fmt::CodexToml).unwrap().as_deref(),
            Some(r"C:\Users\a b\xin-mcp.exe")
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[mcp_servers.other]"), "{text}");
        // 再写一次不能重复堆段
        write_codex_toml(&path, &launch).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap().matches("[mcp_servers.xin]").count(), 1);
        let stripped = remove_codex_block(&std::fs::read_to_string(&path).unwrap());
        assert!(!stripped.contains("[mcp_servers.xin]"));
        assert!(stripped.contains("[mcp_servers.other]"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_paths_follow_known_agents() {
        let home = Path::new(r"C:\Users\tester");
        let norm = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
        let (p, fmt, _) = config_path(home, "opencode").unwrap();
        assert!(norm(p).ends_with(".config/opencode/opencode.json"));
        assert!(matches!(fmt, Fmt::OpenCode));
        let (p, _, _) = config_path(home, "codex").unwrap();
        assert!(norm(p).ends_with(".codex/config.toml"));
        let (p, fmt, _) = config_path(home, "gemini").unwrap();
        assert!(norm(p).ends_with(".gemini/settings.json"));
        assert!(matches!(fmt, Fmt::JsonMcp));
        assert!(config_path(home, "aider").is_none());
    }

    #[test]
    fn json_mcp_roundtrip_for_gemini_style() {
        let dir = tmpdir("gemini");
        let path = dir.join("settings.json");
        let launch = Launch {
            exe: r"C:\x\xin-mcp.exe".into(),
            args: vec!["--mcp".into()],
        };
        write_json_config(&path, &launch, Fmt::JsonMcp).unwrap();
        assert_eq!(
            read_config_entry(&path, Fmt::JsonMcp).unwrap().as_deref(),
            Some(r"C:\x\xin-mcp.exe")
        );
        remove_json_entry(&path, Fmt::JsonMcp).unwrap();
        assert!(read_config_entry(&path, Fmt::JsonMcp).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}