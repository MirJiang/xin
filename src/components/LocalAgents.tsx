import { useEffect, useState } from "react";
import { Bot, ExternalLink, Plug, Plus, RefreshCw, Trash2 } from "lucide-react";
import { api } from "../api";
import type { AgentInfo, AgentMcpStatus, AgentSettings, CatalogAgent } from "../api";
import { useApp } from "../store";
import { confirmDialog } from "../confirm";
import { agentMark, agentTagline, agentTone } from "../agentMeta";

/** 设置 → 本地 Agent：发现本机 CLI、手动加路径、设默认、一键接入 Xin MCP。登录和模型在 agent 自己那边。 */
export default function LocalAgents() {
  const { config, set } = useApp();
  const [busy, setBusy] = useState(false);
  const [path, setPath] = useState("");
  const [msg, setMsg] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<CatalogAgent[]>([]);
  /** agent id → MCP 状态（配置里有没有 xin，只读，不起进程） */
  const [mcp, setMcp] = useState<Record<string, AgentMcpStatus>>({});
  /** agent id → 一键接入/校验的进行中标记 */
  const [mcpBusy, setMcpBusy] = useState<Record<string, boolean>>({});
  /** agent id → 最近一次校验结果（带 checks，展示在行下面） */
  const [mcpDetail, setMcpDetail] = useState<Record<string, AgentMcpStatus | null>>({});
  const [mcpErr, setMcpErr] = useState<Record<string, string>>({});
  const items = config?.agents?.items ?? [];
  const def = config?.agents?.default ?? "";
  const installedKinds = new Set(items.map((a) => a.kind));
  const otherCatalog = catalog.filter((c) => !installedKinds.has(c.key));
  const itemIds = items.map((a) => a.id).join(",");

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

  useEffect(() => {
    void api.agentCatalog().then(setCatalog).catch(() => {});
  }, []);

  // 行里的 MCP 状态：只读配置文件，快；发现/添加/移除 agent 后重拉一遍
  useEffect(() => {
    if (!itemIds) {
      setMcp({});
      return;
    }
    let alive = true;
    (async () => {
      const rows = await Promise.all(
        items.map(async (a) => [a.id, await api.agentMcpStatus(a.id).catch(() => null)] as const),
      );
      if (!alive) return;
      const next: Record<string, AgentMcpStatus> = {};
      for (const [id, st] of rows) if (st) next[id] = st;
      setMcp(next);
    })();
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [itemIds]);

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

  /** 一键接入 / 重新校验 / 移除：都走同一个后端动作，结果直接挂在行下面 */
  const runMcp = async (a: AgentInfo, action: "install" | "verify" | "remove") => {
    setMcpBusy((s) => ({ ...s, [a.id]: true }));
    setMcpErr((s) => ({ ...s, [a.id]: "" }));
    try {
      const st =
        action === "install"
          ? await api.agentMcpInstall(a.id)
          : action === "verify"
            ? await api.agentMcpVerify(a.id)
            : await api.agentMcpRemove(a.id);
      setMcp((s) => ({ ...s, [a.id]: st }));
      setMcpDetail((s) => ({ ...s, [a.id]: action === "remove" ? null : st }));
      if (action === "install" && st.ok) setMsg(`${a.name}：Xin MCP 已接入并通过校验`);
    } catch (e) {
      setMcpErr((s) => ({ ...s, [a.id]: String(e) }));
    } finally {
      setMcpBusy((s) => ({ ...s, [a.id]: false }));
    }
  };

  const mcpChip = (a: AgentInfo) => {
    const st = mcp[a.id];
    if (!st) return null;
    if (!st.supported) {
      return (
        <span className="agent-chip" title="还没有这个 agent 的 MCP 配置位置；可到「MCP 权限」页复制配置手动加">
          MCP 暂无
        </span>
      );
    }
    if (st.auto) {
      return (
        <span className="agent-chip ok" title="Claude Code 在 Xin 里对话时自动注入 xin MCP">
          MCP 自动注入
        </span>
      );
    }
    return (
      <span
        className={"agent-chip" + (st.installed ? " ok" : "")}
        title={st.config_path ? `配置文件：${st.config_path}` : ""}
      >
        {st.installed ? (st.stale ? "MCP 已接入（路径旧）" : "MCP 已接入") : "MCP 未接入"}
      </span>
    );
  };

  return (
    <>
      <section className="set-card">
        <div className="set-card-head">
          <div>
            <h3>本机 Agent</h3>
            <p className="muted small">
              支持 {catalog.length || 40} 个主流 CLI，已发现 {items.length} 个。下面的“支持列表”可以看安装命令；
              安装后点「重新扫描」就会出现在上面。登录、模型、额度都在 agent 自己那边。
              <br />
              没自动注入 MCP 的 agent 可以点「一键接入 MCP」：写进它自己的配置文件，并当场校验（配置回读 +
              agent 自检 + xin-mcp 握手），失败会指出是哪一步。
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
          const st = mcp[a.id];
          const busyThis = !!mcpBusy[a.id];
          const detail = mcpDetail[a.id];
          const err = mcpErr[a.id];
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
                  {mcpChip(a)}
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
                {st?.supported && !st.auto && (
                  <span className="agent-mcp-btns">
                    {st.installed ? (
                      <>
                        <button
                          className="btn-ghost small"
                          disabled={busyThis}
                          onClick={() => void runMcp(a, "verify")}
                        >
                          {busyThis ? "校验中…" : "校验"}
                        </button>
                        <button
                          className="btn-ghost small"
                          disabled={busyThis}
                          onClick={() => void runMcp(a, "remove")}
                          title="从 agent 配置里移除 xin（不卸载 agent）"
                        >
                          移除 MCP
                        </button>
                      </>
                    ) : (
                      <button
                        className="btn-ghost small"
                        disabled={busyThis}
                        onClick={() => void runMcp(a, "install")}
                      >
                        <Plug size={12} /> {busyThis ? "接入中…" : "一键接入 MCP"}
                      </button>
                    )}
                  </span>
                )}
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
              {(detail || err) && (
                <div className={"agent-mcp-detail" + (detail && !detail.ok ? " bad" : "")}>
                  {detail?.checks?.map((c) => (
                    <div className={"agent-mcp-check" + (c.ok ? " ok" : " err")} key={c.name}>
                      <span className="agent-mcp-check-name">
                        {c.ok ? "✓" : "✗"} {c.name}
                      </span>
                      <span className="agent-mcp-check-detail" title={c.detail}>
                        {c.detail}
                      </span>
                    </div>
                  ))}
                  {detail?.summary && (
                    <div className={"agent-mcp-summary" + (detail.ok ? " ok" : " err")}>{detail.summary}</div>
                  )}
                  {err && <div className="agent-mcp-summary err">{err}</div>}
                  {detail?.config_path && (
                    <div className="agent-mcp-path" title={detail.config_path}>
                      配置文件：{detail.config_path}
                    </div>
                  )}
                </div>
              )}
            </div>
          );
        })}

        {otherCatalog.length > 0 && (
          <div className="agent-catalog">
            <div className="agent-catalog-head">
              <b>支持列表</b>
              <span className="muted small">{otherCatalog.length} 个未安装</span>
            </div>
            {otherCatalog.map((c) => {
              const tone = agentTone(c.key);
              return (
                <div className="agent-catalog-row" key={c.key}>
                  <span className="agent-mark" style={{ background: tone.bg, color: tone.fg }}>
                    {agentMark(c.key)}
                  </span>
                  <div className="agent-catalog-main">
                    <div className="agent-name">
                      <b>{c.name}</b>
                      <span className="agent-chip">未安装</span>
                      <span className={"agent-chip" + (c.chat ? " ok" : "")}>
                        {c.chat ? (c.experimental ? "实验可对话" : "可对话") : "仅识别"}
                      </span>
                    </div>
                    <div className="agent-catalog-tagline">{c.tagline}</div>
                    <code className="agent-install" title={c.install}>
                      {c.install}
                    </code>
                  </div>
                  {c.docs && (
                    <a
                      className="agent-docs"
                      href={c.docs}
                      target="_blank"
                      rel="noreferrer"
                      title="打开文档"
                    >
                      <ExternalLink size={13} />
                    </a>
                  )}
                </div>
              );
            })}
          </div>
        )}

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