import { useEffect, useState } from "react";
import { Copy, Terminal } from "lucide-react";
import { api } from "../api";
import type { McpSettings } from "../api";
import { copyText } from "../clipboard";

const TOOLS: { name: string; kind: "read" | "write" | "destructive"; label: string }[] = [
  { name: "list_pages", kind: "read", label: "列出页面" },
  { name: "list_folders", kind: "read", label: "列出文件夹" },
  { name: "read_page", kind: "read", label: "读取页面" },
  { name: "search", kind: "read", label: "全文搜索" },
  { name: "db_list", kind: "read", label: "列出数据库" },
  { name: "list_tasks", kind: "read", label: "列出任务" },
  { name: "list_projects", kind: "read", label: "列出项目" },
  { name: "get_module_map", kind: "read", label: "读取模块地图" },
  { name: "get_analysis_status", kind: "read", label: "分析进度" },
  { name: "create_page", kind: "write", label: "新建页面" },
  { name: "update_page", kind: "write", label: "更新页面" },
  { name: "create_task", kind: "write", label: "新建任务" },
  { name: "update_task", kind: "write", label: "更新任务" },
  { name: "delete_task", kind: "destructive", label: "删除任务" },
  { name: "scan_project", kind: "write", label: "扫描项目" },
  { name: "propose_modules", kind: "write", label: "提交模块提案" },
  { name: "confirm_modules", kind: "write", label: "确认模块范围" },
  { name: "save_module_analysis", kind: "write", label: "保存模块分析" },
  { name: "write_project_doc", kind: "write", label: "写项目文档" },
];

const POLICY_LABEL: Record<string, string> = { read: "只读", rw: "读写", all: "全部" };

/** 能力级别做成页签：原来是个下拉框，选项说明藏在展开里，看不到当前含义 */
const POLICY_TABS: { key: string; label: string; hint: string }[] = [
  { key: "read", label: "只读", hint: "只开放查询类工具：列页面、读页面、搜索、列数据库、列任务。" },
  { key: "rw", label: "读写", hint: "可以建 / 改页面和任务，不含删除类。" },
  { key: "all", label: "全部", hint: "含删除类操作，agent 能清数据，用前想清楚。" },
];

/**
 * MCP 没有「通用标准格式」：`mcpServers` + {command,args} 是事实上的通用块
 * （Claude Desktop / Claude Code / Cursor / Cline / Roo / Windsurf 都一样），
 * VS Code 例外——它的键叫 `servers`，而且要求 `type: "stdio"`。
 */
type TargetKey = "generic" | "claude" | "cursor" | "cline" | "windsurf" | "vscode";

const TARGETS: { key: TargetKey; label: string; note: string }[] = [
  { key: "generic", label: "通用", note: "任何支持 mcpServers 的客户端：Claude Desktop / Claude Code / Cursor / Cline / Roo / Windsurf / Continue…" },
  { key: "claude", label: "Claude", note: "Claude Desktop 的 claude_desktop_config.json" },
  { key: "cursor", label: "Cursor", note: "Cursor 的全局 mcp.json（项目里则放 .cursor/mcp.json）" },
  { key: "cline", label: "Cline", note: "VS Code 里 Cline 的 MCP 设置（也可在扩展 UI 里点 Edit JSON）" },
  { key: "windsurf", label: "Windsurf", note: "Windsurf 的 mcp_config.json" },
  { key: "vscode", label: "VS Code", note: "VS Code 原生 MCP：键是 servers，并要 type: stdio" },
];

/**
 * MCP 能力控制。权限是二元的：允许就立即执行，不允许直接报错——
 * 没有审批队列（2024 版 spec 里的 approval/diff 这里不做）。
 */
export default function McpPanel() {
  const [cfg, setCfg] = useState<McpSettings | null>(null);
  const [msg, setMsg] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  /** 一键复制配置：独立 xin-mcp 路径 + 当前选中的客户端 */
  const [paths, setPaths] = useState<{
    exe: string;
    mcp_exe: string;
    mcp_args: string[];
    mcp_staged: boolean;
    mcp_legacy: boolean;
    mcp_note: string;
    mcp_version: string;
    build: string;
    home: string;
    appdata: string;
  } | null>(null);
  const [target, setTarget] = useState<TargetKey>("generic");
  const [copied, setCopied] = useState<string | null>(null);

  const load = async () => {
    try {
      const c = await api.settingsGet();
      setCfg(c.mcp);
    } catch (e) {
      setMsg({ kind: "err", text: String(e) });
    }
  };

  useEffect(() => {
    load();
    api.appPaths().then(setPaths).catch(() => {});
  }, []);

  const save = async (next: McpSettings) => {
    setCfg(next);
    try {
      const c = await api.settingsGet();
      await api.settingsSet({ ...c, mcp: next });
      setMsg({ kind: "ok", text: "MCP 权限已保存" });
      window.setTimeout(() => setMsg(null), 1500);
    } catch (e) {
      setMsg({ kind: "err", text: String(e) });
    }
  };

  if (!cfg) return null;

  /** 当前级别是否允许这类工具 */
  const policyAllows = (kind: string) =>
    cfg.policy === "read" ? kind === "read" : cfg.policy === "rw" ? kind !== "destructive" : true;

  const kindOf = (name: string) => TOOLS.find((t) => t.name === name)?.kind ?? "write";

  /** 勾选状态 = 级别给不给 + 单项例外；这样换级别时勾选会跟着变 */
  const effective = (name: string) => {
    const override = cfg.tools[name];
    return override === undefined ? policyAllows(kindOf(name)) : override;
  };

  /** 与级别一致就不留例外记录，勾选重新跟随级别 */
  const toggleTool = (name: string, on: boolean) => {
    const base = policyAllows(kindOf(name));
    const tools = { ...cfg.tools };
    if (on === base) delete tools[name];
    else tools[name] = on;
    save({ ...cfg, tools });
  };

  // ---------- 一键复制配置 ----------
  const exe = paths?.mcp_exe ?? "C:\\path\\to\\xin-mcp.exe";
  const args = paths?.mcp_args ?? [];
  const legacy = paths?.mcp_legacy ?? false;
  const home = paths?.home || "%USERPROFILE%";
  const appdata = paths?.appdata || "%APPDATA%";
  const isVscode = target === "vscode";
  const entry = isVscode
    ? { type: "stdio", command: exe, args }
    : { command: exe, args };
  const snippet = JSON.stringify(isVscode ? { servers: { xin: entry } } : { mcpServers: { xin: entry } }, null, 2);
  const command = [exe, ...args].map((s) => (s.includes(" ") ? `"${s}"` : s)).join(" ");
  const targetPath: Record<TargetKey, string> = {
    generic: "粘贴进已有配置的 mcpServers 里（别整份覆盖）",
    claude: `${appdata}\\Claude\\claude_desktop_config.json`,
    cursor: `${home}\\.cursor\\mcp.json`,
    cline: `${appdata}\\Code\\User\\globalStorage\\saoudrizwan.claude-dev\\settings\\cline_mcp_settings.json`,
    windsurf: `${home}\\.codeium\\windsurf\\mcp_config.json`,
    vscode: `<项目>\\.vscode\\mcp.json`,
  };
  const meta = TARGETS.find((t) => t.key === target)!;

  const flashCopy = async (text: string, what: string) => {
    const ok = await copyText(text);
    setCopied(ok ? what : null);
    setMsg(ok ? { kind: "ok", text: `${what}已复制` } : { kind: "err", text: "复制失败，剪贴板不可用" });
    window.setTimeout(() => {
      setCopied(null);
      setMsg(null);
    }, 1600);
  };

  return (
    <div className="mcp-panel">
      <section className="set-card">
        <div className="set-card-head">
          <span>开放范围</span>
          <span className="set-card-hint">
            {cfg.enabled ? `已启用 · ${POLICY_LABEL[cfg.policy] ?? cfg.policy}` : "已禁用"}
          </span>
        </div>
        <div className="mcp-toolbar">
          <label className="check-row">
            <input
              type="checkbox"
              checked={cfg.enabled}
              onChange={(e) => save({ ...cfg, enabled: e.target.checked })}
            />
            启用 MCP
          </label>
          <div className="seg mcp-seg" role="tablist" aria-label="能力级别">
            {POLICY_TABS.map((t) => (
              <button
                key={t.key}
                role="tab"
                aria-selected={cfg.policy === t.key}
                className={"seg-btn" + (cfg.policy === t.key ? " on" : "")}
                onClick={() => save({ ...cfg, policy: t.key })}
              >
                {t.label}
              </button>
            ))}
          </div>
        </div>
        <p className="set-note">{POLICY_TABS.find((t) => t.key === cfg.policy)?.hint}</p>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>逐工具开关</span>
          <span className="set-card-hint">勾选跟随上面的级别，改过的记为单项例外</span>
        </div>
        <div className="mcp-tools">
          {TOOLS.map((t) => {
            const allowed = effective(t.name);
            const base = policyAllows(t.kind);
            const override = cfg.tools[t.name];
            const isException = override !== undefined && override !== base;
            return (
              <label key={t.name} className={"mcp-tool" + (allowed ? "" : " off")}>
                <input type="checkbox" checked={allowed} onChange={(e) => toggleTool(t.name, e.target.checked)} />
                <span className="mcp-tool-name">{t.label}</span>
                <span className={"mcp-kind " + t.kind}>
                  {t.kind === "read" ? "读" : t.kind === "destructive" ? "删" : "写"}
                </span>
                {isException && <span className="mcp-exc">例外</span>}
                <code className="mcp-tool-id">{t.name}</code>
              </label>
            );
          })}
        </div>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>一键复制配置</span>
          <span className="set-card-hint">
            {legacy
              ? "回退 · xin.exe --mcp"
              : `独立进程 xin-mcp${paths?.mcp_version ? ` ${paths.mcp_version}` : ""} · stdio`}
            {paths?.build ? ` · build ${paths.build}` : ""}
          </span>
        </div>
        <div className="seg mcp-seg mcp-targets" role="tablist" aria-label="客户端">
          {TARGETS.map((t) => (
            <button
              key={t.key}
              role="tab"
              aria-selected={target === t.key}
              className={"seg-btn" + (target === t.key ? " on" : "")}
              onClick={() => setTarget(t.key)}
            >
              {t.label}
            </button>
          ))}
        </div>
        <div className="mcp-target">
          <span className="mcp-target-note">{meta.note}</span>
          <code className="mcp-target-path">{targetPath[target]}</code>
        </div>
        <pre className="mcp-snippet">{snippet}</pre>
        <div className="set-row">
          <button className="btn-primary" onClick={() => flashCopy(snippet, "配置")}>
            <Copy size={13} />
            {copied === "配置" ? "已复制" : "复制配置"}
          </button>
          <button className="btn-ghost" onClick={() => flashCopy(command, "启动命令")}>
            <Terminal size={13} />
            复制启动命令
          </button>
        </div>
        <p className="set-note">
          复制后合并进已有配置；能否写入仍由上面的开放范围决定。
          {paths?.mcp_note ? ` ${paths.mcp_note}` : ""}
          {legacy ? " 未找到 xin-mcp，当前回退到 GUI exe（会自动更新但可能锁住安装目录）。" : ""}
        </p>
      </section>

      {msg && <div className={"set-msg " + msg.kind}>{msg.text}</div>}
    </div>
  );
}
