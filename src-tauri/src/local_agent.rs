//! Local agent discovery + a headless Claude Code chat adapter.
//!
//! Xin never implements the agent loop: it finds a locally installed CLI, spawns it
//! with a headless JSON stream, maps events to the UI, and kills the process on stop.
use crate::core::AgentInfo;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 多久没有任何输出（stdout/stderr 都不再出新行）才判定 agent 卡死。
/// 正常干活的 agent 一直在输出，不能被“总时长”截断——这里以前是硬性 180 秒，
/// 长任务干到一半就被 taskkill，看起来就像“AI 助手干一半停下了”。
const IDLE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// 兜底上限：单个回合最多跑这么久，防止跑飞的 agent 永远占着进程。
const MAX_TURN: Duration = Duration::from_secs(2 * 60 * 60);
/// 看门狗多久醒一次。
const WATCHDOG_TICK: Duration = Duration::from_secs(5);
const STOP_USER: &str = "已停止";

pub struct AgentSpec {
    pub key: &'static str,
    pub name: &'static str,
    pub binaries: &'static [&'static str],
    pub tagline: &'static str,
    pub install: &'static str,
    pub docs: &'static str,
    /// claude | opencode | codex | gemini | cursor | text | none
    pub family: &'static str,
    /// family=text 时，prompt 前面的参数（prompt 追加在最后）
    pub args: &'static [&'static str],
}

/// 主流本地 agent 目录。发现的二进制按 binaries 匹配；没有对应 headless 适配器的标 family=none（仅识别）。
pub const AGENT_SPECS: &[AgentSpec] = &[
    AgentSpec { key: "claude", name: "Claude Code", binaries: &["claude"], tagline: "Anthropic · 长任务 / 工具调用", install: "npm i -g @anthropic-ai/claude-code", docs: "https://docs.anthropic.com/en/docs/claude-code", family: "claude", args: &[] },
    AgentSpec { key: "codex", name: "Codex CLI", binaries: &["codex"], tagline: "OpenAI · 代码执行", install: "npm i -g @openai/codex", docs: "https://github.com/openai/codex", family: "codex", args: &[] },
    AgentSpec { key: "gemini", name: "Gemini CLI", binaries: &["gemini"], tagline: "Google · 长上下文", install: "npm i -g @google/gemini-cli", docs: "https://github.com/google-gemini/gemini-cli", family: "gemini", args: &[] },
    AgentSpec { key: "opencode", name: "OpenCode", binaries: &["opencode"], tagline: "开源 · 多模型", install: "npm i -g opencode-ai", docs: "https://opencode.ai", family: "opencode", args: &[] },
    AgentSpec { key: "cursor", name: "Cursor Agent", binaries: &["cursor-agent"], tagline: "Cursor · 编辑器 agent", install: "curl https://cursor.com/install -fsS | bash", docs: "https://cursor.com/cli", family: "cursor", args: &[] },
    AgentSpec { key: "qwen", name: "Qwen Code", binaries: &["qwen"], tagline: "通义 · 代码", install: "npm i -g @qwen-code/qwen-code", docs: "https://github.com/QwenLM/qwen-code", family: "gemini", args: &[] },
    AgentSpec { key: "aider", name: "Aider", binaries: &["aider"], tagline: "终端结对编程", install: "pip install aider-chat", docs: "https://aider.chat", family: "text", args: &["--yes", "--no-auto-commits", "--message"] },
    AgentSpec { key: "goose", name: "Goose", binaries: &["goose"], tagline: "Block · 本地自动化", install: "brew install block-goose-cli", docs: "https://block.github.io/goose", family: "text", args: &["run", "-t"] },
    AgentSpec { key: "crush", name: "Crush", binaries: &["crush"], tagline: "Charm · 终端编码", install: "go install github.com/charmbracelet/crush@latest", docs: "https://github.com/charmbracelet/crush", family: "none", args: &[] },
    AgentSpec { key: "amp", name: "Amp", binaries: &["amp"], tagline: "Sourcegraph · 编码代理", install: "npm i -g @sourcegraph/amp", docs: "https://ampcode.com", family: "text", args: &["-x"] },
    AgentSpec { key: "droid", name: "Factory Droid", binaries: &["droid"], tagline: "Factory · 工程代理", install: "curl -fsSL https://app.factory.ai/cli | sh", docs: "https://docs.factory.ai", family: "text", args: &["exec"] },
    AgentSpec { key: "copilot", name: "GitHub Copilot CLI", binaries: &["copilot"], tagline: "GitHub · Copilot CLI", install: "npm i -g @github/copilot", docs: "https://github.com/github/copilot-cli", family: "text", args: &["-p"] },
    AgentSpec { key: "q", name: "Amazon Q Developer", binaries: &["q"], tagline: "AWS · Q Developer", install: "brew install aws/tap/q", docs: "https://aws.amazon.com/q/developer", family: "text", args: &["chat", "--no-interactive"] },
    AgentSpec { key: "junie", name: "JetBrains Junie", binaries: &["junie"], tagline: "JetBrains · Junie", install: "npm i -g @jetbrains/junie", docs: "https://www.jetbrains.com/junie", family: "text", args: &["-p"] },
    AgentSpec { key: "auggie", name: "Augment Auggie", binaries: &["auggie"], tagline: "Augment · 代码代理", install: "npm i -g @augmentcode/auggie", docs: "https://docs.augmentcode.com", family: "text", args: &["-p"] },
    AgentSpec { key: "cody", name: "Sourcegraph Cody", binaries: &["cody"], tagline: "Sourcegraph · Cody", install: "npm i -g @sourcegraph/cody", docs: "https://sourcegraph.com/cody", family: "text", args: &["chat", "-m"] },
    AgentSpec { key: "tabnine", name: "Tabnine CLI", binaries: &["tabnine"], tagline: "Tabnine · 私有部署", install: "npm i -g @tabnine/cli", docs: "https://www.tabnine.com", family: "none", args: &[] },
    AgentSpec { key: "codebuddy", name: "腾讯 CodeBuddy", binaries: &["codebuddy"], tagline: "腾讯 · CodeBuddy", install: "npm i -g @tencent-ai/codebuddy", docs: "https://copilot.tencent.com", family: "text", args: &["-p"] },
    AgentSpec { key: "trae", name: "字节 Trae Agent", binaries: &["trae-agent", "trae"], tagline: "字节 · Trae Agent", install: "pip install trae-agent", docs: "https://github.com/bytedance/trae-agent", family: "text", args: &["-p"] },
    AgentSpec { key: "qoder", name: "阿里 Qoder", binaries: &["qoder"], tagline: "阿里 · Qoder", install: "curl -fsSL https://qoder.com/install | bash", docs: "https://qoder.com", family: "text", args: &["-p"] },
    AgentSpec { key: "kimi", name: "Moonshot Kimi CLI", binaries: &["kimi"], tagline: "Moonshot · Kimi CLI", install: "npm i -g @moonshot-ai/kimi-cli", docs: "https://github.com/MoonshotAI/kimi-cli", family: "text", args: &["-p"] },
    AgentSpec { key: "grok", name: "xAI Grok CLI", binaries: &["grok"], tagline: "xAI · Grok CLI", install: "npm i -g @vibe-kit/grok-cli", docs: "https://github.com/superagent-ai/grok-cli", family: "text", args: &["-p"] },
    AgentSpec { key: "vibe", name: "Mistral Vibe", binaries: &["vibe"], tagline: "Mistral · Vibe", install: "pip install mistral-vibe", docs: "https://github.com/mistralai/mistral-vibe", family: "text", args: &["-p"] },
    AgentSpec { key: "iflow", name: "iFlow CLI", binaries: &["iflow"], tagline: "心流 · iFlow", install: "npm i -g @iflow-ai/iflow-cli", docs: "https://github.com/iflow-ai/iflow-cli", family: "gemini", args: &[] },
    AgentSpec { key: "codegeex", name: "智谱 CodeGeeX", binaries: &["codegeex"], tagline: "智谱 · CodeGeeX", install: "pip install codegeex", docs: "https://codegeex.cn", family: "text", args: &["-p"] },
    AgentSpec { key: "cline", name: "Cline CLI", binaries: &["cline"], tagline: "Cline · 终端/IDE", install: "npm i -g cline", docs: "https://cline.bot", family: "text", args: &["-p"] },
    AgentSpec { key: "roo", name: "Roo Code", binaries: &["roo"], tagline: "Roo Code · 多模型", install: "npm i -g @roocode/cli", docs: "https://roocode.com", family: "none", args: &[] },
    AgentSpec { key: "kilo", name: "Kilo Code", binaries: &["kilo"], tagline: "Kilo Code · 开源", install: "npm i -g @kilocode/cli", docs: "https://kilocode.ai", family: "text", args: &["-p"] },
    AgentSpec { key: "continue", name: "Continue CLI", binaries: &["cn", "continue"], tagline: "Continue · 可配置", install: "npm i -g @continuedev/cli", docs: "https://continue.dev", family: "text", args: &["-p"] },
    AgentSpec { key: "openhands", name: "OpenHands", binaries: &["openhands", "opendevin"], tagline: "OpenHands · 自主代理", install: "pip install openhands-ai", docs: "https://github.com/All-Hands-AI/OpenHands", family: "none", args: &[] },
    AgentSpec { key: "sweagent", name: "SWE-agent", binaries: &["swe-agent", "sweagent"], tagline: "SWE-agent · 修 issue", install: "pip install sweagent", docs: "https://github.com/SWE-agent/SWE-agent", family: "none", args: &[] },
    AgentSpec { key: "plandex", name: "Plandex", binaries: &["plandex"], tagline: "Plandex · 大任务", install: "curl -sL https://plandex.ai/install.sh | bash", docs: "https://plandex.ai", family: "text", args: &["tell"] },
    AgentSpec { key: "mentat", name: "Mentat", binaries: &["mentat"], tagline: "Mentat · 终端编码", install: "pip install mentat", docs: "https://github.com/AbanteAI/mentat", family: "text", args: &[] },
    AgentSpec { key: "interpreter", name: "Open Interpreter", binaries: &["interpreter"], tagline: "Open Interpreter · 本机执行", install: "pip install open-interpreter", docs: "https://github.com/OpenInterpreter/open-interpreter", family: "text", args: &["-p"] },
    AgentSpec { key: "gpt-engineer", name: "GPT Engineer", binaries: &["gpt-engineer"], tagline: "GPT Engineer · 生成项目", install: "pip install gpt-engineer", docs: "https://github.com/AntonOsika/gpt-engineer", family: "text", args: &[] },
    AgentSpec { key: "smol", name: "Smol Developer", binaries: &["smol"], tagline: "Smol Developer · 轻量生成", install: "pip install smol-developer", docs: "https://github.com/smol-ai/developer", family: "text", args: &[] },
    AgentSpec { key: "devika", name: "Devika", binaries: &["devika"], tagline: "Devika · 自主开发", install: "pip install devika", docs: "https://github.com/stitionai/devika", family: "none", args: &[] },
    AgentSpec { key: "autocoderover", name: "AutoCodeRover", binaries: &["autocoderover"], tagline: "AutoCodeRover · 自动修复", install: "pip install autocoderover", docs: "https://github.com/nus-apr/auto-code-rover", family: "none", args: &[] },
    AgentSpec { key: "sgpt", name: "ShellGPT", binaries: &["sgpt"], tagline: "ShellGPT · 终端助手", install: "pip install shell-gpt", docs: "https://github.com/TheR1D/shell_gpt", family: "text", args: &[] },
    AgentSpec { key: "dsh", name: "DeepSeek Harness", binaries: &["dsh"], tagline: "DeepSeek Harness", install: "dsh", docs: "https://github.com/deepseek-ai", family: "none", args: &[] },
    AgentSpec { key: "openclaw", name: "OpenClaw", binaries: &["openclaw"], tagline: "OpenClaw · 开源代理", install: "npm i -g openclaw", docs: "https://github.com/openclaw", family: "none", args: &[] },
];

#[derive(Serialize, Clone)]
pub struct CatalogAgent {
    pub key: String,
    pub name: String,
    pub tagline: String,
    pub install: String,
    pub docs: String,
    pub chat: bool,
    pub experimental: bool,
}

fn spec_for(kind: &str) -> Option<&'static AgentSpec> {
    AGENT_SPECS.iter().find(|s| s.key == kind)
}

fn kind_of(name: &str) -> String {
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| name.to_ascii_lowercase());
    for spec in AGENT_SPECS {
        for bin in spec.binaries {
            if stem == *bin || (bin.len() >= 5 && stem.contains(bin)) {
                return spec.key.to_string();
            }
        }
    }
    stem
}

fn display_name(kind: &str) -> String {
    spec_for(kind)
        .map(|s| s.name.to_string())
        .unwrap_or_else(|| kind.to_string())
}

fn family_of(kind: &str) -> &'static str {
    spec_for(kind).map(|s| s.family).unwrap_or("none")
}

fn chat_supported(kind: &str) -> bool {
    matches!(family_of(kind), "claude" | "opencode" | "codex" | "gemini" | "cursor" | "text")
}

fn is_experimental(kind: &str) -> bool {
    matches!(family_of(kind), "codex" | "gemini" | "cursor" | "text")
}

pub fn catalog() -> Vec<CatalogAgent> {
    AGENT_SPECS
        .iter()
        .map(|s| CatalogAgent {
            key: s.key.to_string(),
            name: s.name.to_string(),
            tagline: s.tagline.to_string(),
            install: s.install.to_string(),
            docs: s.docs.to_string(),
            chat: matches!(s.family, "claude" | "opencode" | "codex" | "gemini" | "cursor" | "text"),
            experimental: matches!(s.family, "codex" | "gemini" | "cursor" | "text"),
        })
        .collect()
}

fn candidate_names() -> Vec<&'static str> {
    let mut names = Vec::new();
    for spec in AGENT_SPECS {
        names.extend_from_slice(spec.binaries);
    }
    names
}

const SYSTEM_PROMPT: &str = "你在 Xin 桌面应用中运行。你有 xin MCP 工具（读页面、写文档、项目分析）。回答用中文，动作前先说一句要做什么。如果用户让你分析项目：先 list_projects / scan_project，读关键文件后用 propose_modules 提交业务模块（模块名用中文业务名），把模块清单直接发在对话里并问用户要不要调整（用户说要改，就按他的意见再 propose_modules 覆盖）；用户明确同意后调用 confirm_modules 确认（如果 run 已经是 running，说明用户点过 Xin 对话里的确认卡片，别再确认），再逐模块 save_module_analysis 并写文档。不要自己确认模块，也不要让用户去项目页确认。";

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 看门狗每次醒来后的判断结果。
#[derive(Debug, PartialEq, Eq)]
enum WatchdogAction {
    /// agent 还在出东西（或还没到上限）：什么都不做。
    Wait,
    /// 太久没有任何输出，判定卡死。
    Idle,
    /// 单个回合跑太久，兜底收手。
    MaxTurn,
}

fn watchdog_action(idle_ms: u64, total_ms: u64) -> WatchdogAction {
    if idle_ms >= IDLE_TIMEOUT.as_millis() as u64 {
        WatchdogAction::Idle
    } else if total_ms >= MAX_TURN.as_millis() as u64 {
        WatchdogAction::MaxTurn
    } else {
        WatchdogAction::Wait
    }
}

fn idle_note() -> String {
    format!("自动停止：{} 分钟没有任何输出", IDLE_TIMEOUT.as_secs() / 60)
}

fn max_turn_note() -> String {
    format!("自动停止：单个回合超过 {} 小时", MAX_TURN.as_secs() / 3600)
}

fn fnv(path: &str) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in path.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

fn id_for(kind: &str, path: &str) -> String {
    format!("{kind}-{:08x}", fnv(path))
}

fn search_roots() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        out.extend(std::env::split_paths(&path));
    }
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    if let Some(p) = &local {
        out.push(p.join("pi-node").join("current"));
        out.push(p.join("Programs"));
        out.push(p.join("pnpm"));
    }
    if let Some(p) = &appdata {
        out.push(p.join("npm"));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        out.push(home.join(".local").join("bin"));
        out.push(home.join(".cargo").join("bin"));
        out.push(home.join(".bun").join("bin"));
        out.push(home.join(".volta").join("bin"));
        out.push(home.join(".npm-global").join("bin"));
        out.push(home.join(".local").join("share").join("pnpm"));
        out.push(home.join(".deno").join("bin"));
        out.push(home.join("go").join("bin"));
        out.push(home.join("scoop").join("shims"));
        // Windows pip --user: %APPDATA%\Python\Python3xx\Scripts
        for base in [&appdata, &local] {
            if let Some(base) = base {
                let py = base.join("Python");
                if let Ok(rd) = std::fs::read_dir(py) {
                    for e in rd.flatten() {
                        let p = e.path();
                        out.push(p.join("Scripts"));
                    }
                }
                let progs = base.join("Programs").join("Python");
                if let Ok(rd) = std::fs::read_dir(progs) {
                    for e in rd.flatten() {
                        let p = e.path();
                        out.push(p.join("Scripts"));
                    }
                }
            }
        }
    }
    out.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin"));
    if cfg!(not(windows)) {
        out.push(PathBuf::from("/opt/homebrew/bin"));
        out.push(PathBuf::from("/usr/local/bin"));
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.to_string_lossy().to_ascii_lowercase()));
    out
}

fn extensions() -> &'static [&'static str] {
    if cfg!(windows) {
        &["exe", "cmd", "bat", "ps1"]
    } else {
        &["", "sh"]
    }
}

fn find_candidates(name: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in search_roots() {
        for ext in extensions() {
            let p = if ext.is_empty() {
                root.join(name)
            } else {
                root.join(format!("{name}.{ext}"))
            };
            if p.is_file() {
                out.push(p);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.to_string_lossy().to_ascii_lowercase()));
    out
}

/// `.cmd`/`.ps1` wrappers point at the real node_modules binary; prefer that so we
/// don't depend on cmd.exe quoting for every chat turn.
fn resolve_real(path: &Path) -> PathBuf {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "exe" || ext.is_empty() {
        return path.to_path_buf();
    }
    let kind = kind_of(&path.to_string_lossy());
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let rels: &[&str] = match kind.as_str() {
        "claude" => &["node_modules/@anthropic-ai/claude-code/bin/claude.exe"],
        "opencode" => &["node_modules/opencode-ai/bin/opencode.exe"],
        _ => &[],
    };
    for rel in rels {
        let p = dir.join(rel);
        if p.is_file() {
            return p;
        }
    }
    path.to_path_buf()
}

pub(crate) fn command_for(path: &Path) -> Command {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let cmd = if ext == "cmd" || ext == "bat" {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(path);
        c
    } else if ext == "ps1" {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
        c.arg(path);
        c
    } else {
        Command::new(path)
    };
    cmd
}

#[cfg(windows)]
pub(crate) fn quiet(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
pub(crate) fn quiet(_cmd: &mut Command) {}

fn version_of(path: &Path) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    let p = path.to_path_buf();
    std::thread::spawn(move || {
        let mut cmd = command_for(&p);
        cmd.arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        quiet(&mut cmd);
        let _ = tx.send(cmd.output());
    });
    let out = rx.recv_timeout(Duration::from_secs(4)).ok()?.ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().find(|l| !l.trim().is_empty())?;
    Some(line.trim().to_string())
}

fn probe_path(path: &Path) -> Option<AgentInfo> {
    let real = resolve_real(path);
    let version = version_of(&real)?;
    let stem = real
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| real.to_string_lossy().to_string());
    let kind = kind_of(&stem);
    let path_s = real.to_string_lossy().to_string();
    Some(AgentInfo {
        id: id_for(&kind, &path_s),
        name: display_name(&kind),
        kind: kind.clone(),
        path: path_s,
        version,
        chat: chat_supported(&kind),
        experimental: is_experimental(&kind),
        source: "auto".into(),
        last_seen: now(),
    })
}

/// 老配置里的 `chat`/`experimental` 是旧版本写的；启动时按当前适配器矩阵刷新。
pub fn refresh_flags(items: &mut [AgentInfo]) {
    for a in items {
        a.chat = chat_supported(&a.kind);
        a.experimental = is_experimental(&a.kind);
    }
}

/// Discover installed agent CLIs. Manual entries are preserved even when not found now.
pub fn discover(existing: &[AgentInfo]) -> Vec<AgentInfo> {
    let mut found: Vec<AgentInfo> = Vec::new();
    for name in candidate_names() {
        for path in find_candidates(name) {
            if let Some(mut info) = probe_path(&path) {
                if existing.iter().any(|a| {
                    a.source == "manual" && a.path.eq_ignore_ascii_case(&info.path)
                }) {
                    info.source = "manual".into();
                }
                if !found.iter().any(|x| x.path.eq_ignore_ascii_case(&info.path)) {
                    found.push(info);
                }
            }
        }
    }
    // keep manual paths the user added, even if not on PATH today
    for old in existing.iter().filter(|a| a.source == "manual") {
        if !found.iter().any(|x| x.path.eq_ignore_ascii_case(&old.path)) {
            found.push(old.clone());
        }
    }
    refresh_flags(&mut found);
    found.sort_by(|a, b| {
        b.chat
            .cmp(&a.chat)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    found
}

/// Probe a user-provided path (manual add).
pub fn probe(path: &str) -> Result<AgentInfo, String> {
    let p = PathBuf::from(path);
    if !p.exists() {
        return Err(format!("路径不存在：{path}"));
    }
    let mut info = probe_path(&p).ok_or_else(|| format!("无法执行 --version：{path}"))?;
    info.source = "manual".into();
    info.id = id_for(&info.kind, &info.path);
    Ok(info)
}

/// 已知可直接传的模型名；OpenCode 走自己的 `models` 输出，其余给常用别名。
pub fn models_for(agent: &AgentInfo) -> Result<Vec<String>, String> {
    let known: &[&str] = match agent.kind.as_str() {
        "claude" => &["sonnet", "opus", "haiku"],
        "codex" => &["gpt-5-codex", "gpt-5", "o3"],
        "gemini" => &["gemini-2.5-pro", "gemini-2.5-flash"],
        "qwen" => &["qwen3-coder-plus", "qwen3-coder-flash"],
        "cursor" => &["auto"],
        "opencode" => &[],
        _ => &[],
    };
    if !known.is_empty() {
        return Ok(known.iter().map(|s| s.to_string()).collect());
    }
    if agent.kind != "opencode" {
        return Ok(Vec::new());
    }
    let (tx, rx) = mpsc::channel();
    let path = PathBuf::from(&agent.path);
    std::thread::spawn(move || {
        let mut cmd = command_for(&path);
        cmd.arg("models")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        quiet(&mut cmd);
        let _ = tx.send(cmd.output());
    });
    let out = rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "读取模型列表超时".to_string())?
        .map_err(|e| e.to_string())?;
    let mut models: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.contains(' ') && l.contains('/'))
        .map(|l| l.to_string())
        .collect();
    models.sort();
    models.dedup();
    models.truncate(120);
    Ok(models)
}

// ---------- chat runner ----------

#[derive(Serialize, Clone, Default)]
pub struct Event {
    pub kind: String,
    pub text: String,
    pub name: String,
    pub detail: String,
    pub session_id: String,
    pub error: String,
    pub cost: f64,
    pub usage: Value,
}

impl Event {
    fn new(kind: &str) -> Self {
        Self {
            kind: kind.into(),
            ..Default::default()
        }
    }
}

#[derive(Clone)]
pub struct TurnReq {
    pub stream_id: String,
    pub agent: AgentInfo,
    pub prompt: String,
    pub cwd: String,
    pub resume: Option<String>,
    pub permission: String,
    pub model: Option<String>,
    pub with_mcp: bool,
    /// 当前在 Xin 里打开的文件/目录绝对路径（普通对话的上下文包）
    pub context: Vec<String>,
}

struct StreamProc {
    child: Child,
    canceled: bool,
    /// 非用户主动停止时记下真实原因（无输出超时 / 回合上限），随 done 事件送到 UI
    stop_note: Option<String>,
    /// 最近一次收到 agent 输出的时间，看门狗据此判断是不是真卡死了
    last_output: Arc<AtomicU64>,
}

fn streams() -> &'static Mutex<HashMap<String, Arc<Mutex<StreamProc>>>> {
    static S: OnceLock<Mutex<HashMap<String, Arc<Mutex<StreamProc>>>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

fn mcp_exe() -> Option<PathBuf> {
    if let Some(p) = crate::mcp_host::sidecar_path() {
        if p.is_file() {
            return Some(p);
        }
    }
    let p = crate::mcp_host::staged_path();
    p.is_file().then_some(p)
}

fn write_mcp_config(stream_id: &str) -> Option<PathBuf> {
    let exe = mcp_exe()?;
    let dir = std::env::temp_dir().join("xin-agent");
    std::fs::create_dir_all(&dir).ok()?;
    let safe: String = stream_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let path = dir.join(format!("{safe}.json"));
    let cfg = json!({ "mcpServers": { "xin": { "command": exe.to_string_lossy(), "args": [] } } });
    std::fs::write(&path, cfg.to_string()).ok()?;
    Some(path)
}

fn tool_detail(input: &Value) -> String {
    for key in ["file_path", "path", "command", "pattern", "query", "url", "description"] {
        if let Some(s) = input.get(key).and_then(|v| v.as_str()) {
            let s = s.replace('\n', " ");
            return s.chars().take(160).collect();
        }
    }
    let s = input.to_string().replace('\n', " ");
    s.chars().take(160).collect()
}

#[derive(Default)]
struct ParseState {
    session: String,
    text: String,
    /// 收到过流式 thinking_delta：后面的 assistant 整段就不要再重复一遍
    partial: bool,
    /// 收到过流式思考增量（thinking_delta），整段 thinking 块不再重复
    thinking_partial: bool,
    done: bool,
    cost: f64,
    usage: Value,
    /// OpenCode 服务端事件：partID -> text/reasoning/tool
    opencode_parts: HashMap<String, String>,
    /// 已经收到过 delta 的分片，最终整段更新不再重复输出
    opencode_deltas: HashSet<String>,
    /// 工具事件按 partID 去重
    opencode_tools: HashSet<String>,
    /// 只把 assistant 消息的分片作为回答输出
    opencode_assistant_messages: HashSet<String>,
}

fn parse_claude_line(line: &str, st: &mut ParseState) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    if let Some(sid) = v.get("session_id").and_then(|x| x.as_str()) {
        if !sid.is_empty() {
            st.session = sid.to_string();
        }
    }
    let ty = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let mut ev = Vec::new();
    match ty {
        "system" => {
            if v.get("subtype").and_then(|x| x.as_str()) == Some("init") {
                let mut e = Event::new("started");
                e.session_id = st.session.clone();
                ev.push(e);
            }
        }
        "stream_event" => {
            let e = &v["event"];
            if e.get("type").and_then(|x| x.as_str()) == Some("content_block_delta") {
                let d = &e["delta"];
                match d.get("type").and_then(|x| x.as_str()).unwrap_or("") {
                    "text_delta" => {
                        if let Some(t) = d.get("text").and_then(|x| x.as_str()) {
                            if !t.is_empty() {
                                st.partial = true;
                                st.text.push_str(t);
                                let mut out = Event::new("delta");
                                out.text = t.to_string();
                                ev.push(out);
                            }
                        }
                    }
                    // 扩展思考：Claude 用 thinking_delta 流式吐思考内容
                    "thinking_delta" => {
                        if let Some(t) = d.get("thinking").and_then(|x| x.as_str()) {
                            if !t.is_empty() {
                                st.thinking_partial = true;
                                let mut out = Event::new("thinking");
                                out.text = t.to_string();
                                ev.push(out);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        "assistant" => {
            if let Some(items) = v["message"]["content"].as_array() {
                for item in items {
                    match item.get("type").and_then(|x| x.as_str()).unwrap_or("") {
                        "thinking" => {
                            if !st.thinking_partial {
                                if let Some(t) = item.get("thinking").and_then(|x| x.as_str()) {
                                    if !t.is_empty() {
                                        let mut out = Event::new("thinking");
                                        out.text = t.to_string();
                                        ev.push(out);
                                    }
                                }
                            }
                        }
                        "text" => {
                            if !st.partial {
                                if let Some(t) = item.get("text").and_then(|x| x.as_str()) {
                                    if !t.is_empty() {
                                        st.text.push_str(t);
                                        let mut out = Event::new("delta");
                                        out.text = t.to_string();
                                        ev.push(out);
                                    }
                                }
                            }
                        }
                        "tool_use" => {
                            let mut out = Event::new("tool");
                            out.name = item
                                .get("name")
                                .and_then(|x| x.as_str())
                                .unwrap_or("tool")
                                .to_string();
                            out.detail = item.get("input").map(tool_detail).unwrap_or_default();
                            ev.push(out);
                        }
                        _ => {}
                    }
                }
            }
            st.partial = false;
            st.thinking_partial = false;
        }
        "result" => {
            if let Some(c) = v.get("total_cost_usd").and_then(|x| x.as_f64()) {
                st.cost = c;
            }
            if let Some(u) = v.get("usage") {
                st.usage = u.clone();
            }
            let is_error = v.get("is_error").and_then(|x| x.as_bool()).unwrap_or(false);
            let result = v.get("result").and_then(|x| x.as_str()).unwrap_or("");
            if st.text.is_empty() && !result.is_empty() {
                st.text = result.to_string();
                let mut out = Event::new("delta");
                out.text = result.to_string();
                ev.push(out);
            }
            let mut done = Event::new("done");
            done.session_id = st.session.clone();
            done.cost = st.cost;
            done.usage = st.usage.clone();
            done.text = st.text.clone();
            if is_error {
                done.error = result.to_string();
            }
            st.done = true;
            ev.push(done);
        }
        "error" => {
            let mut e = Event::new("error");
            e.error = v
                .get("error")
                .and_then(|x| x.as_str())
                .or_else(|| v.get("message").and_then(|x| x.as_str()))
                .unwrap_or("agent 报错")
                .to_string();
            ev.push(e);
        }
        _ => {}
    }
    ev
}

#[cfg(test)]
fn parse_opencode_line(line: &str, st: &mut ParseState) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    if let Some(sid) = v
        .get("sessionID")
        .and_then(|x| x.as_str())
        .or_else(|| v.get("part").and_then(|p| p.get("sessionID")).and_then(|x| x.as_str()))
    {
        if !sid.is_empty() {
            st.session = sid.to_string();
        }
    }
    let ty = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let part = &v["part"];
    let mut ev = Vec::new();
    match ty {
        "text" => {
            if let Some(t) = part.get("text").and_then(|x| x.as_str()) {
                if !t.is_empty() {
                    st.text.push_str(t);
                    let mut out = Event::new("delta");
                    out.text = t.to_string();
                    ev.push(out);
                }
            }
        }
        "tool_use" => {
            let mut out = Event::new("tool");
            out.name = part
                .get("tool")
                .and_then(|x| x.as_str())
                .unwrap_or("tool")
                .to_string();
            out.detail = part
                .get("state")
                .and_then(|s| s.get("title").or_else(|| s.get("input")))
                .map(|v| match v {
                    Value::String(s) => s.chars().take(160).collect(),
                    other => tool_detail(other),
                })
                .unwrap_or_default();
            ev.push(out);
        }
        // 部分模型的推理内容以 reasoning part 输出；有就显示，没有不影响正常回答
        "reasoning" => {
            if let Some(t) = part.get("text").and_then(|x| x.as_str()) {
                if !t.is_empty() {
                    let mut out = Event::new("thinking");
                    out.text = t.to_string();
                    ev.push(out);
                }
            }
        }
        "step_finish" => {
            if let Some(c) = part.get("cost").and_then(|x| x.as_f64()) {
                st.cost = c;
            }
            if let Some(t) = part.get("tokens") {
                st.usage = t.clone();
            }
        }
        "error" => {
            let mut e = Event::new("error");
            e.error = v
                .get("error")
                .and_then(|x| x.as_str())
                .or_else(|| v.get("message").and_then(|x| x.as_str()))
                .unwrap_or("agent 报错")
                .to_string();
            ev.push(e);
        }
        _ => {}
    }
    ev
}

fn parse_opencode_event(line: &str, st: &mut ParseState) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let props = &v["properties"];
    if let Some(sid) = props.get("sessionID").and_then(|x| x.as_str()) {
        if !sid.is_empty() {
            st.session = sid.to_string();
        }
    }
    let mut ev = Vec::new();
    match v.get("type").and_then(|x| x.as_str()).unwrap_or("") {
        "message.updated" => {
            let info = &props["info"];
            if info.get("role").and_then(|x| x.as_str()) == Some("assistant") {
                if let Some(id) = info.get("id").and_then(|x| x.as_str()) {
                    st.opencode_assistant_messages.insert(id.to_string());
                }
            }
        }
        "message.part.updated" => {
            let part = &props["part"];
            let message_id = part.get("messageID").and_then(|x| x.as_str()).unwrap_or("");
            if !message_id.is_empty() && !st.opencode_assistant_messages.contains(message_id) {
                return ev;
            }
            let part_id = part.get("id").and_then(|x| x.as_str()).unwrap_or("");
            let part_type = part.get("type").and_then(|x| x.as_str()).unwrap_or("");
            if !part_id.is_empty() {
                st.opencode_parts.insert(part_id.to_string(), part_type.to_string());
            }
            match part_type {
                "text" | "reasoning" => {
                    let already_streamed = st.opencode_deltas.contains(part_id);
                    let text = part.get("text").and_then(|x| x.as_str()).unwrap_or("");
                    if !already_streamed && !text.is_empty() {
                        if part_type == "text" {
                            st.text.push_str(text);
                        }
                        let mut out = Event::new(if part_type == "text" { "delta" } else { "thinking" });
                        out.text = text.to_string();
                        ev.push(out);
                    }
                }
                "tool" => {
                    if !part_id.is_empty() && st.opencode_tools.insert(part_id.to_string()) {
                        let mut out = Event::new("tool");
                        out.name = part.get("tool").and_then(|x| x.as_str()).unwrap_or("tool").to_string();
                        out.detail = part
                            .get("state")
                            .and_then(|s| s.get("title").or_else(|| s.get("input")))
                            .map(|value| match value {
                                Value::String(s) => s.chars().take(160).collect(),
                                other => tool_detail(other),
                            })
                            .unwrap_or_default();
                        ev.push(out);
                    }
                }
                "step-finish" => {
                    if let Some(cost) = part.get("cost").and_then(|x| x.as_f64()) {
                        st.cost = cost;
                    }
                    if let Some(tokens) = part.get("tokens") {
                        st.usage = tokens.clone();
                    }
                }
                _ => {}
            }
        }
        "message.part.delta" => {
            let message_id = props.get("messageID").and_then(|x| x.as_str()).unwrap_or("");
            if !message_id.is_empty() && !st.opencode_assistant_messages.contains(message_id) {
                return ev;
            }
            let part_id = props.get("partID").and_then(|x| x.as_str()).unwrap_or("");
            let field = props.get("field").and_then(|x| x.as_str()).unwrap_or("");
            let delta = props.get("delta").and_then(|x| x.as_str()).unwrap_or("");
            let part_type = st.opencode_parts.get(part_id).map(String::as_str).unwrap_or("");
            if field == "text" && !delta.is_empty() && matches!(part_type, "text" | "reasoning") {
                st.opencode_deltas.insert(part_id.to_string());
                if part_type == "text" {
                    st.text.push_str(delta);
                }
                let mut out = Event::new(if part_type == "text" { "delta" } else { "thinking" });
                out.text = delta.to_string();
                ev.push(out);
            }
        }
        "session.idle" => {
            st.done = true;
            let mut done = Event::new("done");
            done.session_id = st.session.clone();
            done.text = st.text.clone();
            done.cost = st.cost;
            done.usage = st.usage.clone();
            ev.push(done);
        }
        "session.error" => {
            let mut out = Event::new("error");
            out.error = props
                .get("error")
                .and_then(|error| {
                    error.get("message").and_then(|x| x.as_str())
                        .or_else(|| error.get("name").and_then(|x| x.as_str()))
                        .or_else(|| error.as_str())
                })
                .unwrap_or("OpenCode 执行失败")
                .to_string();
            ev.push(out);
        }
        _ => {}
    }
    ev
}

fn text_value(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(a) = v.as_array() {
        let mut out = String::new();
        for part in a {
            if let Some(t) = part.get("text").and_then(|x| x.as_str()) {
                out.push_str(t);
            } else if let Some(t) = part.as_str() {
                out.push_str(t);
            }
        }
        return out;
    }
    v.get("text")
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string()
}

fn parse_codex_line(line: &str, st: &mut ParseState) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    if let Some(sid) = v
        .get("thread_id")
        .and_then(|x| x.as_str())
        .or_else(|| v.get("thread").and_then(|t| t.get("id")).and_then(|x| x.as_str()))
        .or_else(|| v.get("session_id").and_then(|x| x.as_str()))
    {
        if !sid.is_empty() {
            st.session = sid.to_string();
        }
    }
    let ty = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let mut ev = Vec::new();
    match ty {
        "thread.started" | "session.created" => {
            let mut e = Event::new("started");
            e.session_id = st.session.clone();
            ev.push(e);
        }
        "item.completed" | "item.updated" => {
            let item = &v["item"];
            let kind = item.get("type").and_then(|x| x.as_str()).unwrap_or("");
            match kind {
                "reasoning" | "thinking" => {
                    let t = text_value(item.get("text").unwrap_or(&Value::Null));
                    if !t.is_empty() {
                        let mut out = Event::new("thinking");
                        out.text = t;
                        ev.push(out);
                    }
                }
                "agent_message" | "assistant_message" | "text" => {
                    let t = text_value(item.get("text").unwrap_or(&Value::Null));
                    if !t.is_empty() {
                        st.text.push_str(&t);
                        let mut out = Event::new("delta");
                        out.text = t;
                        ev.push(out);
                    }
                }
                "command_execution" | "shell" => {
                    let mut out = Event::new("tool");
                    out.name = "Bash".into();
                    out.detail = item
                        .get("command")
                        .or_else(|| item.get("input"))
                        .map(tool_detail)
                        .unwrap_or_default();
                    ev.push(out);
                }
                "file_change" | "patch" => {
                    let mut out = Event::new("tool");
                    out.name = "Edit".into();
                    out.detail = item
                        .get("changes")
                        .or_else(|| item.get("path"))
                        .map(tool_detail)
                        .unwrap_or_default();
                    ev.push(out);
                }
                "mcp_tool_call" => {
                    let mut out = Event::new("tool");
                    out.name = item
                        .get("tool")
                        .or_else(|| item.get("name"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("MCP")
                        .to_string();
                    out.detail = item.get("arguments").map(tool_detail).unwrap_or_default();
                    ev.push(out);
                }
                _ => {}
            }
        }
        "turn.completed" | "result" => {
            if let Some(u) = v.get("usage") {
                st.usage = u.clone();
            }
            st.done = true;
            let mut done = Event::new("done");
            done.session_id = st.session.clone();
            done.text = st.text.clone();
            done.usage = st.usage.clone();
            ev.push(done);
        }
        "turn.failed" | "error" => {
            let mut e = Event::new("error");
            e.error = v
                .get("error")
                .and_then(|x| x.as_str())
                .or_else(|| v.get("message").and_then(|x| x.as_str()))
                .unwrap_or("agent 报错")
                .to_string();
            ev.push(e);
        }
        _ => {}
    }
    ev
}

fn parse_gemini_line(line: &str, st: &mut ParseState) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    if let Some(sid) = v
        .get("session_id")
        .and_then(|x| x.as_str())
        .or_else(|| v.get("sessionId").and_then(|x| x.as_str()))
    {
        if !sid.is_empty() {
            st.session = sid.to_string();
        }
    }
    let ty = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let mut ev = Vec::new();
    match ty {
        "init" | "started" => {
            let mut e = Event::new("started");
            e.session_id = st.session.clone();
            ev.push(e);
        }
        "message" | "assistant" => {
            let role = v.get("role").and_then(|x| x.as_str()).unwrap_or("assistant");
            if role == "assistant" || role == "model" {
                let t = text_value(v.get("content").unwrap_or(&Value::Null));
                if !t.is_empty() {
                    st.text.push_str(&t);
                    let mut out = Event::new("delta");
                    out.text = t;
                    ev.push(out);
                }
            }
        }
        "tool_use" | "tool_call" => {
            let mut out = Event::new("tool");
            out.name = v
                .get("name")
                .or_else(|| v.get("tool_name"))
                .or_else(|| v.get("tool"))
                .and_then(|x| x.as_str())
                .unwrap_or("tool")
                .to_string();
            out.detail = v
                .get("parameters")
                .or_else(|| v.get("input"))
                .map(tool_detail)
                .unwrap_or_default();
            ev.push(out);
        }
        "result" | "finished" | "turn.completed" => {
            if let Some(u) = v.get("stats").or_else(|| v.get("usage")) {
                st.usage = u.clone();
            }
            st.done = true;
            let mut done = Event::new("done");
            done.session_id = st.session.clone();
            done.text = st.text.clone();
            done.usage = st.usage.clone();
            ev.push(done);
        }
        "error" => {
            let mut e = Event::new("error");
            e.error = v
                .get("error")
                .and_then(|x| x.as_str())
                .or_else(|| v.get("message").and_then(|x| x.as_str()))
                .unwrap_or("agent 报错")
                .to_string();
            ev.push(e);
        }
        _ => {}
    }
    ev
}

/// agent 的输出不保证是 UTF-8（Windows 工具的 GBK 报错混进 stdout 就会出问题）。
/// 逐行读原始字节再做 lossy 解码：坏字节只替换成 �，绝不能让读取提前结束——
/// 以前这里用 `lines().map_while(Result::ok)`，遇到一个非 UTF-8 字节整个回合就静默
/// 停止读流，表现正是“AI 助手干一半不动了”。
fn for_each_line<R: BufRead>(mut reader: R, mut f: impl FnMut(&str)) {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&buf);
                let text = text.trim_end_matches(|c| c == '\r' || c == '\n');
                f(text);
            }
        }
    }
}

fn emit_done(
    emit: &Arc<dyn Fn(Event) + Send + Sync>,
    st: &ParseState,
    canceled: bool,
    stop_note: Option<String>,
    error: Option<String>,
) {
    let mut e = Event::new("done");
    e.session_id = st.session.clone();
    e.text = st.text.clone();
    e.cost = st.cost;
    e.usage = st.usage.clone();
    if canceled {
        e.error = stop_note.unwrap_or_else(|| STOP_USER.to_string());
    } else if let Some(err) = error {
        e.error = err;
    }
    emit(e);
}

fn clean_mcp(path: &Option<PathBuf>) {
    if let Some(p) = path {
        let _ = std::fs::remove_file(p);
    }
}

fn context_pack(req: &mut TurnReq) -> Vec<PathBuf> {
    let mut shown: Vec<(String, bool)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for raw in req.context.iter().take(20) {
        let p = PathBuf::from(raw.trim());
        if raw.trim().is_empty() || !p.exists() {
            continue;
        }
        let key = p.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let is_dir = p.is_dir();
        shown.push((p.to_string_lossy().to_string(), is_dir));
        let dir = if is_dir {
            p.clone()
        } else {
            p.parent().map(Path::to_path_buf).unwrap_or(p.clone())
        };
        let dir_key = dir.to_string_lossy().to_ascii_lowercase();
        if dir.is_dir()
            && !dirs
                .iter()
                .any(|d| d.to_string_lossy().to_ascii_lowercase() == dir_key)
        {
            dirs.push(dir);
        }
    }
    if shown.is_empty() {
        return dirs;
    }
    let list = shown
        .iter()
        .map(|(path, is_dir)| format!("- {path}{}", if *is_dir { " (目录)" } else { "" }))
        .collect::<Vec<_>>()
        .join("\n");
    req.prompt = format!(
        "[用户当前在 Xin 里打开的内容]\n{list}\n这些是当前对话的上下文。需要时直接读取/搜索这些路径；不要修改文件，除非用户明确要求。\n\n{}",
        req.prompt
    );
    dirs.truncate(16);
    dirs
}

fn claude_cmd(req: &TurnReq, mcp: &Option<PathBuf>, extra_dirs: &[PathBuf]) -> Command {
    let mut cmd = command_for(Path::new(&req.agent.path));
    cmd.args(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
    if let Some(resume) = req.resume.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--resume", resume]);
    }
    let mode = match req.permission.as_str() {
        "full" => "bypassPermissions",
        _ => "dontAsk",
    };
    cmd.args(["--permission-mode", mode]);
    let read_tools = "Read,Grep,Glob,LS,ToolSearch,mcp__xin__list_projects,mcp__xin__get_module_map,mcp__xin__get_analysis_status";
    let doc_tools = format!(
        "{read_tools},mcp__xin__scan_project,mcp__xin__propose_modules,mcp__xin__save_module_analysis,mcp__xin__write_project_doc"
    );
    match req.permission.as_str() {
        "full" => {}
        "read" => {
            cmd.args(["--allowedTools", read_tools]);
            cmd.args(["--disallowedTools", "Edit,Write,Bash,NotebookEdit"]);
            cmd.args(["--permission-prompts", "none"]);
        }
        _ => {
            cmd.args(["--allowedTools", doc_tools.as_str()]);
            cmd.args(["--disallowedTools", "Edit,Write,Bash,NotebookEdit"]);
            cmd.args(["--permission-prompts", "none"]);
        }
    }
    if let Some(p) = mcp {
        cmd.arg("--mcp-config").arg(p);
    }
    for dir in extra_dirs {
        if !dir
            .to_string_lossy()
            .eq_ignore_ascii_case(req.cwd.as_str())
        {
            cmd.arg("--add-dir").arg(dir);
        }
    }
    cmd.args(["--append-system-prompt", SYSTEM_PROMPT]);
    if let Some(model) = req.model.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--model", model]);
    }
    cmd.args(["--max-budget-usd", "2"]);
    cmd.arg(&req.prompt);
    cmd
}

fn opencode_server(req: TurnReq, emit: Arc<dyn Fn(Event) + Send + Sync>) -> Result<(), String> {
    use reqwest::blocking::Client;

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("选择 OpenCode 端口失败：{e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    drop(listener);

    let mut cmd = command_for(Path::new(&req.agent.path));
    cmd.args(["serve", "--hostname", "127.0.0.1", "--port", &port.to_string()])
        .current_dir(&req.cwd)
        .env_remove("OPENCODE_SERVER_PASSWORD")
        .env_remove("OPENCODE_SERVER_USERNAME")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    match req.permission.as_str() {
        "read" => {
            cmd.env("OPENCODE_PERMISSION", r#"{"edit":"deny","bash":"deny"}"#);
        }
        "full" => {
            cmd.env("OPENCODE_PERMISSION", r#"{"*":"allow"}"#);
        }
        _ => {
            cmd.env("OPENCODE_PERMISSION", r#"{"edit":"deny","bash":"deny"}"#);
        }
    }
    quiet(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("启动 OpenCode 服务失败：{e}"))?;
    let stderr = child.stderr.take();
    let last_output = Arc::new(AtomicU64::new(now_ms()));
    let proc = Arc::new(Mutex::new(StreamProc {
        child,
        canceled: false,
        stop_note: None,
        last_output: last_output.clone(),
    }));
    streams()
        .lock()
        .map_err(|e| e.to_string())?
        .insert(req.stream_id.clone(), proc.clone());
    spawn_watchdog(req.stream_id.clone());

    let stderr_buf = Arc::new(Mutex::new(String::new()));
    if let Some(err) = stderr {
        let buffer = stderr_buf.clone();
        let beat = last_output.clone();
        std::thread::spawn(move || {
            for_each_line(BufReader::new(err), |line| {
                beat.store(now_ms(), Ordering::Relaxed);
                let mut text = buffer.lock().unwrap();
                if text.len() < 8192 {
                    text.push_str(line);
                    text.push('\n');
                }
            });
        });
    }

    let stream_id = req.stream_id.clone();
    let base = format!("http://127.0.0.1:{port}");
    let emit2 = emit.clone();
    let stderr2 = stderr_buf.clone();
    let beat2 = last_output.clone();
    std::thread::spawn(move || {
        let mut st = ParseState::default();
        let mut failure = None;
        let api_client = Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| Client::new());
        let ready_client = Client::builder()
            .timeout(Duration::from_millis(500))
            .build()
            .unwrap_or_else(|_| Client::new());
        let mut ready = false;
        for _ in 0..120 {
            if ready_client.get(format!("{base}/session")).send().map(|r| r.status().is_success()).unwrap_or(false) {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !ready {
            let detail = stderr2.lock().map(|s| s.trim().to_string()).unwrap_or_default();
            failure = Some(if detail.is_empty() { "OpenCode 服务启动超时".to_string() } else { detail.chars().take(600).collect() });
        }

        let mut session_id = req.resume.clone().unwrap_or_default();
        if failure.is_none() && (session_id.is_empty()
            || !api_client.get(format!("{base}/session/{session_id}")).send().map(|r| r.status().is_success()).unwrap_or(false))
        {
            match api_client.post(format!("{base}/session")).json(&json!({})).send() {
                Ok(response) if response.status().is_success() => {
                    session_id = response.json::<Value>().ok().and_then(|v| v.get("id").and_then(|x| x.as_str()).map(str::to_string)).unwrap_or_default();
                }
                Ok(response) => failure = Some(format!("创建 OpenCode 会话失败（{}）", response.status())),
                Err(error) => failure = Some(format!("创建 OpenCode 会话失败：{error}")),
            }
        }
        if failure.is_none() && session_id.is_empty() {
            failure = Some("OpenCode 没有返回会话编号".into());
        }

        let event_client = Client::new();
        let mut event_response = None;
        if failure.is_none() {
            match event_client.get(format!("{base}/event")).send() {
                Ok(response) if response.status().is_success() => event_response = Some(response),
                Ok(response) => failure = Some(format!("订阅 OpenCode 事件失败（{}）", response.status())),
                Err(error) => failure = Some(format!("订阅 OpenCode 事件失败：{error}")),
            }
        }

        if failure.is_none() {
            st.session = session_id.clone();
            let mut started = Event::new("started");
            started.session_id = session_id.clone();
            emit2(started);

            let mut body = json!({
                "parts": [{ "type": "text", "text": req.prompt }],
                "agent": if req.permission == "read" { "plan" } else { "build" }
            });
            if let Some(model) = req.model.as_deref().filter(|model| !model.is_empty()) {
                if let Some((provider, model_id)) = model.split_once('/') {
                    body["model"] = json!({ "providerID": provider, "modelID": model_id });
                }
            }
            let prompt_url = format!("{base}/session/{session_id}/message");
            let prompt_client = api_client.clone();
            let prompt_failure = Arc::new(Mutex::new(None::<String>));
            let prompt_failure2 = prompt_failure.clone();
            std::thread::spawn(move || {
                if let Ok(response) = prompt_client.post(prompt_url).json(&body).send() {
                    if !response.status().is_success() {
                        *prompt_failure2.lock().unwrap() = Some(format!("OpenCode 提交任务失败（{}）", response.status()));
                    }
                }
            });

            if let Some(response) = event_response {
                for line in BufReader::new(response).lines() {
                    let Ok(line) = line else { break };
                    beat2.store(now_ms(), Ordering::Relaxed);
                    let Some(data) = line.strip_prefix("data: ") else { continue };
                    if let Some(error) = prompt_failure.lock().unwrap().clone() {
                        failure = Some(error);
                        break;
                    }
                    for event in parse_opencode_event(data, &mut st) {
                        let is_done = event.kind == "done";
                        let is_error = event.kind == "error";
                        if is_error {
                            failure = Some(event.error.clone());
                        }
                        emit_stream_event(event, &emit2, 24);
                        if is_done || is_error {
                            break;
                        }
                    }
                    if st.done || failure.is_some() {
                        break;
                    }
                }
            }
        }

        let (canceled, stop_note) = {
            let pid = {
                let guard = proc.lock().unwrap();
                guard.child.id()
            };
            #[cfg(windows)]
            {
                let mut kill = Command::new("taskkill");
                kill.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
                quiet(&mut kill);
                let _ = kill.status();
            }
            #[cfg(not(windows))]
            let _ = pid;
            let mut guard = proc.lock().unwrap();
            let _ = guard.child.kill();
            let _ = guard.child.wait();
            (guard.canceled, guard.stop_note.clone())
        };
        streams().lock().ok().and_then(|mut map| map.remove(&stream_id));
        if !st.done {
            if failure.is_none() {
                let detail = stderr2.lock().map(|s| s.trim().to_string()).unwrap_or_default();
                failure = Some(if detail.is_empty() { "OpenCode 事件流已断开".into() } else { detail.chars().take(600).collect() });
            }
            emit_done(&emit2, &st, canceled, stop_note, failure);
        }
    });
    Ok(())
}

fn codex_cmd(req: &TurnReq) -> Command {
    let mut cmd = command_for(Path::new(&req.agent.path));
    cmd.arg("exec");
    if let Some(resume) = req.resume.as_deref().filter(|s| !s.is_empty()) {
        cmd.arg("resume").arg(resume);
    }
    cmd.args(["--json", "--cd"]).arg(&req.cwd);
    let sandbox = match req.permission.as_str() {
        "read" => "read-only",
        "full" => "danger-full-access",
        _ => "workspace-write",
    };
    cmd.args(["--skip-git-repo-check", "--sandbox", sandbox]);
    if let Some(model) = req.model.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--model", model]);
    }
    cmd.arg(&req.prompt);
    cmd
}

fn gemini_cmd(req: &TurnReq) -> Command {
    let mut cmd = command_for(Path::new(&req.agent.path));
    cmd.args(["-p", &req.prompt, "--output-format", "stream-json"]);
    let approval = match req.permission.as_str() {
        "read" => "plan",
        "full" => "yolo",
        _ => "default",
    };
    cmd.args(["--approval-mode", approval]);
    if let Some(resume) = req.resume.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--resume", resume]);
    }
    if let Some(model) = req.model.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--model", model]);
    }
    cmd
}

fn cursor_cmd(req: &TurnReq) -> Command {
    let mut cmd = command_for(Path::new(&req.agent.path));
    cmd.args(["-p", &req.prompt, "--output-format", "stream-json", "--verbose"]);
    if let Some(resume) = req.resume.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--resume", resume]);
    }
    if req.permission == "full" {
        cmd.arg("--force");
    }
    if let Some(model) = req.model.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--model", model]);
    }
    cmd
}

fn text_cmd(req: &TurnReq, args: &[&str]) -> Command {
    let mut cmd = command_for(Path::new(&req.agent.path));
    cmd.args(args).arg(&req.prompt);
    cmd
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
                continue;
            }
        }
        if c != '\r' {
            out.push(c);
        }
    }
    out
}

fn parse_text_line(line: &str, st: &mut ParseState) -> Vec<Event> {
    let text = strip_ansi(line);
    let text = text.trim_end();
    if text.trim().is_empty() {
        return Vec::new();
    }
    st.text.push_str(text);
    st.text.push('\n');
    let mut out = Event::new("delta");
    out.text = format!("{text}\n");
    vec![out]
}

/// 原生增量事件原样透传；只能返回整段文本的 Agent 自动拆成连续增量。
/// 这样前端不需要区分 Agent 类型，所有回答都会逐步显示。
fn emit_stream_event(event: Event, emit: &Arc<dyn Fn(Event) + Send + Sync>, delay_ms: u64) {
    if event.kind != "delta" || event.text.chars().count() <= 32 {
        emit(event);
        return;
    }
    let chars: Vec<char> = event.text.chars().collect();
    let chunk_size = 24;
    let chunks = (chars.len() + chunk_size - 1) / chunk_size;
    let delay = (1800 / chunks as u64).clamp(4, 24).min(delay_ms);
    for part in chars.chunks(chunk_size) {
        let mut out = event.clone();
        out.text = part.iter().collect();
        emit(out);
        if delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
    }
}

fn run_stream(
    mut cmd: Command,
    req: &TurnReq,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
    parse: fn(&str, &mut ParseState) -> Vec<Event>,
    cleanup: Option<PathBuf>,
) -> Result<(), String> {
    cmd.current_dir(&req.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    quiet(&mut cmd);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            clean_mcp(&cleanup);
            return Err(format!("启动 agent 失败：{e}"));
        }
    };
    let last_output = Arc::new(AtomicU64::new(now_ms()));
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let proc = Arc::new(Mutex::new(StreamProc {
        child,
        canceled: false,
        stop_note: None,
        last_output: last_output.clone(),
    }));
    streams()
        .lock()
        .map_err(|e| e.to_string())?
        .insert(req.stream_id.clone(), proc.clone());

    spawn_watchdog(req.stream_id.clone());

    let stderr_buf = Arc::new(Mutex::new(String::new()));
    if let Some(err) = stderr {
        let buf = stderr_buf.clone();
        let beat = last_output.clone();
        std::thread::spawn(move || {
            for_each_line(BufReader::new(err), |line| {
                beat.store(now_ms(), Ordering::Relaxed);
                let mut b = buf.lock().unwrap();
                if b.len() < 8192 {
                    b.push_str(line);
                    b.push('\n');
                }
            });
        });
    }

    let sid = req.stream_id.clone();
    let emit2 = emit.clone();
    let cleanup2 = cleanup.clone();
    let stderr2 = stderr_buf.clone();
    let beat2 = last_output.clone();
    std::thread::spawn(move || {
        let mut st = ParseState::default();
        if let Some(out) = stdout {
            for_each_line(BufReader::new(out), |line| {
                beat2.store(now_ms(), Ordering::Relaxed);
                for ev in parse(line, &mut st) {
                    if ev.kind == "done" {
                        clean_mcp(&cleanup2);
                    }
                    emit_stream_event(ev, &emit2, 24);
                }
            });
        }
        let proc = streams().lock().ok().and_then(|mut m| m.remove(&sid));
        let (canceled, stop_note) = proc
            .as_ref()
            .and_then(|p| p.lock().ok().map(|p| (p.canceled, p.stop_note.clone())))
            .unwrap_or((false, None));
        let status = proc.and_then(|p| {
            let mut guard = p.lock().ok()?;
            guard.child.wait().ok()
        });
        clean_mcp(&cleanup2);
        if !st.done {
            let err = stderr2.lock().map(|b| b.trim().to_string()).unwrap_or_default();
            let success = status.as_ref().map(|s| s.success()).unwrap_or(false);
            let msg = if !err.is_empty() {
                err.chars().take(600).collect::<String>()
            } else if success {
                String::new()
            } else {
                status
                    .map(|s| format!("agent 退出（{}）", s))
                    .unwrap_or_else(|| "agent 已退出".into())
            };
            emit_done(
                &emit2,
                &st,
                canceled,
                stop_note,
                if canceled || msg.is_empty() { None } else { Some(msg) },
            );
        }
    });
    Ok(())
}

/// 每个回合挂一个看门狗。它只在两种情况下收手：长时间完全没有输出，或超过回合上限；
/// 只要 agent 还在出东西就一直让它跑，不会再像以前那样一刀切 180 秒。
fn spawn_watchdog(stream_id: String) {
    std::thread::spawn(move || {
        let started = now_ms();
        loop {
            std::thread::sleep(WATCHDOG_TICK);
            let Some(proc) = streams()
                .lock()
                .ok()
                .and_then(|m| m.get(&stream_id).cloned())
            else {
                return; // 回合已经结束
            };
            let last = match proc.lock() {
                Ok(p) => p.last_output.load(Ordering::Relaxed),
                Err(_) => return,
            };
            let now = now_ms();
            match watchdog_action(now.saturating_sub(last), now.saturating_sub(started)) {
                WatchdogAction::Wait => {}
                WatchdogAction::Idle => {
                    cancel_with(&stream_id, &idle_note());
                    return;
                }
                WatchdogAction::MaxTurn => {
                    cancel_with(&stream_id, &max_turn_note());
                    return;
                }
            }
        }
    });
}

pub fn start_turn(
    mut req: TurnReq,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
) -> Result<(), String> {
    if !chat_supported(&req.agent.kind) {
        return Err(format!("暂不支持在 Xin 里对话：{}", req.agent.name));
    }
    let cwd = PathBuf::from(&req.cwd);
    if !cwd.is_dir() {
        return Err(format!("工作目录不存在：{}", req.cwd));
    }
    let extra_dirs = context_pack(&mut req);
    let (cmd, parse, cleanup): (Command, fn(&str, &mut ParseState) -> Vec<Event>, Option<PathBuf>) =
        match family_of(&req.agent.kind) {
            "claude" => {
                let mcp = if req.with_mcp { write_mcp_config(&req.stream_id) } else { None };
                (claude_cmd(&req, &mcp, &extra_dirs), parse_claude_line, mcp)
            }
            "opencode" => return opencode_server(req.clone(), emit.clone()),
            "codex" => (codex_cmd(&req), parse_codex_line, None),
            "gemini" => (gemini_cmd(&req), parse_gemini_line, None),
            "cursor" => (cursor_cmd(&req), parse_claude_line, None),
            "text" => {
                let spec = spec_for(&req.agent.kind)
                    .ok_or_else(|| format!("没有 {} 的命令模板", req.agent.name))?;
                (text_cmd(&req, spec.args), parse_text_line, None)
            }
            _ => return Err(format!("暂不支持在 Xin 里对话：{}", req.agent.name)),
        };
    run_stream(cmd, &req, emit, parse, cleanup)
}

pub fn cancel(stream_id: &str) {
    cancel_with(stream_id, STOP_USER);
}

/// 停掉一个回合。`note` 会作为 done 事件的文案送到 UI，
/// 这样“用户点了停止”和“看门狗自动停”能区分开。
fn cancel_with(stream_id: &str, note: &str) {
    let proc = streams()
        .lock()
        .ok()
        .and_then(|m| m.get(stream_id).cloned());
    let Some(proc) = proc else { return };

    let pid = {
        let mut p = match proc.lock() {
            Ok(p) => p,
            Err(_) => return,
        };
        p.canceled = true;
        if p.stop_note.is_none() {
            p.stop_note = Some(note.to_string());
        }
        p.child.id()
    };
    #[cfg(windows)]
    {
        // 桌面应用自身没有控制台：拉起 taskkill 不加 CREATE_NO_WINDOW 会闪一个黑窗口。
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        quiet(&mut c);
        let _ = c.status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).status();
    }
}

/// App exit: don't leave headless agent children behind.
pub fn cancel_all() {
    let ids: Vec<String> = streams()
        .lock()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    for id in ids {
        cancel(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_final_text_is_streamed_for_every_agent() {
        let (tx, rx) = mpsc::channel();
        let emit: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |event| {
            tx.send(event).unwrap();
        });
        let mut event = Event::new("delta");
        event.text = "流".repeat(100);
        emit_stream_event(event, &emit, 0);
        drop(emit);
        let parts: Vec<Event> = rx.iter().collect();
        assert!(parts.len() > 1, "整段文本必须拆成多个增量");
        assert_eq!(parts.iter().map(|part| part.text.as_str()).collect::<String>(), "流".repeat(100));
    }

    #[test]
    fn opencode_server_events_stream_deltas_without_duplicate_final_text() {
        let mut st = ParseState::default();
        let user_part = r#"{"type":"message.part.updated","properties":{"sessionID":"ses_1","part":{"id":"prt_user","messageID":"msg_user","type":"text","text":"用户的问题"}}}"#;
        assert!(parse_opencode_event(user_part, &mut st).is_empty());
        assert!(st.text.is_empty());
        let assistant = r#"{"type":"message.updated","properties":{"sessionID":"ses_1","info":{"id":"msg_assistant","role":"assistant"}}}"#;
        assert!(parse_opencode_event(assistant, &mut st).is_empty());
        let started = r#"{"type":"message.part.updated","properties":{"sessionID":"ses_1","part":{"id":"prt_1","messageID":"msg_assistant","type":"text","text":""}}}"#;
        assert!(parse_opencode_event(started, &mut st).is_empty());
        let first = r#"{"type":"message.part.delta","properties":{"sessionID":"ses_1","partID":"prt_1","field":"text","delta":"物流"}}"#;
        let ev = parse_opencode_event(first, &mut st);
        assert_eq!(ev[0].kind, "delta");
        assert_eq!(ev[0].text, "物流");
        let second = r#"{"type":"message.part.delta","properties":{"sessionID":"ses_1","partID":"prt_1","field":"text","delta":"运输"}}"#;
        let ev = parse_opencode_event(second, &mut st);
        assert_eq!(ev[0].text, "运输");
        assert_eq!(st.text, "物流运输");
        let finished = r#"{"type":"message.part.updated","properties":{"sessionID":"ses_1","part":{"id":"prt_1","type":"text","text":"物流运输"}}}"#;
        assert!(parse_opencode_event(finished, &mut st).is_empty());
        let idle = r#"{"type":"session.idle","properties":{"sessionID":"ses_1"}}"#;
        let ev = parse_opencode_event(idle, &mut st);
        assert_eq!(ev[0].kind, "done");
        assert_eq!(ev[0].text, "物流运输");
        assert!(st.done);
    }

    #[test]
    fn opencode_wire_parses_text_tool_and_session() {
        let mut st = ParseState::default();
        let started = r#"{"type":"step_start","sessionID":"ses_1","part":{"type":"step-start"}}"#;
        assert!(parse_opencode_line(started, &mut st).is_empty());
        assert_eq!(st.session, "ses_1");
        let tool = r#"{"type":"tool_use","sessionID":"ses_1","part":{"type":"tool","tool":"read","state":{"title":"README.md","input":{"filePath":"README.md"}}}}"#;
        let ev = parse_opencode_line(tool, &mut st);
        assert_eq!(ev[0].kind, "tool");
        assert_eq!(ev[0].name, "read");
        assert!(ev[0].detail.contains("README"));
        let text = r#"{"type":"text","sessionID":"ses_1","part":{"type":"text","text":"可以"}}"#;
        let ev = parse_opencode_line(text, &mut st);
        assert_eq!(ev[0].kind, "delta");
        assert_eq!(ev[0].text, "可以");
        assert_eq!(st.text, "可以");
        let finish = r#"{"type":"step_finish","sessionID":"ses_1","part":{"type":"step-finish","cost":0.01,"tokens":{"input":1,"output":2}}}"#;
        parse_opencode_line(finish, &mut st);
        assert!((st.cost - 0.01).abs() < 0.0001);
    }

    #[test]
    fn codex_wire_parses_agent_and_turn() {
        let mut st = ParseState::default();
        let start = r#"{"type":"thread.started","thread_id":"th_1"}"#;
        let ev = parse_codex_line(start, &mut st);
        assert_eq!(ev[0].kind, "started");
        assert_eq!(st.session, "th_1");
        let msg = r#"{"type":"item.completed","item":{"type":"agent_message","text":"你好"}}"#;
        let ev = parse_codex_line(msg, &mut st);
        assert_eq!(ev[0].kind, "delta");
        assert_eq!(st.text, "你好");
        let done = r#"{"type":"turn.completed","usage":{"input_tokens":3,"output_tokens":4}}"#;
        let ev = parse_codex_line(done, &mut st);
        assert_eq!(ev[0].kind, "done");
        assert!(st.done);
    }

    #[test]
    fn gemini_wire_parses_message_and_result() {
        let mut st = ParseState::default();
        let init = r#"{"type":"init","session_id":"g_1"}"#;
        let ev = parse_gemini_line(init, &mut st);
        assert_eq!(ev[0].kind, "started");
        assert_eq!(st.session, "g_1");
        let msg = r#"{"type":"message","role":"assistant","content":"好的"}"#;
        let ev = parse_gemini_line(msg, &mut st);
        assert_eq!(ev[0].kind, "delta");
        assert_eq!(st.text, "好的");
        let done = r#"{"type":"result","stats":{"tokens":5}}"#;
        let ev = parse_gemini_line(done, &mut st);
        assert_eq!(ev[0].kind, "done");
        assert!(st.done);
    }

    #[test]
    fn supported_and_experimental_matrix() {
        assert!(chat_supported("claude"));
        assert!(chat_supported("opencode"));
        assert!(chat_supported("codex"));
        assert!(chat_supported("aider"));
        assert!(chat_supported("goose"));
        assert!(chat_supported("copilot"));
        assert!(!chat_supported("tabnine"));
        assert!(!is_experimental("claude"));
        assert!(!is_experimental("opencode"));
        assert!(is_experimental("gemini"));
        assert!(is_experimental("aider"));
    }

    #[test]
    fn watchdog_only_stops_on_idle_or_turn_cap() {
        let idle = IDLE_TIMEOUT.as_millis() as u64;
        let cap = MAX_TURN.as_millis() as u64;
        assert_eq!(watchdog_action(0, 0), WatchdogAction::Wait);
        assert_eq!(watchdog_action(1_000, 30 * 60_000), WatchdogAction::Wait);
        assert_eq!(watchdog_action(idle - 1, cap - 1), WatchdogAction::Wait);
        assert_eq!(watchdog_action(idle, 1_000), WatchdogAction::Idle);
        assert_eq!(watchdog_action(idle - 1, cap), WatchdogAction::MaxTurn);
    }

    /// 以前这里是硬性 180 秒一刀切，正常干活的长任务会被拦腰砍断。
    #[test]
    fn long_running_turns_are_not_cut_at_three_minutes() {
        let three_min = 180_000u64;
        assert_eq!(watchdog_action(0, three_min), WatchdogAction::Wait);
        assert_eq!(watchdog_action(1_000, three_min), WatchdogAction::Wait);
        assert_eq!(watchdog_action(1_000, 30 * 60_000), WatchdogAction::Wait);
    }

    #[test]
    fn stop_notes_say_what_happened() {
        assert!(idle_note().contains("没有任何输出"));
        assert!(idle_note().contains(&(IDLE_TIMEOUT.as_secs() / 60).to_string()));
        assert!(max_turn_note().contains("单个回合超过"));
        assert!(max_turn_note().contains(&(MAX_TURN.as_secs() / 3600).to_string()));
    }

    /// agent 吐出的非 UTF-8 字节（Windows 工具的 GBK 报错）不能让读流提前结束。
    #[test]
    fn line_reader_survives_non_utf8_output() {
        let raw: Vec<u8> = {
            let mut v = vec![0xD5, 0xFD, 0xD4, 0xDA, b' ', b'p', b'i', b'n', b'g'];
            v.extend_from_slice(b"\r\n");
            v.extend_from_slice(b"ok\n");
            v
        };
        let mut lines: Vec<String> = Vec::new();
        for_each_line(std::io::Cursor::new(raw), |l| lines.push(l.to_string()));
        assert_eq!(lines.len(), 2, "坏字节之后的行也要读到");
        assert!(lines[0].ends_with(" ping"));
        assert_eq!(lines[1], "ok");
    }

    #[cfg(windows)]
    fn test_request(stream_id: String) -> TurnReq {
        TurnReq {
            stream_id,
            agent: crate::core::AgentInfo {
                id: "test-agent".into(),
                name: "测试".into(),
                kind: "claude".into(),
                path: "cmd.exe".into(),
                version: String::new(),
                chat: true,
                experimental: false,
                source: "manual".into(),
                last_seen: 0,
            },
            prompt: String::new(),
            cwd: std::env::temp_dir().to_string_lossy().to_string(),
            resume: None,
            permission: "edit".into(),
            model: None,
            with_mcp: false,
            context: Vec::new(),
        }
    }

    #[cfg(windows)]
    fn wait_for_done(events: &Arc<Mutex<Vec<Event>>>) -> Event {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            if let Ok(v) = events.lock() {
                if let Some(done) = v.iter().find(|e| e.kind == "done") {
                    return done.clone();
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "回合没有在 20 秒内结束"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// 真跑一个进程走完整条流式链路：正常结束的回合不能被当成“已停止”，
    /// 也不能被看门狗当成卡死打断。
    #[cfg(windows)]
    #[test]
    fn runner_streams_real_process_and_ends_clean() {
        let req = test_request(format!("test-stream-{}", std::process::id()));
        let events: Arc<Mutex<Vec<Event>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let emit: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |e| {
            if let Ok(mut v) = sink.lock() {
                v.push(e);
            }
        });
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "echo hello"]);
        run_stream(cmd, &req, emit, parse_text_line, None).expect("run_stream");
        let done = wait_for_done(&events);
        assert_eq!(done.error, "", "正常跑完的回合不该被当成已停止");
        let evs = events.lock().unwrap();
        assert!(evs
            .iter()
            .any(|e| e.kind == "delta" && e.text.contains("hello")));
    }

    /// 用户点停止时，done 事件要带上“已停止”这个原因，UI 才知道是谁停的。
    #[cfg(windows)]
    #[test]
    fn user_stop_reports_stopped_reason() {
        let req = test_request(format!("test-stop-{}", std::process::id()));
        let id = req.stream_id.clone();
        let events: Arc<Mutex<Vec<Event>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let emit: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |e| {
            if let Ok(mut v) = sink.lock() {
                v.push(e);
            }
        });
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "ping", "-n", "20", "127.0.0.1"]);
        run_stream(cmd, &req, emit, parse_text_line, None).expect("run_stream");
        std::thread::sleep(Duration::from_millis(400));
        cancel(&id);
        let done = wait_for_done(&events);
        assert_eq!(done.error, STOP_USER);
    }

    #[test]
    fn context_pack_prefixes_open_paths_and_adds_dirs() {
        let root = std::env::temp_dir().join(format!("xin-ctx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("dir")).unwrap();
        std::fs::write(root.join("a.txt"), "a").unwrap();
        let file = root.join("a.txt").to_string_lossy().to_string();
        let dir = root.join("dir").to_string_lossy().to_string();
        let mut req = TurnReq {
            stream_id: "t".into(),
            agent: AgentInfo {
                id: "a".into(),
                name: "Fake".into(),
                kind: "claude".into(),
                path: "fake".into(),
                version: "1".into(),
                chat: true,
                experimental: false,
                source: "auto".into(),
                last_seen: 0,
            },
            prompt: "hi".into(),
            cwd: root.to_string_lossy().to_string(),
            resume: None,
            permission: "full".into(),
            model: None,
            with_mcp: false,
            context: vec![file.clone(), dir.clone()],
        };
        let dirs = context_pack(&mut req);
        assert!(req.prompt.contains("[用户当前在 Xin 里打开的内容]"), "{}", req.prompt);
        assert!(req.prompt.contains(&file));
        assert!(req.prompt.contains(&dir));
        assert!(req.prompt.ends_with("hi"));
        assert!(dirs.iter().any(|d| d.to_string_lossy() == root.to_string_lossy()));
        assert!(dirs.iter().any(|d| d.to_string_lossy() == dir));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn catalog_is_broad_and_maps_short_binaries() {
        let c = catalog();
        assert!(c.len() >= 30, "catalog should cover mainstream CLIs");
        assert!(c.iter().filter(|x| x.chat).count() >= 20, "at least 20 chat templates");
        assert_eq!(kind_of(r"C:\tools\q.exe"), "q");
        assert_eq!(kind_of(r"C:\tools\cursor-agent.exe"), "cursor");
        assert_eq!(kind_of(r"C:\tools\gpt-engineer.exe"), "gpt-engineer");
    }

    #[test]
    fn refreshes_old_agent_flags() {
        let mut items = vec![AgentInfo {
            id: "o".into(),
            name: "OpenCode".into(),
            kind: "opencode".into(),
            path: "opencode".into(),
            version: "1".into(),
            chat: false,
            experimental: true,
            source: "auto".into(),
            last_seen: 0,
        }];
        refresh_flags(&mut items);
        assert!(items[0].chat);
        assert!(!items[0].experimental);
    }

    #[test]
    fn known_model_aliases() {
        let a = AgentInfo {
            id: "x".into(),
            name: "Claude Code".into(),
            kind: "claude".into(),
            path: "claude".into(),
            version: "1".into(),
            chat: true,
            experimental: false,
            source: "auto".into(),
            last_seen: 0,
        };
        let m = models_for(&a).unwrap();
        assert!(m.iter().any(|x| x == "sonnet"));
    }

    #[test]
    fn claude_wire_parses_streamed_thinking_once() {
        let mut st = ParseState::default();
        let delta = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"先看目录"}}}"#;
        let ev = parse_claude_line(delta, &mut st);
        assert_eq!(ev[0].kind, "thinking");
        assert_eq!(ev[0].text, "先看目录");
        // 流式增量已经给过，assistant 整段里的 thinking 块不能再重复一遍
        let full = r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"先看目录"}]}}"#;
        assert!(parse_claude_line(full, &mut st).iter().all(|e| e.kind != "thinking"));
        // 没有流式增量（旧版 CLI）时，整段 thinking 必须显示
        let mut fresh = ParseState::default();
        let ev = parse_claude_line(full, &mut fresh);
        assert_eq!(ev[0].kind, "thinking");
        assert_eq!(ev[0].text, "先看目录");
    }

    #[test]
    fn opencode_and_codex_map_reasoning_parts() {
        let mut st = ParseState::default();
        let line = r#"{"type":"reasoning","sessionID":"s","part":{"type":"reasoning","text":"想一想"}}"#;
        let ev = parse_opencode_line(line, &mut st);
        assert_eq!(ev[0].kind, "thinking");
        assert_eq!(ev[0].text, "想一想");
        let mut st2 = ParseState::default();
        let codex = r#"{"type":"item.completed","thread_id":"t","item":{"type":"reasoning","text":[{"type":"text","text":"推理中"}]}}"#;
        let ev = parse_codex_line(codex, &mut st2);
        assert_eq!(ev[0].kind, "thinking");
        assert_eq!(ev[0].text, "推理中");
    }
}
