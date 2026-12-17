import { useEffect, useRef } from "react";
import type { ReactNode } from "react";
import { openExternal } from "../api";
import { alertDialog } from "../confirm";

/** 只有这两类地址交给系统浏览器；锚点、相对路径一律不跳转 */
const EXTERNAL_HREF = /^(https?:|mailto:)/i;

let ctrlHintInstalled = false;

/** 按住 Ctrl / ⌘ 时给 <html> 加 `ctrl-held`，链接才显示成手型，提示「现在点击会打开」 */
function installCtrlHint() {
  if (ctrlHintInstalled || typeof window === "undefined") return;
  ctrlHintInstalled = true;
  const set = (on: boolean) => document.documentElement.classList.toggle("ctrl-held", on);
  window.addEventListener("keydown", (e) => set(e.ctrlKey || e.metaKey));
  window.addEventListener("keyup", (e) => set(e.ctrlKey || e.metaKey));
  window.addEventListener("blur", () => set(false));
}

/**
 * 只读富内容（Markdown 预览、代码高亮、表格、大文件行视图、AI 回复）的交互守卫。
 * 挂在容器上，对内部 innerHTML 的变化不敏感（用的是事件委托）。
 *
 * 1. 链接：不管点哪里，webview 都不自己跳转——否则整个应用窗口会被文档带走。
 *    只有 Ctrl/⌘ + 左键点到 http(s)/mailto，才用系统默认浏览器打开；中键点击同样拦下。
 * 2. 拖拽：禁止把选中的文字、链接、图片拖出去。Tauri 的 dragDropEnabled 会让页面内的
 *    拖拽一律「不允许放下」，于是出现红色禁止图标；只读内容本来也不需要拖出去。
 * 3. 选区：按下鼠标时若已有选区，先清掉再开始新选区。否则在已选中的文字上按下，
 *    会被当成「拖动选中文字」（也就是那个红色图标），选区没法从这里重新拉。
 *    按住 Shift 不清（保留扩展选区），双击/三击不清（保留选词/选行）。
 */
export function guardReadonlyHtml(root: HTMLElement, options?: { preserveSelection?: boolean }): () => void {
  installCtrlHint();

  const onClick = (e: MouseEvent) => {
    const a = (e.target as Element | null)?.closest?.("a");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("href") ?? "";
    if (e.button !== 0 || !(e.ctrlKey || e.metaKey) || !EXTERNAL_HREF.test(href)) return;
    openExternal(href).catch((err) => {
      void alertDialog(`打不开这个链接：${String(err).replace(/^Error:\s*/, "")}`);
    });
  };

  const onAuxClick = (e: MouseEvent) => {
    if ((e.target as Element | null)?.closest?.("a")) e.preventDefault();
  };

  const onDragStart = (e: DragEvent) => {
    e.preventDefault();
  };

  const onMouseDown = (e: MouseEvent) => {
    if (options?.preserveSelection) return;
    if (e.button !== 0 || e.shiftKey || e.detail > 1) return;
    const sel = window.getSelection();
    if (sel && !sel.isCollapsed) sel.removeAllRanges();
  };

  root.addEventListener("click", onClick);
  root.addEventListener("auxclick", onAuxClick);
  root.addEventListener("dragstart", onDragStart);
  root.addEventListener("mousedown", onMouseDown);
  return () => {
    root.removeEventListener("click", onClick);
    root.removeEventListener("auxclick", onAuxClick);
    root.removeEventListener("dragstart", onDragStart);
    root.removeEventListener("mousedown", onMouseDown);
  };
}

/** 包一层只读容器：内部内容随便换（innerHTML / 子节点），守卫一直有效 */
export function ReadonlyBox({ className, children }: { className?: string; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current;
    return el ? guardReadonlyHtml(el) : undefined;
  }, []);
  return (
    <div ref={ref} className={className}>
      {children}
    </div>
  );
}
