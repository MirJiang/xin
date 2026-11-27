import { useEffect, useState } from "react";
import { Check, X } from "lucide-react";
import { api } from "../api";
import type { McpPending, McpSettings } from "../api";

const TOOLS: { name: string; kind: "read" | "write" | "destructive"; label: string }[] = [
  { name: "list_pages", kind: "read", label: "列出页面" },
  { name: "read_page", kind: "read", label: "读取页面" },
  { name: "search", kind: "read", label: "全文搜索" },
  { name: "db_list", kind: "read", label: "列出数据库" },
  { name: "list_tasks", kind: "read", label: "列出任务" },
  { name: "create_page", kind: "write", label: "新建页面" },
  { name: "update_page", kind: "write", label: "更新页面" },
  { name: "create_task", kind: "write", label: "新建任务" },
  { name: "update_task", kind: "write", label: "更新任务" },
];

const POLICY_LABEL: Record<string, string> = { read: "只读", rw: "读写", all: "全部" };

/** 能力级别做成页签：原来是个下拉框，选项说明藏在展开里，看不到当前含义 */
const POLICY_TABS: { key: string; label: string; hint: string }[] = [
  { key: "read", label: "只读", hint: "只开放查询类工具：列页面、读页面、搜索、列数据库、列任务。" },
  { key: "rw", label: "读写", hint: "可以建 / 改页面和任务，不含删除类。" },
  { key: "all", label: "全部", hint: "含删除类操作，agent 能清数据，用前想清楚。" },
];

/** MCP capability control + approval queue (spec §6 "写操作可留审批/diff"). */
export default function McpPanel() {
  const [cfg, setCfg] = useState<McpSettings | null>(null);
  const [pending, setPending] = useState<McpPending[]>([]);
  const [msg, setMsg] = useState<{ kind: "ok" | "err"; text: string } | null>(null);

  const load = async () => {
    try {
      const c = await api.settingsGet();
      setCfg(c.mcp);
      setPending(await api.mcpPendingList());
    } catch (e) {
      setMsg({ kind: "err", text: String(e) });
    }
  };

  useEffect(() => {
    load();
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

  const decide = async (id: number, approve: boolean) => {
    try {
      if (approve) await api.mcpApprove(id);
      else await api.mcpReject(id);
      await load();
      setMsg({ kind: "ok", text: approve ? `已批准 #${id}` : `已拒绝 #${id}` });
    } catch (e) {
      setMsg({ kind: "err", text: String(e) });
      await load();
    }
  };

  if (!cfg) return <div className="muted small">加载中…</div>;
  const toolAllowed = (n: string) => cfg.tools[n] !== false;
  const pendingCount = pending.filter((p) => p.status === "pending").length;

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
          <label className="check-row">
            <input
              type="checkbox"
              checked={cfg.approval}
              onChange={(e) => save({ ...cfg, approval: e.target.checked })}
            />
            写入需审批
          </label>
        </div>
        <p className="set-note">{POLICY_TABS.find((t) => t.key === cfg.policy)?.hint}</p>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>逐工具开关</span>
          <span className="set-card-hint">单项开关优先于上面的级别</span>
        </div>
        <div className="mcp-tools">
          {TOOLS.map((t) => {
            const allowed = toolAllowed(t.name);
            return (
              <label key={t.name} className={"mcp-tool" + (allowed ? "" : " off")}>
                <input
                  type="checkbox"
                  checked={allowed}
                  onChange={(e) => save({ ...cfg, tools: { ...cfg.tools, [t.name]: e.target.checked } })}
                />
                <span className="mcp-tool-name">{t.label}</span>
                <span className={"mcp-kind " + t.kind}>{t.kind === "read" ? "读" : "写"}</span>
                <code className="mcp-tool-id">{t.name}</code>
              </label>
            );
          })}
        </div>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>待审批 {pendingCount}</span>
          <button className="btn-ghost" onClick={load}>
            刷新
          </button>
        </div>
        {pending.length === 0 && <div className="muted small">没有待审批的写入操作。</div>}
        {pending.slice(0, 20).map((p) => (
          <div key={p.id} className={"mcp-pending " + p.status}>
            <div className="mcp-pending-top">
              <b>#{p.id}</b>
              <code>{p.tool}</code>
              <span className={"mcp-status " + p.status}>
                {p.status === "pending" ? "待审批" : p.status === "approved" ? "已批准" : "已拒绝"}
              </span>
            </div>
            <pre className="mcp-payload">{JSON.stringify(p.args, null, 2)}</pre>
            {p.status === "pending" && (
              <div className="mcp-pending-actions">
                <button className="small ok" onClick={() => decide(p.id, true)}>
                  <Check size={13} /> 批准
                </button>
                <button className="small danger" onClick={() => decide(p.id, false)}>
                  <X size={13} /> 拒绝
                </button>
              </div>
            )}
          </div>
        ))}
      </section>

      {msg && <div className={"set-msg " + msg.kind}>{msg.text}</div>}
    </div>
  );
}
