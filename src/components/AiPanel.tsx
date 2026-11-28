import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, PointerEvent as ReactPointerEvent } from "react";
import { ArrowUp, Bot, FileDown, FileUp, History, MessageSquarePlus, Square, Trash2, X } from "lucide-react";
import { api, onAiEvent } from "../api";
import type { AiProvider, Msg } from "../api";
import { useApp } from "../store";
import { confirmDialog } from "../confirm";

/** 面板宽度可以拖左边缘调，记在本地，下次打开还是它 */
const W_KEY = "xin.aiPanelWidth";
const W_DEFAULT = 480;
const W_MIN = 320;
const W_MAX = 900;
const clampW = (w: number) => Math.max(W_MIN, Math.min(W_MAX, Math.round(w)));
/** 输入框最多长到这么高，再多就自己滚 */
const TA_MAX = 152;

export default function AiPanel() {
  const { chat, streaming, sel, insertMd, lastTask, set, config } = useApp();
  const [input, setInput] = useState("");
  const [sessionId, setSessionId] = useState<number | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [sessions, setSessions] = useState<
    { id: number; title: string; page_id: number | null; mtime: number }[]
  >([]);
  /** 本次面板选中的 provider / 模型（可以在多条配置之间随便切） */
  const [providerId, setProviderId] = useState("");
  const [model, setModel] = useState("");
  /** 每个 provider 拉到的可选模型，切过去过一次就有缓存 */
  const [modelCache, setModelCache] = useState<Record<string, string[]>>({});
  const [width, setWidth] = useState(() => clampW(Number(localStorage.getItem(W_KEY)) || W_DEFAULT));
  const [resizing, setResizing] = useState(false);
  const widthRef = useRef(width);
  widthRef.current = width;
  const drag = useRef<{ x: number; w: number } | null>(null);
  const bottom = useRef<HTMLDivElement>(null);
  const ta = useRef<HTMLTextAreaElement>(null);
  const streamBuf = useRef("");
  const lastStream = useRef<string | null>(null);
  const cancelled = useRef(false);

  const providers = config?.ai.providers ?? [];
  const active = providers.find((p) => p.id === providerId) ?? providers[0];

  // 配置变了（首次载入 / 设置里改了）就对齐选中项
  useEffect(() => {
    if (!providers.length) return;
    if (providers.some((p) => p.id === providerId)) return;
    const next = providers.find((p) => p.id === config?.ai.active) ?? providers[0];
    setProviderId(next.id);
    setModel(next.model);
  }, [providers, providerId, config]);

  // 切 provider 时补一次「这个服务上有哪些模型」，结果缓存住
  useEffect(() => {
    if (!active) return;
    const id = active.id;
    let alive = true;
    api
      .aiModels(id)
      .then((list) => {
        if (alive) setModelCache((c) => ({ ...c, [id]: list }));
      })
      .catch(() => {
        /* 拉不到就只显示配置里的默认模型 */
      });
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active?.id]);

  const switchProvider = async (id: string) => {
    setProviderId(id);
    const c = useApp.getState().config;
    if (!c || c.ai.active === id) return;
    // 记住这次选择，下次打开面板还是它
    const next = { ...c.ai, active: id };
    try {
      await api.aiSettingsSet(next);
      set({ config: { ...c, ai: next } });
    } catch {
      /* 记忆失败不影响本次使用 */
    }
  };

  /** 一个下拉框里同时选 provider 和模型：值编码成 "providerId|model" */
  const modelsOf = (p: AiProvider) =>
    Array.from(new Set([p.model, ...(modelCache[p.id] ?? [])].filter(Boolean)));
  const selValue = active ? `${active.id}|${model || active.model || ""}` : "";
  const pickModel = (v: string) => {
    const cut = v.indexOf("|");
    const pid = cut < 0 ? v : v.slice(0, cut);
    const m = cut < 0 ? "" : v.slice(cut + 1);
    setModel(m);
    if (pid && pid !== providerId) void switchProvider(pid);
  };

  // 拖左边缘改宽度（面板在右边，往左拖 = 变宽）
  const startResize = (e: ReactPointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, w: widthRef.current };
    setResizing(true);
  };
  const onResize = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    setWidth(clampW(d.w - (e.clientX - d.x)));
  };
  const endResize = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!drag.current) return;
    drag.current = null;
    setResizing(false);
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      /* 指针已经没了 */
    }
    localStorage.setItem(W_KEY, String(widthRef.current));
  };
  const nudge = (delta: number) => {
    const w = clampW(widthRef.current + delta);
    setWidth(w);
    localStorage.setItem(W_KEY, String(w));
  };

  // restore the persisted session for the current page (spec §5 chat_session/chat_message)
  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const s = await api.chatSessionOpen(sel);
        if (!alive) return;
        setSessionId(s.id);
        if (s.messages.length) set({ chat: s.messages });
        else set({ chat: [] });
      } catch {
        /* no workspace yet — keep the in-memory chat */
      }
    })();
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sel]);

  const openSessions = async () => {
    setSessions(await api.chatSessions());
    setHistoryOpen((v) => !v);
  };

  const switchSession = async (id: number) => {
    const s = await api.chatSessionGet(id);
    setSessionId(s.id);
    set({ chat: s.messages });
    setHistoryOpen(false);
  };

  const newSession = async () => {
    const id = await api.chatNewSession(sel);
    setSessionId(id);
    set({ chat: [] });
    setHistoryOpen(false);
  };

  useEffect(() => {
    const un = onAiEvent((event, payload) => {
      if (event === "ai-delta") {
        const p = payload as { id: string; delta: string };
        streamBuf.current += p.delta;
        const text = streamBuf.current;
        const cur = useApp.getState().chat;
        const next = [...cur];
        next[next.length - 1] = { role: "assistant", content: text };
        set({ chat: next });
      } else if (event === "ai-done") {
        set({ streaming: false });
      }
    });
    return un;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    bottom.current?.scrollIntoView({ behavior: "smooth" });
  }, [chat]);

  // 输入框跟着内容长高（最多 TA_MAX，之后自己滚）
  useEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, TA_MAX) + "px";
  }, [input]);

  const push = (m: Msg) => set({ chat: [...useApp.getState().chat, m] });

  const send = async () => {
    const q = input.trim();
    if (!q || streaming) return;
    setInput("");
    // 多轮上下文裁剪：只带最近 12 条，避免越聊越贵/越慢
    const all = [...useApp.getState().chat, { role: "user", content: q }];
    const history = all.slice(-12);
    set({ chat: all, streaming: true });
    streamBuf.current = "";
    push({ role: "assistant", content: "" });
    if (sessionId != null) await api.chatAppend(sessionId, "user", q);
    const id = crypto.randomUUID();
    lastStream.current = id;
    try {
      await api.aiChat(id, history, active?.id, model || active?.model);
      const answer = useApp.getState().chat[useApp.getState().chat.length - 1]?.content ?? "";
      if (sessionId != null && answer && !cancelled.current) await api.chatAppend(sessionId, "assistant", answer);
    } catch (e) {
      const cur = [...useApp.getState().chat];
      cur[cur.length - 1] = { role: "assistant", content: cancelled.current ? "（已停止）" : `出错：${e}` };
      set({ chat: cur, streaming: false });
    }
  };

  const stop = async () => {
    cancelled.current = true;
    set({ streaming: false });
    if (lastStream.current) await api.aiCancel(lastStream.current).catch(() => {});
  };

  const task = async (kind: "summarize" | "organize" | "continue", label: string) => {
    if (sel == null || streaming) return;
    set({ streaming: true });
    push({ role: "user", content: `［${label}当前文档］` });
    push({ role: "assistant", content: "…" });
    if (sessionId != null) await api.chatAppend(sessionId, "user", `［${label}当前文档］`);
    try {
      const text = await api.aiTask(kind, sel, active?.id, model || active?.model);
      const cur = [...useApp.getState().chat];
      cur[cur.length - 1] = { role: "assistant", content: text };
      set({ chat: cur, streaming: false, lastTask: kind });
      if (sessionId != null) await api.chatAppend(sessionId, "assistant", text);
    } catch (e) {
      const cur = [...useApp.getState().chat];
      cur[cur.length - 1] = { role: "assistant", content: `出错：${e}` };
      set({ chat: cur, streaming: false });
    }
  };

  const clearSession = async () => {
    if (sessionId == null) return;
    if (!(await confirmDialog("清空当前会话的历史记录？"))) return;
    await api.chatClear(sessionId);
    set({ chat: [] });
  };

  /** 下拉框里一个 provider 的选项；多个服务时才分组，只有一个时就是平铺 */
  const optionsOf = (p: AiProvider) => {
    const list = modelsOf(p);
    if (!list.length) {
      return [
        <option key={p.id + "|"} value={`${p.id}|`}>
          （未设置模型）
        </option>,
      ];
    }
    return list.map((m) => (
      <option key={p.id + "|" + m} value={`${p.id}|${m}`}>
        {m}
      </option>
    ));
  };

  return (
    <aside className={"ai-panel" + (resizing ? " resizing" : "")} style={{ width }}>
      <div
        className="ai-grip"
        role="separator"
        aria-orientation="vertical"
        aria-label="拖动调整 AI 面板宽度"
        aria-valuenow={width}
        aria-valuemin={W_MIN}
        aria-valuemax={W_MAX}
        tabIndex={0}
        title="拖动调整宽度（←/→ 也可以）"
        onPointerDown={startResize}
        onPointerMove={onResize}
        onPointerUp={endResize}
        onPointerCancel={endResize}
        onKeyDown={(e: ReactKeyboardEvent<HTMLDivElement>) => {
          if (e.key === "ArrowLeft") {
            e.preventDefault();
            nudge(24);
          } else if (e.key === "ArrowRight") {
            e.preventDefault();
            nudge(-24);
          }
        }}
      />
      <div className="ai-head">
        <span className="ai-title">AI 助手</span>
        <div className="ai-head-actions">
          <button className="icon-btn" title="历史会话" aria-label="历史会话" onClick={openSessions}>
            <History size={15} />
          </button>
          <button className="icon-btn" title="新会话" aria-label="新会话" onClick={newSession}>
            <MessageSquarePlus size={15} />
          </button>
          <button className="icon-btn" title="清空会话" aria-label="清空会话" onClick={clearSession}>
            <Trash2 size={15} />
          </button>
          <button className="icon-btn" title="关闭面板" aria-label="关闭面板" onClick={() => set({ aiOpen: false })}>
            <X size={15} />
          </button>
        </div>
      </div>
      {historyOpen && (
        <div className="ai-history">
          {sessions.length === 0 && <div className="muted small">还没有历史会话</div>}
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
      <div className="ai-tasks">
        <button disabled={sel == null || streaming} onClick={() => task("summarize", "总结")}>
          总结
        </button>
        <button disabled={sel == null || streaming} onClick={() => task("organize", "整理")}>
          整理
        </button>
        <button disabled={sel == null || streaming} onClick={() => task("continue", "续写")}>
          续写
        </button>
      </div>
      <div className="ai-msgs">
        <div className="ai-msgs-inner">
          {chat.length === 0 && (
            <div className="ai-empty">
              <Bot size={34} strokeWidth={1.6} />
              <div className="ai-empty-title">告诉我你想了解什么，我来帮你分析</div>
              <div className="ai-empty-hint">上面三个按钮可以直接对当前文档做「总结 / 整理 / 续写」</div>
            </div>
          )}
          {chat.map((m, i) => (
            <div key={i} className={"msg " + m.role}>
              <div className="msg-body">{m.content || (streaming && i === chat.length - 1 ? "…" : "")}</div>
              {m.role === "assistant" && i === chat.length - 1 && !streaming && m.content && !m.content.startsWith("出错") && (
                <div className="msg-actions">
                  {lastTask === "continue" && (
                    <button onClick={() => insertMd?.(m.content, "append")}>
                      <FileDown size={13} /> 插入续写
                    </button>
                  )}
                  {lastTask === "organize" && (
                    <button onClick={() => insertMd?.(m.content, "replace")}>
                      <FileUp size={13} /> 替换文档
                    </button>
                  )}
                </div>
              )}
            </div>
          ))}
          <div ref={bottom} />
        </div>
      </div>
      <div className="ai-composer">
        <textarea
          ref={ta}
          rows={1}
          value={input}
          placeholder={
            streaming ? "回答中…（点右下角可以停止）" : "输入你的问题，我来帮你分析…（Enter 发送，Shift+Enter 换行）"
          }
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
            }
          }}
        />
        <div className="ai-composer-bar">
          <select
            className="ai-model-pill"
            aria-label="选择模型"
            title={active ? `模型：${active.name} · ${model || active.model || "未设置"}` : "选择模型"}
            value={selValue}
            disabled={providers.length === 0}
            onChange={(e) => pickModel(e.target.value)}
          >
            {providers.length === 0 && <option value="">未配置模型服务</option>}
            {providers.length > 1
              ? providers.map((p) => (
                  <optgroup key={p.id} label={p.name}>
                    {optionsOf(p)}
                  </optgroup>
                ))
              : active && optionsOf(active)}
          </select>
          {streaming ? (
            <button className="send stop" title="停止生成" aria-label="停止生成" onClick={stop}>
              <Square size={11} fill="currentColor" />
            </button>
          ) : (
            <button className="send" title="发送" aria-label="发送" disabled={!input.trim()} onClick={send}>
              <ArrowUp size={15} />
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}
