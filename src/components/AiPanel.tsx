import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ArrowUp, FileDown, FileUp, Sparkles, X } from "lucide-react";
import { api } from "../api";
import type { Msg } from "../api";
import { useApp } from "../store";

export default function AiPanel() {
  const { chat, streaming, sel, insertMd, lastTask, set } = useApp();
  const [input, setInput] = useState("");
  const bottom = useRef<HTMLDivElement>(null);
  const streamBuf = useRef("");

  useEffect(() => {
    const un1 = listen<{ id: string; delta: string }>("ai-delta", (e) => {
      streamBuf.current += e.payload.delta;
      const text = streamBuf.current;
      set((() => {
        const cur = useApp.getState().chat;
        const next = [...cur];
        next[next.length - 1] = { role: "assistant", content: text };
        return { chat: next };
      })());
    });
    const un2 = listen<{ id: string; text: string }>("ai-done", () => {
      set({ streaming: false });
    });
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
    };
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
    const history = [...useApp.getState().chat, { role: "user", content: q }];
    set({ chat: history, streaming: true });
    streamBuf.current = "";
    push({ role: "assistant", content: "" });
    const id = crypto.randomUUID();
    try {
      await api.aiChat(id, history);
    } catch (e) {
      const cur = [...useApp.getState().chat];
      cur[cur.length - 1] = { role: "assistant", content: `出错：${e}` };
      set({ chat: cur, streaming: false });
    }
  };

  const task = async (kind: "summarize" | "organize" | "continue", label: string) => {
    if (sel == null || streaming) return;
    set({ streaming: true });
    push({ role: "user", content: `［${label}当前文档］` });
    push({ role: "assistant", content: "…" });
    try {
      const text = await api.aiTask(kind, sel);
      const cur = [...useApp.getState().chat];
      cur[cur.length - 1] = { role: "assistant", content: text };
      set({ chat: cur, streaming: false, lastTask: kind });
    } catch (e) {
      const cur = [...useApp.getState().chat];
      cur[cur.length - 1] = { role: "assistant", content: `出错：${e}` };
      set({ chat: cur, streaming: false });
    }
  };

  return (
    <aside className="ai-panel">
      <div className="ai-head">
        <Sparkles size={15} />
        <span>AI 助手</span>
        <button className="icon-btn" onClick={() => set({ aiOpen: false })}>
          <X size={15} />
        </button>
      </div>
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
          placeholder={streaming ? "回答中…" : "输入消息，Enter 发送"}
          value={input}
          disabled={streaming}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && send()}
        />
        <button className="send" disabled={streaming || !input.trim()} onClick={send}>
          <ArrowUp size={15} />
        </button>
      </div>
    </aside>
  );
}