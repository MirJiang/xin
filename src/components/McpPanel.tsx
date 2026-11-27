import { useEffect, useState } from "react";
import { Check, Shield, ShieldAlert, ShieldCheck, X } from "lucide-react";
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

  return (
    <div className="mcp-panel">
      <div className="sync-head">
        {cfg.policy === "all" ? <ShieldAlert size={15} /> : cfg.policy === "read" ? <ShieldCheck size={15} /> : <Shield size={15} />}
        <span>MCP 权限</span>
        <label className="mcp-enable">
          <input
            type="checkbox"
            checked={cfg.enabled}
            onChange={(e) => save({ ...cfg, enabled: e.target.checked })}
          />
          启用
        </label>
      </div>

      <div className="mcp-row">
        <span className="muted small">能力级别</span>
        <select
          value={cfg.policy}
          onChange={(e) => save({ ...cfg, policy: e.target.value })}
        >
          <option value="read">只读（只能查询）</option>
          <option value="rw">读写（可建/改，禁止删除类）</option>
          <option value="all">全部（含删除类）</option>
        </select>
        <label className="mcp-enable">
          <input
            type="checkbox"
            checked={cfg.approval}
            onChange={(e) => save({ ...cfg, approval: e.target.checked })}
          />
          写入需审批
        </label>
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
      <div className="muted small">
        当前：{cfg.enabled ? "已启用" : "已禁用"} · {POLICY_LABEL[cfg.policy] ?? cfg.policy}
        {cfg.approval ? " · 写入需人工审批" : ""}。逐工具开关优先于级别。
      </div>

      <div className="mcp-queue">
        <div className="mcp-queue-head">
          <span>待审批 {pending.filter((p) => p.status === "pending").length}</span>
          <button className="small" onClick={load}>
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
      </div>

      {msg && <div className={"sync-msg " + msg.kind}>{msg.text}</div>}
    </div>
  );
}