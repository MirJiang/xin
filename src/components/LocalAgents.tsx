import { useEffect, useState } from "react";
import { Bot, Plus, RefreshCw, Trash2 } from "lucide-react";
import { api } from "../api";
import type { AgentSettings } from "../api";
import { useApp } from "../store";
import { confirmDialog } from "../confirm";
import { agentMark, agentTagline, agentTone } from "../agentMeta";

/** 设置 → 本地 Agent：发现本机 CLI、手动加路径、设默认。登录和模型在 agent 自己那边。 */
export default function LocalAgents() {
  const { config, set } = useApp();
  const [busy, setBusy] = useState(false);
  const [path, setPath] = useState("");
  const [msg, setMsg] = useState<string | null>(null);
  const items = config?.agents?.items ?? [];
  const def = config?.agents?.default ?? "";

  const apply = (a: AgentSettings) => {
    const c = useApp.getState().config;
    if (c) set({ config: { ...c, agents: a } });
  };

  const refresh = async () => {
    setBusy(true);
    setMsg(null);
    try {
      apply(await api.agentDiscover());
      setMsg("已重新扫描");
    } catch (e) {
      setMsg(`扫描失败：${e}`);
    } finally {
      setBusy(false);
    }
  };

  // 第一次打开设置分区时如果还没有配置，自动扫一遍
  useEffect(() => {
    if ((config?.agents?.items?.length ?? 0) === 0) void refresh();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const add = async () => {
    const p = path.trim();
    if (!p || busy) return;
    setBusy(true);
    setMsg(null);
    try {
      apply(await api.agentAdd(p));
      setPath("");
      setMsg("已添加");
    } catch (e) {
      setMsg(String(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string, name: string) => {
    if (!(await confirmDialog(`从 Xin 里移除「${name}」？不会卸载本机 agent。`))) return;
    try {
      apply(await api.agentRemove(id));
    } catch (e) {
      setMsg(String(e));
    }
  };

  const makeDefault = async (id: string) => {
    try {
      apply(await api.agentSetDefault(id));
    } catch (e) {
      setMsg(String(e));
    }
  };

  return (
    <>
      <section className="set-card">
        <div className="set-card-head">
          <div>
            <h3>本机 Agent</h3>
            <p className="muted small">
              自动发现 Claude Code / OpenCode / Codex / Gemini CLI / Cursor Agent / Qwen Code，在 AI 页签里选着用。
              登录、模型、额度都在 agent 自己那边，Xin 不代管；Claude Code 会自动接入 Xin 的 MCP 工具。
            </p>
          </div>
          <button className="btn-ghost" onClick={refresh} disabled={busy}>
            <RefreshCw size={14} className={busy ? "spin" : ""} /> 重新扫描
          </button>
        </div>

        {items.length === 0 && (
          <div className="set-row agent-empty">
            <Bot size={18} />
            <span>没有发现可用的 agent。先在本机安装 Claude Code，或在下面手动填入可执行文件路径。</span>
          </div>
        )}

        {items.map((a) => {
          const tone = agentTone(a.kind);
          return (
            <div className={"agent-row" + (a.id === def ? " on" : "")} key={a.id}>
              <span className="agent-mark" style={{ background: tone.bg, color: tone.fg }}>
                {agentMark(a.kind)}
              </span>
              <div className="agent-main">
                <div className="agent-name">
                  <b>{a.name}</b>
                  <span className="agent-ver">{a.version}</span>
                  <span className={"agent-chip" + (a.chat ? " ok" : "")}>{a.chat ? "可对话" : "仅发现"}</span>
                  {a.experimental && <span className="agent-chip warn">实验</span>}
                  {a.source === "manual" && <span className="agent-chip">手动</span>}
                </div>
                <div className="agent-sub">
                  {agentTagline(a.kind)}
                  <span className="agent-sub-dot">·</span>
                  <span className="agent-path" title={a.path}>
                    {a.path}
                  </span>
                </div>
              </div>
              <div className="agent-actions">
                <label className="agent-default" title="设为默认 agent">
                  <input
                    type="radio"
                    name="xin-default-agent"
                    checked={a.id === def}
                    onChange={() => makeDefault(a.id)}
                  />
                  默认
                </label>
                <button
                  className="icon-btn"
                  title="移除（不会卸载）"
                  aria-label={`移除 ${a.name}`}
                  onClick={() => void remove(a.id, a.name)}
                >
                  <Trash2 size={14} />
                </button>
              </div>
            </div>
          );
        })}

        <div className="agent-add">
          <input
            value={path}
            onChange={(e) => setPath(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && void add()}
            placeholder="手动添加：agent 可执行文件的完整路径（如 ...\claude.exe）"
            spellCheck={false}
          />
          <button className="btn-ghost" onClick={add} disabled={busy || !path.trim()}>
            <Plus size={14} /> 添加
          </button>
        </div>
        {msg && <div className="set-card-hint agent-msg">{msg}</div>}
      </section>
    </>
  );
}
