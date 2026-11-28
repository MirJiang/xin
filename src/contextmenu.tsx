//! 应用内右键菜单。
//!
//! 和 `confirm.tsx` 同一个理由：原生菜单（含 WebView 的系统菜单）会冻结渲染线程、
//! 也无法被自动化点击，所以右键统一走这层自绘浮层。
//!
//! 用法：在任意 `onContextMenu` 里调 `openContextMenu(e, items)`。
//! 文本框 / 可编辑区默认不接管（保留系统的复制 / 粘贴 / 输入法菜单）。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { create } from "zustand";

export type CtxEntry =
  | { sep: true }
  | {
      key: string;
      label: string;
      icon?: ReactNode;
      shortcut?: string;
      danger?: boolean;
      disabled?: boolean;
      onSelect: () => void | Promise<void>;
    };

/** 分隔线（`ctxSep` 让调用处少写一个对象）。 */
export const ctxSep: CtxEntry = { sep: true };

type Menu = { x: number; y: number; entries: CtxEntry[] };

const useCtx = create<{
  menu: Menu | null;
  openAt: (x: number, y: number, entries: CtxEntry[]) => void;
  close: () => void;
}>((set) => ({
  menu: null,
  openAt: (x, y, entries) => set({ menu: { x, y, entries } }),
  close: () => set({ menu: null }),
}));

/** Text fields keep the platform menu (copy/paste/IME); everything else is ours. */
export function isEditableTarget(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || typeof el.closest !== "function") return false;
  const tag = el.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  return !!el.isContentEditable || !!el.closest('[contenteditable="true"], .ProseMirror');
}

type Trigger = {
  clientX: number;
  clientY: number;
  target: EventTarget | null;
  preventDefault: () => void;
  stopPropagation: () => void;
};

export function openContextMenu(e: Trigger, entries: CtxEntry[], opts: { force?: boolean } = {}) {
  // collapse duplicate / leading / trailing separators
  const clean: CtxEntry[] = [];
  for (const en of entries) {
    if ("sep" in en) {
      if (clean.length > 0 && !("sep" in clean[clean.length - 1])) clean.push(en);
    } else {
      clean.push(en);
    }
  }
  while (clean.length > 0 && "sep" in clean[clean.length - 1]) clean.pop();
  if (clean.length === 0) return;
  if (!opts.force && isEditableTarget(e.target)) return;
  e.preventDefault();
  e.stopPropagation();
  useCtx.getState().openAt(e.clientX, e.clientY, clean);
}

export function closeContextMenu() {
  useCtx.getState().close();
}

/** 浮层本体；挂在 App 根部即可全局生效。 */
export function ContextMenuHost() {
  const menu = useCtx((s) => s.menu);
  const close = useCtx((s) => s.close);
  const boxRef = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  const [active, setActive] = useState(-1);

  // keep the popup inside the window
  useLayoutEffect(() => {
    if (!menu) {
      setPos(null);
      setActive(-1);
      return;
    }
    const el = boxRef.current;
    const w = el?.offsetWidth ?? 210;
    const h = el?.offsetHeight ?? 220;
    const pad = 6;
    setPos({
      left: Math.max(pad, Math.min(menu.x, window.innerWidth - w - pad)),
      top: Math.max(pad, Math.min(menu.y, window.innerHeight - h - pad)),
    });
  }, [menu]);

  useEffect(() => {
    if (!menu) return;
    const usable = menu.entries
      .map((en, i) => ("sep" in en || en.disabled ? -1 : i))
      .filter((i) => i >= 0);

    const move = (dir: 1 | -1) =>
      setActive((cur) => {
        if (usable.length === 0) return -1;
        const at = usable.indexOf(cur);
        if (at < 0) return dir === 1 ? usable[0] : usable[usable.length - 1];
        return usable[(at + dir + usable.length) % usable.length];
      });

    const run = (i: number) => {
      const en = menu.entries[i];
      if (!en || "sep" in en || en.disabled) return;
      close();
      void en.onSelect();
    };

    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        close();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        e.stopPropagation();
        move(1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        move(-1);
      } else if (e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        run(active);
      } else if (e.key === "Tab") {
        close();
      }
    };
    const onDown = (e: MouseEvent) => {
      if (!boxRef.current?.contains(e.target as Node)) close();
    };
    const onScroll = () => close();

    document.addEventListener("keydown", onKey, true);
    document.addEventListener("mousedown", onDown, true);
    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", close);
    window.addEventListener("blur", close);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("mousedown", onDown, true);
      document.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", close);
      window.removeEventListener("blur", close);
    };
  }, [menu, active, close]);

  if (!menu) return null;
  return (
    <div
      ref={boxRef}
      className="ctx-pop"
      role="menu"
      style={{
        left: pos?.left ?? menu.x,
        top: pos?.top ?? menu.y,
        visibility: pos ? "visible" : "hidden",
      }}
      onContextMenu={(e) => e.preventDefault()}
    >
      {menu.entries.map((en, i) =>
        "sep" in en ? (
          <div key={"sep" + i} className="ctx-sep" role="separator" />
        ) : (
          <button
            key={en.key}
            type="button"
            role="menuitem"
            disabled={en.disabled}
            className={"ctx-item" + (en.danger ? " danger" : "") + (i === active ? " active" : "")}
            onMouseEnter={() => setActive(i)}
            onClick={() => {
              close();
              void en.onSelect();
            }}
          >
            <span className="ctx-ico">{en.icon}</span>
            <span className="ctx-label">{en.label}</span>
            {en.shortcut && <span className="ctx-kbd">{en.shortcut}</span>}
          </button>
        ),
      )}
    </div>
  );
}
