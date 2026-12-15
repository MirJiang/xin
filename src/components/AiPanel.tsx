import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUp,
  Bot,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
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
  X,
} from "lucide-react";
import { api, onAiEvent } from "../api";
import type { AgentMcpStatus, AgentSession, AnalysisRun, Msg, Project } from "../api";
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
  "把主要业务流程和业务规则列出来",
  "用大白话讲讲这个项目是做什么的",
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
 * 一条回复的「思考 + 工具」折叠组：放在回复最上面，结束后自动收起，
 * 展开时每个工具压成一行（图标 + 名字 + 单行参数摘要），不占正文空间。
 */
function ProcBlock({
  msg,
  live,
  open,
  onToggle,
}: {
  msg: Msg;
  live: boolean;
  open: boolean;
  onToggle: () => void;
}) {
  const tools = msg.tools ?? [];
  const count = tools.length;
  const latest = count > 0 ? tools[count - 1] : null;
  const summary = [msg.think ? "思考" : "", count ? `${count} 个工具` : ""]
    .filter(Boolean)
    .join(" · ");
  return (
    <div className={"ai-proc" + (open ? " open" : "")}>
      <button
        className="ai-proc-head"
        aria-expanded={open}
        title={open ? "收起思考与工具" : "展开思考与工具"}
        onClick={onToggle}
      >
        <ChevronRight size={12} className={"ai-proc-chev" + (open ? " open" : "")} />
        <span className="ai-proc-title">思考与工具</span>
        <span className="ai-proc-sum">
          {live && latest ? `正在 ${latest.name}` : summary}
        </span>
        {live && <span className="ai-proc-live" aria-label="进行中" />}
      </button>
      {open && (
        <div className="ai-proc-body">
          {msg.think && <div className="ai-proc-think">{msg.think}</div>}
          {count > 0 && (
            <div className="ai-proc-tools">
              {tools.map((t, i) => (
                <div className="ai-proc-tool" key={i} title={t.detail || t.name}>
                  <span className="ai-proc-ico">{toolIcon(t.name)}</span>
                  <b>{t.name}</b>
                  {t.detail && <span className="ai-proc-detail">{t.detail}</span>}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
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
  /** 展开/收起的「思考与工具」：键是消息下标；没记录时跟随是否还在生成 */
  const [procOpen, setProcOpen] = useState<Record<number, boolean>>({});
  const [status, setStatus] = useState("");
  /** AI 弹层里的 xin MCP 快捷接入状态 */
  const [mcpSt, setMcpSt] = useState<AgentMcpStatus | null>(null);
  const [mcpBusy, setMcpBusy] = useState(false);
  const [mcpResult, setMcpResult] = useState<AgentMcpStatus | null>(null);
  const [mcpErr, setMcpErr] = useState("");
  /** 待确认提案（跨项目）：只是可选的确认卡片，不点也能在对话里调整 */
  const [pendingRuns, setPendingRuns] = useState<AnalysisRun[]>([]);
  const [runEdits, setRunEdits] = useState<Record<string, { include: boolean; name: string }>>({});
  /** 卡片展开状态；默认收起成一行 */
  const [runOpen, setRunOpen] = useState<Record<number, boolean>>({});
  const [runBusy, setRunBusy] = useState(false);
  const [runNote, setRunNote] = useState("");
  const [agentMenu, setAgentMenu] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [sessions, setSessions] = useState<AgentSessionRow[]>([]);
  const [historySession, setHistorySession] = useState<AgentSession | null>(null);
  const [historyBusy, setHistoryBusy] = useState<number | null>(null);
  const bottom = useRef<HTMLDivElement>(null);
  const ta = useRef<HTMLTextAreaElement>(null);
  const lastStream = useRef<string | null>(null);
  const streamingRef = useRef(streaming);
  streamingRef.current = streaming;
  const cancelled = useRef(false);
  const sessionRef = useRef<number | null>(null);
  sessionRef.current = sessionId;
  /** 本轮对话开始时间（秒）：agent 调 scan/propose 后用来把新提案归到当前会话 */
  const roundStart = useRef(0);
  /** 本轮属于哪个会话（中途切会话也不会把提案认到别的会话上） */
  const roundSession = useRef<number | null>(null);
  /** 待确认卡片的数据刷新函数（认领提案后立即刷一次） */
  const pendingLoader = useRef<() => void>(() => {});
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
        setProcOpen({});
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
    /** 一轮结束后：把这一轮里 agent 新产生/更新的 pending 提案归到当前会话（卡片只在当前会话显示） */
    const claimRound = () => {
      const sid = roundSession.current;
      const since = roundStart.current;
      if (!sid || !since) return;
      void api
        .analysisClaimRuns(sid, since - 2)
        .then((n) => {
          if (n > 0) pendingLoader.current();
        })
        .catch(() => {});
    };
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
          cur[cur.length - 1] = { ...last, content: last.content + p.delta };
          set({ chat: cur });
        }
        setStatus("生成中");
      } else if (event === "agent-thinking") {
        const p = payload as { id: string; delta?: string };
        if (p.id !== lastStream.current || !p.delta) return;
        const cur = [...useApp.getState().chat];
        const last = cur[cur.length - 1];
        if (last?.role === "assistant") {
          cur[cur.length - 1] = { ...last, think: (last.think ?? "") + p.delta };
          set({ chat: cur });
        }
        setStatus("思考中");
      } else if (event === "agent-tool") {
        const p = payload as { id: string; name?: string; detail?: string };
        if (p.id !== lastStream.current) return;
        const cur = [...useApp.getState().chat];
        const last = cur[cur.length - 1];
        if (last?.role === "assistant") {
          cur[cur.length - 1] = {
            ...last,
            tools: [...(last.tools ?? []), { name: p.name || "工具", detail: p.detail || "" }],
          };
          set({ chat: cur });
        }
        setStatus("调用工具");
      } else if (event === "agent-error") {
        const p = payload as { id: string; error?: string };
        if (p.id !== lastStream.current) return;
        setStatus(p.error || "出错了");
        claimRound();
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
            ...last,
            content: answer || (p.error ? `（${p.error}）` : "（已停止）"),
          };
          set({ chat: cur });
        }
        set({ streaming: false });
        setStatus(p.error || "完成");
        if (sessionRef.current && answer && !cancelled.current) {
          void api.agentAppend(sessionRef.current, "assistant", answer).catch(() => {});
        }
        cancelled.current = false;
        claimRound();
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
  }, [chat]);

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
    setProcOpen({});
    setStatus("");
    setExternalId("");
  };

  const chooseMode = (next: Mode) => {
    if (next === mode) return;
    setMode(next);
    setProcOpen({});
    setStatus("");
    setExternalId("");
  };

  const send = async (text?: string) => {
    const q = (text ?? input).trim();
    if (!q || streaming || !agent || !modeReady) return;
    if (text === undefined) setInput("");
    roundStart.current = Math.floor(Date.now() / 1000);
    roundSession.current = sessionRef.current;
    setProcOpen({});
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
    const id = crypto.randomUUID();
    lastStream.current = id;
    try {
      if (sessionId != null) {
        await api.agentAppend(sessionId, "user", q).catch(() => {});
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
          ? `[项目分析模式]\n项目：${activeProject.name}\n源码目录：${activeProject.roots.join("、")}\n请基于这些目录分析；先 list_projects / scan_project，propose_modules 后在对话里把模块清单发给用户、等用户用正常对话确认或调整（不要提示去项目页，也不要自己确认）；用户明确同意后调用 confirm_modules，再逐模块分析。\n\n`
          : "";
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
    setHistorySession(null);
    setSessions(await api.agentSessions(agent.id));
    setHistoryOpen(true);
  };

  const previewSession = async (id: number) => {
    setHistoryBusy(id);
    try {
      setHistorySession(await api.agentSessionGet(id));
    } finally {
      setHistoryBusy(null);
    }
  };

  useEffect(() => {
    if (!historyOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setHistoryOpen(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [historyOpen]);

  const newSession = async () => {
    if (!agent || !modeReady) return;
    const id = await api.agentSessionNew(sel, agent.id, workDir, PERMISSION, model || null);
    setSessionId(id);
    setExternalId("");
    setProcOpen({});
    set({ chat: [] });
    setStatus("");
    setHistoryOpen(false);
  };

  const switchSession = async (id: number) => {
    const s = await api.agentSessionGet(id);
    setSessionId(s.id);
    setExternalId(s.external_id ?? "");
    setModel(s.model ?? "");
    setProcOpen({});
    set({ chat: s.messages.map((m) => ({ role: m.role, content: m.content })) });
    setHistoryOpen(false);
  };

  const clearSession = async () => {
    if (sessionId == null) return;
    if (!(await confirmDialog("清空当前会话的历史记录？"))) return;
    await api.agentClear(sessionId);
    setProcOpen({});
    set({ chat: [] });
  };

  // 弹层打开时读一次当前 agent 的 MCP 状态（只读配置，不起进程）
  useEffect(() => {
    if (!agentMenu || !agent) return;
    let alive = true;
    setMcpSt(null);
    setMcpResult(null);
    setMcpErr("");
    void api
      .agentMcpStatus(agent.id)
      .then((s) => {
        if (alive) setMcpSt(s);
      })
      .catch(() => {
        if (alive) setMcpSt(null);
      });
    return () => {
      alive = false;
    };
  }, [agentMenu, agent?.id]);

  /** 弹层里一键接入：写配置 + 校验一次，结果直接显示在弹层里 */
  const installMcp = async () => {
    if (!agent || mcpBusy) return;
    setMcpBusy(true);
    setMcpErr("");
    setMcpResult(null);
    try {
      const st = await api.agentMcpInstall(agent.id);
      setMcpSt(st);
      setMcpResult(st);
    } catch (e) {
      setMcpErr(String(e));
    } finally {
      setMcpBusy(false);
    }
  };

  const verifyMcp = async () => {
    if (!agent || mcpBusy) return;
    setMcpBusy(true);
    setMcpErr("");
    try {
      const st = await api.agentMcpVerify(agent.id);
      setMcpSt(st);
      setMcpResult(st);
    } catch (e) {
      setMcpErr(String(e));
    } finally {
      setMcpBusy(false);
    }
  };

  // 待确认提案的「可选确认卡片」：只属于发起它的对话会话（按 chat_session_id 过滤）。
  // 新会话看不到旧会话的卡片，重新打开原会话还能看到；agent 在对话里确认后卡片自动消失。
  useEffect(() => {
    if (sessionId == null) {
      pendingLoader.current = () => {};
      setPendingRuns([]);
      return;
    }
    let alive = true;
    let busy = false;
    const load = async () => {
      if (busy) return;
      busy = true;
      try {
        const rows = await api.analysisPendingRuns(sessionId);
        if (!alive) return;
        setPendingRuns(rows);
        setRunEdits((prev) => {
          let changed = false;
          const next = { ...prev };
          for (const r of rows) {
            for (const m of r.modules) {
              const k = `${r.id}:${m.key}`;
              if (!next[k]) {
                next[k] = { include: m.status !== "excluded", name: m.name };
                changed = true;
              }
            }
          }
          return changed ? next : prev;
        });
      } catch {
        /* 没有工作区/数据库时忽略 */
      } finally {
        busy = false;
      }
    };
    pendingLoader.current = () => void load();
    setPendingRuns([]);
    void load();
    const t = window.setInterval(load, 3000);
    return () => {
      alive = false;
      window.clearInterval(t);
    };
  }, [sessionId]);

  const editOf = (runId: number, key: string, m: { name: string; status: string }) =>
    runEdits[`${runId}:${key}`] ?? { include: m.status !== "excluded", name: m.name };

  const toggleAllModules = (run: AnalysisRun) => {
    const allOn = run.modules.every((m) => editOf(run.id, m.key, m).include);
    setRunEdits((s) => {
      const next = { ...s };
      for (const m of run.modules) {
        const cur = s[`${run.id}:${m.key}`] ?? { include: m.status !== "excluded", name: m.name };
        next[`${run.id}:${m.key}`] = { ...cur, include: !allOn };
      }
      return next;
    });
  };

  /** 点卡片确认：和 agent 调 confirm_modules 是同一个后端动作；不点卡片也完全不影响对话 */
  const confirmRunFromCard = async (run: AnalysisRun) => {
    if (runBusy || streaming) return;
    const list = run.modules.map((m) => {
      const e = editOf(run.id, m.key, m);
      return { key: m.key, name: e.name.trim() || m.name, include: e.include };
    });
    const kept = list.filter((m) => m.include);
    if (kept.length === 0) {
      setRunNote("至少保留一个模块");
      return;
    }
    setRunBusy(true);
    setRunNote("");
    try {
      await api.analysisConfirmModules(run.id, list);
      setPendingRuns((rows) => rows.filter((x) => x.id !== run.id));
      const shown = kept.slice(0, 12).map((m) => m.name).join("、");
      const names = kept.length > 12 ? `${shown} 等 ${kept.length} 个` : shown;
      const last = [...useApp.getState().chat].reverse().find((m) => m.role === "assistant");
      const fromThisChat = !!last?.tools?.some((t) => /(propose_modules|scan_project)/i.test(t.name));
      const projectOk = mode === "chat" || activeProject?.id === run.project.id;
      if (fromThisChat && projectOk && agent && modeReady && !streaming) {
        setRunNote("已确认，agent 继续分析中…");
        await send(
          `我已在 Xin 的确认卡片上确认「${run.project.name}」的模块范围（run_id=${run.id}，共 ${kept.length} 个）：${names}。请直接用 get_module_map 继续逐模块分析并写文档，不要再确认。`,
        );
      } else {
        setRunNote("已确认。在对话里说「继续」即可。");
      }
      window.setTimeout(() => setRunNote(""), 8000);
    } catch (e) {
      setRunNote(String(e));
    } finally {
      setRunBusy(false);
    }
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
                setProcOpen({});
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
        <div className="ai-history-mask" onClick={() => setHistoryOpen(false)}>
          <aside
            className="ai-history-drawer"
            role="dialog"
            aria-modal="true"
            aria-labelledby="ai-history-title"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="ai-history-drawer-head">
              {historySession ? (
                <button
                  className="icon-btn"
                  aria-label="返回会话列表"
                  title="返回会话列表"
                  onClick={() => setHistorySession(null)}
                >
                  <ChevronRight size={16} className="ai-history-back" />
                </button>
              ) : (
                <History size={16} />
              )}
              <div className="ai-history-heading">
                <strong id="ai-history-title">{historySession?.title || "最近会话"}</strong>
                <span className="muted small">{agent?.name}</span>
              </div>
              <button
                className="icon-btn"
                aria-label="关闭历史会话"
                title="关闭"
                onClick={() => setHistoryOpen(false)}
              >
                <X size={16} />
              </button>
            </div>
            {historySession ? (
              <>
                <div className="ai-history-preview">
                  {historySession.messages.length === 0 && (
                    <div className="muted small ai-history-empty">这次会话还没有消息</div>
                  )}
                  {historySession.messages.map((message, index) => (
                    <div className={"msg " + message.role} key={index}>
                      {message.role === "assistant" && (
                        <div className="msg-meta">
                          <span>{agent?.name}</span>
                        </div>
                      )}
                      {message.role === "assistant" ? (
                        <div className="ai-md-wrap">
                          <AiMarkdown text={message.content} />
                        </div>
                      ) : (
                        <div className="msg-body">{message.content}</div>
                      )}
                    </div>
                  ))}
                </div>
                <div className="ai-history-drawer-foot">
                  <span className="muted small">预览不会改变当前页面</span>
                  <button
                    className="btn-primary small"
                    disabled={streaming}
                    onClick={() => void switchSession(historySession.id)}
                  >
                    {streaming ? "请先停止当前回答" : "继续这次会话"}
                  </button>
                </div>
              </>
            ) : (
              <div className="ai-history-list">
                {sessions.length === 0 && (
                  <div className="muted small ai-history-empty">还没有历史会话</div>
                )}
                {sessions.map((session) => (
                  <button
                    key={session.id}
                    className={"ai-history-item" + (session.id === sessionId ? " on" : "")}
                    disabled={historyBusy !== null}
                    onClick={() => void previewSession(session.id)}
                  >
                    <span className="ai-history-title">
                      {historyBusy === session.id ? "正在打开…" : session.title}
                    </span>
                    <span className="muted small">
                      {new Date(session.mtime * 1000).toLocaleDateString("zh-CN")}
                    </span>
                  </button>
                ))}
              </div>
            )}
          </aside>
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
                      ? "agent 会先了解项目业务，再把业务模块清单直接发在对话里；要合并/拆开/改名/去掉哪块直接说，同意后 agent 继续。"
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
              {chat.map((m, i) => {
                const live = streaming && i === chat.length - 1;
                const hasProc = m.role === "assistant" && ((m.tools?.length ?? 0) > 0 || !!m.think);
                const open = hasProc && (procOpen[i] ?? live);
                return (
                  <div key={i} className={"msg " + m.role + (live ? " live" : "")}>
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
                    {hasProc && (
                      <ProcBlock
                        msg={m}
                        live={live}
                        open={open}
                        onToggle={() => setProcOpen((s) => ({ ...s, [i]: !open }))}
                      />
                    )}
                    {m.role === "assistant" && !live ? (
                      <div className="ai-md-wrap">
                        <AiMarkdown text={m.content} />
                      </div>
                    ) : (
                      <div className="msg-body">{m.content || (live ? "…" : "")}</div>
                    )}
                  </div>
                );
              })}
              {pendingRuns.map((run) => {
                const modules = run.modules;
                const kept = modules.filter((m) => editOf(run.id, m.key, m).include).length;
                const open = !!runOpen[run.id];
                return (
                  <div className={"ai-run-card" + (open ? " open" : "")} key={"run" + run.id}>
                    <button
                      className="ai-run-head"
                      aria-expanded={open}
                      onClick={() => setRunOpen((s) => ({ ...s, [run.id]: !open }))}
                    >
                      <ChevronRight size={12} className={"ai-run-chev" + (open ? " open" : "")} />
                      <span className="ai-run-title">待确认模块 ·「{run.project.name}」</span>
                      <span className="ai-run-count">
                        {kept}/{modules.length}
                      </span>
                      <span className="ai-run-hint">也可以在对话里直接说哪里要改</span>
                    </button>
                    {open && (
                      <div className="ai-run-body">
                        <div className="ai-run-list">
                          {modules.map((m) => {
                            const e = editOf(run.id, m.key, m);
                            const k = `${run.id}:${m.key}`;
                            return (
                              <label className={"ai-run-item" + (e.include ? "" : " off")} key={k}>
                                <input
                                  type="checkbox"
                                  checked={e.include}
                                  onChange={() =>
                                    setRunEdits((s) => ({ ...s, [k]: { ...e, include: !e.include } }))
                                  }
                                />
                                <input
                                  className="ai-run-name"
                                  value={e.name}
                                  onChange={(ev) =>
                                    setRunEdits((s) => ({ ...s, [k]: { ...e, name: ev.target.value } }))
                                  }
                                />
                                <span className="ai-run-files">{m.file_count} 文件</span>
                                {m.paths.length > 0 && (
                                  <span className="ai-run-path" title={m.paths.join("\n")}>
                                    {m.paths.join(", ")}
                                  </span>
                                )}
                              </label>
                            );
                          })}
                        </div>
                        <div className="ai-run-actions">
                          <button className="btn-ghost small" onClick={() => toggleAllModules(run)}>
                            全选 / 反选
                          </button>
                          <button
                            className="btn-primary"
                            disabled={runBusy || streaming || kept === 0}
                            onClick={() => void confirmRunFromCard(run)}
                          >
                            <CheckCircle2 size={13} />{" "}
                            {runBusy ? "确认中…" : `确认 ${kept} 个模块`}
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
              {runNote && <div className="ai-run-note">{runNote}</div>}
              <div ref={bottom} />
            </div>
          </div>
          {streaming && (
            <div className="ai-activity" role="status" aria-live="polite">
              <span className="ai-activity-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span className="ai-activity-text">任务进行中</span>
              <span className="ai-activity-detail">{status || "正在生成回答"}</span>
            </div>
          )}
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
                        {agent.kind === "claude" ? (
                          <span>Xin 工具：对话时自动注入（--mcp-config），不用额外配置。</span>
                        ) : mcpSt && !mcpSt.supported ? (
                          <span>
                            这个 agent 还没有已知的 MCP 配置位置；可以到「设置 → MCP 权限」复制配置手动加。
                          </span>
                        ) : mcpSt?.installed ? (
                          <span className="ai-mcp-line">
                            <span className="ai-mcp-ok">
                              <Check size={11} /> Xin MCP 已接入{mcpSt.stale ? "（路径不一致）" : ""}
                            </span>
                            <button
                              className="ai-mcp-link"
                              disabled={mcpBusy}
                              onClick={() => void (mcpSt.stale ? installMcp() : verifyMcp())}
                            >
                              {mcpBusy ? "处理中…" : mcpSt.stale ? "重新接入" : "重新校验"}
                            </button>
                          </span>
                        ) : (
                          <span className="ai-mcp-line">
                            <span>Xin 工具还没接进 {agent.name}。</span>
                            <button
                              className="btn-ghost small"
                              disabled={mcpBusy || !mcpSt}
                              onClick={() => void installMcp()}
                            >
                              <Plug size={11} /> {mcpBusy ? "接入中…" : "一键接入 MCP"}
                            </button>
                          </span>
                        )}
                        {(mcpResult?.summary || mcpErr) && (
                          <div className={"ai-mcp-result" + (mcpResult?.ok ? " ok" : " err")}>
                            {mcpResult?.summary ?? mcpErr}
                          </div>
                        )}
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
              {status && !streaming && <span className="ai-agent-pill">{status}</span>}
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
                  onClick={() => void send()}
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
