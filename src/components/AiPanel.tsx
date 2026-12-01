import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUp,
  Bot,
  Check,
  ChevronDown,
  FileSearch,
  FolderKanban,
  History,
  Layers,
  MessageSquarePlus,
  Pencil,
  Plug,
  Settings2,
  Square,
  Terminal,
  Trash2,
  Wrench,
} from "lucide-react";
import { api, onAiEvent } from "../api";
import type { Project } from "../api";
import { useApp } from "../store";
import { confirmDialog } from "../confirm";
import { agentMark, agentTagline, agentTone } from "../agentMeta";
import AiMarkdown from "./AiMarkdown";

type AgentSessionRow = { id: number; title: string; page_id: number | null; mtime: number };
type Mode = "chat" | "project";

/** agent 默认完全权限；UI 不再给权限开关。 */
const PERMISSION = "full";

const CHAT_SUGGESTIONS = [
  "看看这个项目是做什么的，有哪些主要目录",
  "读一下 README，总结这个项目的重点",
  "帮我分析这个项目有哪些业务模块",
];

const PROJECT_SUGGESTIONS = [
  "扫描这个项目，先给我候选业务模块",
  "把主要业务流和关键入口列出来",
  "看看这个项目的数据模型和外部依赖",
];

function toolIcon(name: string) {
  const n = name.toLowerCase();
  if (/(read|grep|glob|search|list|find)/.test(n)) return <FileSearch size={13} />;
  if (/(edit|write|patch|create)/.test(n)) return <Pencil size={13} />;
  if (/(bash|shell|command|exec|terminal)/.test(n)) return <Terminal size={13} />;
  if (/(mcp|plug)/.test(n)) return <Plug size={13} />;
  return <Wrench size={13} />;
}

/**
 * AI 页签：本机 agent 工作台。
 * 模式：对话（工作区根目录）/ 项目分析（选登记项目，用项目源码目录）。
 * agent 选择在输入框左侧，点击弹下拉。
 */
export default function AiPanel() {
  const { chat, streaming, sel, set, config, ws, tabs, pages, extFiles, vaults } = useApp();
  const agents = (config?.agents?.items ?? []).filter((a) => a.chat);
  const defaultId = config?.agents?.default ?? "";
  const [agentId, setAgentId] = useState(
    () => localStorage.getItem("xin.agentId") || "",
  );
  const agent =
    agents.find((a) => a.id === agentId) ||
    agents.find((a) => a.id === defaultId) ||
    agents[0];
  const [mode, setMode] = useState<Mode>(
    () => (localStorage.getItem("xin.aiMode") === "project" ? "project" : "chat"),
  );
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectId, setProjectId] = useState(() => Number(localStorage.getItem("xin.projectId")) || 0);
  const [input, setInput] = useState("");
  const [sessionId, setSessionId] = useState<number | null>(null);
  const [externalId, setExternalId] = useState("");
  const [model, setModel] = useState("");
  const [models, setModels] = useState<string[]>([]);
  const [tools, setTools] = useState<{ name: string; detail: string }[]>([]);
  const [status, setStatus] = useState("");
  const [agentMenu, setAgentMenu] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [sessions, setSessions] = useState<AgentSessionRow[]>([]);
  const bottom = useRef<HTMLDivElement>(null);
  const ta = useRef<HTMLTextAreaElement>(null);
  const lastStream = useRef<string | null>(null);
  const streamingRef = useRef(streaming);
  streamingRef.current = streaming;
  const cancelled = useRef(false);
  const sessionRef = useRef<number | null>(null);
  sessionRef.current = sessionId;
  const modelRef = useRef(model);
  modelRef.current = model;

  const activeProject = projects.find((p) => p.id === projectId);
  const workDir = mode === "project" ? (activeProject?.roots[0] ?? "") : (ws ?? "");
  const workDirRef = useRef(workDir);
  workDirRef.current = workDir;
  const modeReady = mode === "chat" ? !!workDir : !!activeProject && !!workDir;

  // 普通对话的上下文包：当前打开的页面/外部文件 + 接入的外部目录（不是整个工作区）。
  const contextItems = useMemo(() => {
    const items: { path: string; name: string }[] = [];
    const seen = new Set<string>();
    const add = (path: string, name: string) => {
      const p = (path || "").trim();
      if (!p || seen.has(p.toLowerCase())) return;
      seen.add(p.toLowerCase());
      items.push({ path: p, name });
    };
    const base = (ws ?? "").replace(/[\\/]+$/, "");
    for (const t of tabs) {
      if (t.kind === "page") {
        const p = pages.find((x) => x.id === t.id);
        if (!p || !p.rel_path) continue;
        const abs = /^[A-Za-z]:[\\/]/.test(p.rel_path)
          ? p.rel_path
          : base
            ? `${base}/${p.rel_path}`
            : "";
        add(abs, p.title);
      } else if (t.kind === "ext") {
        const f = extFiles.find((x) => x.id === t.id);
        if (f && !f.missing) add(f.path, f.name);
      }
    }
    for (const v of vaults) {
      if (!v.missing) add(v.path, v.name);
    }
    return items.slice(0, 20);
  }, [tabs, pages, extFiles, vaults, ws]);
  const contextPaths = useMemo(() => contextItems.map((x) => x.path), [contextItems]);

  // 没有选过 / 选中的 agent 被移除时，落到默认或第一个
  useEffect(() => {
    const pick = agents.find((a) => a.id === agentId) || agents.find((a) => a.id === defaultId) || agents[0];
    if (!pick) {
      if (agentId) setAgentId("");
      return;
    }
    if (pick.id !== agentId) setAgentId(pick.id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [config?.agents?.default, config?.agents?.items, agentId]);

  useEffect(() => {
    if (agentId) localStorage.setItem("xin.agentId", agentId);
  }, [agentId]);

  useEffect(() => {
    localStorage.setItem("xin.aiMode", mode);
  }, [mode]);

  useEffect(() => {
    if (projectId) localStorage.setItem("xin.projectId", String(projectId));
  }, [projectId]);

  // 项目分析模式才需要项目列表
  useEffect(() => {
    if (mode !== "project") return;
    let alive = true;
    void api
      .projectList()
      .then((list) => {
        if (!alive) return;
        setProjects(list);
        setProjectId((prev) => (prev && list.some((p) => p.id === prev) ? prev : (list[0]?.id ?? 0)));
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [mode]);

  // 切 agent 时换模型列表；模型选择不跨 agent 复用
  useEffect(() => {
    setModel("");
    setModels([]);
    if (!agent) return;
    let alive = true;
    void api
      .agentModels(agent.id)
      .then((m) => {
        if (alive) setModels(m);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [agent?.id]);

  // agent / 模式 / 项目变化时，恢复该工作目录最近会话；cwd 不一致就开新会话
  useEffect(() => {
    let alive = true;
    (async () => {
      if (!agent || (mode === "project" && !activeProject) || !workDir) {
        setSessionId(null);
        set({ chat: [] });
        return;
      }
      try {
        let s = await api.agentSessionOpen(sel, agent.id, workDir, PERMISSION);
        if (!alive) return;
        if (s.cwd && s.cwd !== workDir) {
          const nid = await api.agentSessionNew(sel, agent.id, workDir, PERMISSION, modelRef.current || null);
          const fresh = await api.agentSessionGet(nid);
          if (!alive) return;
          s = fresh;
        }
        setSessionId(s.id);
        setExternalId(s.external_id ?? "");
        setModel(s.model ?? "");
        setTools([]);
        set({ chat: s.messages.map((m) => ({ role: m.role, content: m.content })) });
      } catch {
        /* 没有工作区时保持空白 */
      }
    })();
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [agent?.id, sel, mode, activeProject?.id, workDir]);

  useEffect(() => {
    const un = onAiEvent((event, payload) => {
      if (event === "agent-started") {
        const p = payload as { id: string; sessionId?: string };
        if (p.id !== lastStream.current) return;
        if (p.sessionId) {
          setExternalId(p.sessionId);
          if (sessionRef.current) {
            void api
              .agentSessionSetExternal(
                sessionRef.current,
                p.sessionId,
                workDirRef.current,
                PERMISSION,
                modelRef.current || null,
              )
              .catch(() => {});
          }
        }
        setStatus("已连接");
      } else if (event === "agent-delta") {
        const p = payload as { id: string; delta?: string };
        if (p.id !== lastStream.current || !p.delta) return;
        const cur = [...useApp.getState().chat];
        const last = cur[cur.length - 1];
        if (last?.role === "assistant") {
          cur[cur.length - 1] = { role: "assistant", content: last.content + p.delta };
          set({ chat: cur });
        }
        setStatus("生成中");
      } else if (event === "agent-tool") {
        const p = payload as { id: string; name?: string; detail?: string };
        if (p.id !== lastStream.current) return;
        setTools((t) => [...t, { name: p.name || "工具", detail: p.detail || "" }]);
        setStatus("调用工具");
      } else if (event === "agent-error") {
        const p = payload as { id: string; error?: string };
        if (p.id !== lastStream.current) return;
        setStatus(p.error || "出错了");
      } else if (event === "agent-done") {
        const p = payload as {
          id: string;
          text?: string;
          sessionId?: string;
          error?: string;
        };
        if (p.id !== lastStream.current) return;
        if (p.sessionId) {
          setExternalId(p.sessionId);
          if (sessionRef.current) {
            void api
              .agentSessionSetExternal(
                sessionRef.current,
                p.sessionId,
                workDirRef.current,
                PERMISSION,
                modelRef.current || null,
              )
              .catch(() => {});
          }
        }
        const cur = [...useApp.getState().chat];
        const last = cur[cur.length - 1];
        let answer = p.text || "";
        if (last?.role === "assistant") {
          answer = answer || last.content;
          cur[cur.length - 1] = {
            role: "assistant",
            content: answer || (p.error ? `出错：${p.error}` : "（已停止）"),
          };
          set({ chat: cur });
        }
        set({ streaming: false });
        setStatus(p.error ? "已停止" : "完成");
        if (sessionRef.current && answer && !cancelled.current) {
          void api.agentAppend(sessionRef.current, "assistant", answer).catch(() => {});
        }
        cancelled.current = false;
      }
    });
    return un;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 关闭 AI 页签/切走时停掉还在跑的 agent 子进程
  useEffect(
    () => () => {
      if (streamingRef.current && lastStream.current) {
        void api.agentCancel(lastStream.current).catch(() => {});
      }
    },
    [],
  );

  useEffect(() => {
    bottom.current?.scrollIntoView({ behavior: "smooth" });
  }, [chat, tools]);

  useEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 152) + "px";
  }, [input]);

  const chooseAgent = (id: string) => {
    setAgentId(id);
    setAgentMenu(false);
    setHistoryOpen(false);
    setTools([]);
    setStatus("");
    setExternalId("");
  };

  const chooseMode = (next: Mode) => {
    if (next === mode) return;
    setMode(next);
    setTools([]);
    setStatus("");
    setExternalId("");
  };

  const send = async () => {
    const q = input.trim();
    if (!q || streaming || !agent || !modeReady) return;
    setInput("");
    setTools([]);
    setStatus("启动中");
    cancelled.current = false;
    set({
      chat: [
        ...useApp.getState().chat,
        { role: "user", content: q },
        { role: "assistant", content: "" },
      ],
      streaming: true,
    });
    if (sessionId != null) {
      await api.agentAppend(sessionId, "user", q);
      await api.agentSessionSetExternal(
        sessionId,
        externalId,
        workDir,
        PERMISSION,
        model || null,
      ).catch(() => {});
    }
    const prefix =
      mode === "project" && activeProject
        ? `[项目分析模式]\n项目：${activeProject.name}\n源码目录：${activeProject.roots.join("、")}\n请基于这些目录分析；先 list_projects / scan_project，propose_modules 后提醒用户到 Xin 的「项目」页确认，不要自己确认。\n\n`
        : "";
    const id = crypto.randomUUID();
    lastStream.current = id;
    try {
      await api.agentChat(
        id,
        agent.id,
        prefix + q,
        workDir,
        externalId || null,
        PERMISSION,
        model || null,
        true,
        mode === "chat" ? contextPaths : [],
      );
    } catch (e) {
      const cur = [...useApp.getState().chat];
      cur[cur.length - 1] = { role: "assistant", content: `启动 agent 失败：${e}` };
      set({ chat: cur, streaming: false });
      setStatus(String(e));
    }
  };

  const stop = async () => {
    cancelled.current = true;
    set({ streaming: false });
    if (lastStream.current) await api.agentCancel(lastStream.current).catch(() => {});
    setStatus("已停止");
  };

  const openHistory = async () => {
    if (!agent) return;
    setSessions(await api.agentSessions(agent.id));
    setHistoryOpen((v) => !v);
  };

  const newSession = async () => {
    if (!agent || !modeReady) return;
    const id = await api.agentSessionNew(sel, agent.id, workDir, PERMISSION, model || null);
    setSessionId(id);
    setExternalId("");
    setTools([]);
    set({ chat: [] });
    setHistoryOpen(false);
  };

  const switchSession = async (id: number) => {
    const s = await api.agentSessionGet(id);
    setSessionId(s.id);
    setExternalId(s.external_id ?? "");
    setModel(s.model ?? "");
    setTools([]);
    set({ chat: s.messages.map((m) => ({ role: m.role, content: m.content })) });
    setHistoryOpen(false);
  };

  const clearSession = async () => {
    if (sessionId == null) return;
    if (!(await confirmDialog("清空当前会话的历史记录？"))) return;
    await api.agentClear(sessionId);
    setTools([]);
    set({ chat: [] });
  };

  const tone = agentTone(agent?.kind ?? "");
  const mark = agentMark(agent?.kind ?? "");
  const suggestions = mode === "project" ? PROJECT_SUGGESTIONS : CHAT_SUGGESTIONS;
  const placeholder = !agent
    ? "先去设置里添加一个本机 agent"
    : mode === "project" && !activeProject
      ? "先在上面选择项目"
      : streaming
        ? "回答中…（点右下角可以停止）"
        : mode === "project"
          ? "分析这个项目…（Enter 发送，Shift+Enter 换行）"
          : "让 agent 读代码、查页面或写文档…（Enter 发送，Shift+Enter 换行）";

  return (
    <div className="ai-page">
      <div className="ai-page-head">
        <div className="ai-page-title">
          <Bot size={17} />
          <span>AI 助手</span>
          <div className="ai-mode-switch" role="group" aria-label="模式">
            <button
              className={"ai-mode-btn" + (mode === "chat" ? " on" : "")}
              disabled={streaming}
              onClick={() => chooseMode("chat")}
            >
              对话
            </button>
            <button
              className={"ai-mode-btn" + (mode === "project" ? " on" : "")}
              disabled={streaming}
              onClick={() => chooseMode("project")}
            >
              项目分析
            </button>
          </div>
        </div>
        <div className="ai-page-actions">
          <button className="icon-btn" title="历史会话" aria-label="历史会话" onClick={openHistory}>
            <History size={15} />
          </button>
          <button className="icon-btn" title="新会话" aria-label="新会话" onClick={newSession} disabled={streaming || !modeReady}>
            <MessageSquarePlus size={15} />
          </button>
          <button className="icon-btn" title="清空会话" aria-label="清空会话" onClick={clearSession} disabled={streaming}>
            <Trash2 size={15} />
          </button>
        </div>
      </div>

      {mode === "project" && (
        <div className="ai-project-bar">
          <FolderKanban size={14} />
          {projects.length === 0 ? (
            <span className="ai-project-empty">还没有登记项目</span>
          ) : (
            <select
              aria-label="选择项目"
              value={projectId || ""}
              disabled={streaming}
              onChange={(e) => {
                setProjectId(Number(e.target.value));
                setExternalId("");
                setTools([]);
              }}
            >
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          )}
          <button
            className="btn-ghost small"
            onClick={() => set({ view: "settings", settingsSec: "projects" })}
          >
            管理项目
          </button>
        </div>
      )}

      {historyOpen && (
        <div className="ai-history">
          <div className="ai-history-head">
            <span>最近会话</span>
            <span className="muted small">{agent?.name}</span>
          </div>
          {sessions.length === 0 && <div className="muted small ai-history-empty">还没有历史会话</div>}
          {sessions.map((s) => (
            <button
              key={s.id}
              className={"ai-history-item" + (s.id === sessionId ? " on" : "")}
              onClick={() => switchSession(s.id)}
            >
              <span className="ai-history-title">{s.title}</span>
              <span className="muted small">{new Date(s.mtime * 1000).toLocaleDateString("zh-CN")}</span>
            </button>
          ))}
        </div>
      )}

      {!agent && (
        <div className="ai-empty">
          <Bot size={36} strokeWidth={1.5} />
          <div className="ai-empty-title">没有可对话的 Agent</div>
          <div className="ai-empty-hint">
            支持 Claude Code / OpenCode / Codex / Gemini CLI / Cursor Agent / Qwen Code。
            到设置 → 本地 Agent 重新扫描，或手动填入可执行文件路径。
          </div>
          <button className="btn-ghost" onClick={() => set({ view: "settings", settingsSec: "agents" })}>
            打开本地 Agent 设置
          </button>
        </div>
      )}

      {agent && mode === "project" && !activeProject && (
        <div className="ai-empty">
          <FolderKanban size={34} strokeWidth={1.5} />
          <div className="ai-empty-title">先在设置里登记一个项目</div>
          <div className="ai-empty-hint">
            模式是「项目分析」时需要选项目。登记后回到这里选项目，agent 会在项目源码目录里分析。
          </div>
          <button className="btn-ghost" onClick={() => set({ view: "settings", settingsSec: "projects" })}>
            打开项目设置
          </button>
        </div>
      )}

      {agent && (mode === "chat" || activeProject) && (
        <>
          <div className="ai-msgs">
            <div className="ai-msgs-inner">
              {chat.length === 0 && (
                <div className="ai-empty">
                  <span className="agent-mark lg" style={{ background: tone.bg, color: tone.fg }}>
                    {mark}
                  </span>
                  <div className="ai-empty-title">
                    {mode === "project" ? `分析「${activeProject?.name}」` : `和 ${agent.name} 聊点什么`}
                  </div>
                  <div className="ai-empty-hint">
                    {mode === "project"
                      ? "agent 会在项目源码目录里扫模块；确认范围仍然在项目页做。"
                      : contextItems.length > 0
                        ? `会带上当前打开的 ${contextItems.length} 个文件/目录作为上下文，不需要再选目录。`
                        : "正常对话模式不选目录，默认用当前工作区。"}
                  </div>
                  <div className="ai-suggest">
                    {suggestions.map((s) => (
                      <button
                        key={s}
                        className="ai-suggest-item"
                        onClick={() => {
                          setInput(s);
                          ta.current?.focus();
                        }}
                      >
                        {s}
                      </button>
                    ))}
                  </div>
                </div>
              )}
              {chat.map((m, i) => (
                <div key={i} className={"msg " + m.role}>
                  {m.role === "assistant" && (
                    <div className="msg-meta">
                      <span className="agent-mark xs" style={{ background: tone.bg, color: tone.fg }}>
                        {mark}
                      </span>
                      <span>{agent.name}</span>
                      {agent.experimental && <span className="agent-badge">实验</span>}
                      <span className="msg-meta-dot">·</span>
                      <span>{model ? model.split("/").pop() : "自动"}</span>
                    </div>
                  )}
                  {m.role === "assistant" && !(streaming && i === chat.length - 1) ? (
                    <div className="ai-md-wrap">
                      <AiMarkdown text={m.content} />
                    </div>
                  ) : (
                    <div className="msg-body">
                      {m.content || (streaming && i === chat.length - 1 ? "…" : "")}
                    </div>
                  )}
                </div>
              ))}
              {tools.length > 0 && (
                <div className="ai-tool-timeline">
                  <div className="ai-tool-head">
                    <span>本轮工具</span>
                    <span className="muted small">{tools.length}</span>
                  </div>
                  {tools.map((t, i) => (
                    <div className="ai-tool-item" key={"tool" + i}>
                      <span className="ai-tool-ico">{toolIcon(t.name)}</span>
                      <span className="ai-tool-text">
                        <b>{t.name}</b>
                        {t.detail && <span>{t.detail}</span>}
                      </span>
                    </div>
                  ))}
                </div>
              )}
              <div ref={bottom} />
            </div>
          </div>
          <div className="ai-composer">
            <textarea
              ref={ta}
              rows={2}
              value={input}
              placeholder={placeholder}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  void send();
                }
              }}
            />
            <div className="ai-composer-bar">
              <div className="ai-agent-wrap">
                <button
                  className="ai-agent-trigger"
                  aria-label="选择 Agent"
                  aria-expanded={agentMenu}
                  disabled={streaming}
                  onClick={() => setAgentMenu((v) => !v)}
                >
                  <span className="agent-mark xs" style={{ background: tone.bg, color: tone.fg }}>
                    {mark}
                  </span>
                  <span>{agent.name}</span>
                  <ChevronDown size={12} />
                </button>
                {agentMenu && (
                  <>
                    <button className="ai-pop-scrim" aria-label="关闭" onClick={() => setAgentMenu(false)} />
                    <div className="ai-agent-pop up" role="menu">
                      <div className="ai-agent-pop-head">
                        <span>本机 Agent</span>
                        <button
                          className="btn-ghost small"
                          onClick={() => {
                            setAgentMenu(false);
                            set({ view: "settings", settingsSec: "agents" });
                          }}
                        >
                          <Settings2 size={12} /> 管理
                        </button>
                      </div>
                      {agents.map((a) => {
                        const t = agentTone(a.kind);
                        return (
                          <button
                            key={a.id}
                            className={"ai-agent-option" + (a.id === agent.id ? " on" : "")}
                            role="menuitem"
                            onClick={() => chooseAgent(a.id)}
                          >
                            <span className="agent-mark" style={{ background: t.bg, color: t.fg }}>
                              {agentMark(a.kind)}
                            </span>
                            <span className="ai-agent-option-main">
                              <span className="ai-agent-option-name">
                                {a.name}
                                {a.experimental && <span className="agent-badge">实验</span>}
                                {a.id === defaultId && <span className="agent-badge soft">默认</span>}
                              </span>
                              <span className="ai-agent-option-sub">
                                {agentTagline(a.kind)} · {a.version}
                              </span>
                            </span>
                            {a.id === agent.id && <Check size={14} className="ai-agent-check" />}
                          </button>
                        );
                      })}
                      <div className="ai-agent-pop-note">
                        {agent.experimental && (
                          <>
                            这个适配器还没在真机验证，命令/事件格式可能随版本变化。
                            <br />
                          </>
                        )}
                        {agent.kind === "claude"
                          ? "Claude Code 会自动注入 Xin 的 MCP 工具。"
                          : "Xin 工具需要在 agent 自己那边配置 xin MCP。"}
                      </div>
                    </div>
                  </>
                )}
              </div>
              {models.length > 0 && (
                <select
                  className="ai-model"
                  aria-label="模型"
                  title="模型（自动 = 用 agent 自己的默认）"
                  value={model}
                  onChange={(e) => setModel(e.target.value)}
                >
                  <option value="">自动模型</option>
                  {models.map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                </select>
              )}
              {mode === "chat" && contextItems.length > 0 && (
                <span
                  className="ai-context-pill"
                  title={contextItems.map((x) => x.name).join("\n")}
                >
                  <Layers size={12} />
                  上下文 {contextItems.length}
                </span>
              )}
              {status && <span className="ai-agent-pill">{status}</span>}
              <span className="ai-composer-fill" />
              {streaming ? (
                <button className="send stop" title="停止生成" aria-label="停止生成" onClick={stop}>
                  <Square size={11} fill="currentColor" />
                </button>
              ) : (
                <button
                  className="send"
                  title="发送"
                  aria-label="发送"
                  disabled={!input.trim() || !modeReady}
                  onClick={send}
                >
                  <ArrowUp size={15} />
                </button>
              )}
            </div>
          </div>
        </>
      )}
    </div>
  );
}
