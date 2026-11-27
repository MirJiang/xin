//! 应用内对话框：替代 window.confirm / window.alert / window.prompt。
//! 原生浏览器弹窗会冻结渲染线程（代理浏览器 CDP 无法操作），一律走这里的模态。
import { useEffect, useRef, useState } from "react";
import { create } from "zustand";

type Req =
  | { kind: "confirm"; message: string; danger: boolean; resolve: (ok: boolean) => void }
  | { kind: "alert"; message: string; resolve: () => void }
  | { kind: "prompt"; message: string; initial: string; resolve: (v: string | null) => void };

type State = {
  req: Req | null;
  open: (req: Req) => void;
  cancel: () => void;
  accept: (value?: string) => void;
};

export const useConfirm = create<State>((set, get) => ({
  req: null,
  open: (req) => {
    get().cancel(); // 同时只允许一个对话框；旧的按取消结算
    set({ req });
  },
  cancel: () => {
    const r = get().req;
    if (!r) return;
    set({ req: null });
    if (r.kind === "confirm") r.resolve(false);
    else if (r.kind === "prompt") r.resolve(null);
    else r.resolve();
  },
  accept: (value) => {
    const r = get().req;
    if (!r) return;
    set({ req: null });
    if (r.kind === "confirm") r.resolve(true);
    else if (r.kind === "prompt") r.resolve(value ?? "");
    else r.resolve();
  },
}));

/**  destructive 操作确认；返回用户是否点了「确认」。 */
export function confirmDialog(message: string, danger = true): Promise<boolean> {
  return new Promise((resolve) => useConfirm.getState().open({ kind: "confirm", message, danger, resolve }));
}

/** 错误/提示告知；单按钮关闭。 */
export function alertDialog(message: string): Promise<void> {
  return new Promise((resolve) => useConfirm.getState().open({ kind: "alert", message, resolve }));
}

/** 单行输入；取消返回 null（与 window.prompt 语义一致）。 */
export function promptDialog(message: string, initial = ""): Promise<string | null> {
  return new Promise((resolve) => useConfirm.getState().open({ kind: "prompt", message, initial, resolve }));
}

export function ConfirmHost() {
  const req = useConfirm((s) => s.req);
  const cancel = useConfirm((s) => s.cancel);
  const accept = useConfirm((s) => s.accept);
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const okRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!req) return;
    if (req.kind === "prompt") {
      setDraft(req.initial);
      // 等输入框挂载后聚焦全选
      window.setTimeout(() => {
        inputRef.current?.focus();
        inputRef.current?.select();
      }, 0);
    } else {
      okRef.current?.focus();
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        cancel();
      } else if (e.key === "Enter") {
        // 焦点在按钮上时交给按钮原生 click，避免「取消」被回车误确认
        if (e.target instanceof HTMLButtonElement) return;
        e.preventDefault();
        e.stopPropagation();
        accept(req.kind === "prompt" ? (inputRef.current?.value ?? "") : undefined);
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [req, cancel, accept]);

  if (!req) return null;
  return (
    <div className="modal-mask confirm-mask" onClick={cancel}>
      <div
        className="confirm-card"
        role="dialog"
        aria-modal="true"
        aria-label={req.kind === "prompt" ? "输入" : req.kind === "alert" ? "提示" : "确认操作"}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="confirm-msg">{req.message}</div>
        {req.kind === "prompt" && (
          <input
            ref={inputRef}
            className="confirm-input"
            value={draft}
            spellCheck={false}
            onChange={(e) => setDraft(e.target.value)}
          />
        )}
        <div className="confirm-actions">
          {req.kind !== "alert" && (
            <button className="btn-ghost" onClick={cancel}>
              取消
            </button>
          )}
          <button
            ref={okRef}
            className={req.kind === "confirm" && req.danger ? "btn-danger" : "btn-primary"}
            onClick={() => accept(req.kind === "prompt" ? draft : undefined)}
          >
            {req.kind === "alert" ? "知道了" : req.kind === "prompt" ? "确定" : "确认"}
          </button>
        </div>
      </div>
    </div>
  );
}
