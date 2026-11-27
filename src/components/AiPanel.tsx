import { useEffect, useRef, useState } from "react";
import { ArrowUp, FileDown, FileUp, History, Plus, Sparkles, X } from "lucide-react";
import { api, onAiEvent } from "../api";
import type { Msg } from "../api";
import { useApp } from "../store";
import { confirmDialog } from "../confirm";

export default function AiPanel() {
  const { chat, streaming, sel, insertMd, lastTask, set } = useApp();
  const [input, setInput] = useState("");
  const [sessionId, setSessionId] = useState<number | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [sessions, setSessions] = useState<
    { id: number; title: string; page_id: number | null; mtime: number }[]
  >([]);
  const bottom = useRef<HTMLDivElement>(null);
  const streamBuf = useRef("");
  const lastStream = useRef<string | null>(null);
  const cancelled = useRef(false);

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
      await api.aiChat(id, history);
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
      const text = await api.aiTask(kind, sel);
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

  return (
    <aside className="ai-panel">
      <div className="ai-head">
        <Sparkles size={15} />
        <span>AI 助手</span>
        <button className="icon-btn" title="历史会话" onClick={openSessions}>
          <History size={15} />
        </button>
        <button className="icon-btn" title="新会话" onClick={newSession}>
          <Plus size={15} />
        </button>
        <button className="icon-btn" title="清空会话" onClick={clearSession}>
          <X size={15} />
        </button>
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
        {chat.length === 0 && (
          <div className="pane-empty">问点什么，或对当前文档用「总结 / 整理 / 续写」。先在设置里配好 provider。</div>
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
      <div className="ai-input">
        <input
          placeholder={streaming ? "回答中…（可点停止）" : "输入消息，Enter 发送"}
          value={input}
          disabled={streaming}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && send()}
        />
        {streaming ? (
          <button className="send stop" title="停止生成" onClick={stop}>
            ■
          </button>
        ) : (
          <button className="send" disabled={!input.trim()} onClick={send}>
            <ArrowUp size={15} />
          </button>
        )}
      </div>
    </aside>
  );
}