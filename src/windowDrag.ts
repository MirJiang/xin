import { getCurrentWindow } from "@tauri-apps/api/window";

/**
 * 无边框窗口的拖动。窗口没有系统标题栏，能拖动的地方都要自己接。
 *
 * 规则（顶栏、顶边一圈、侧栏顶部共用）：
 * - 标了 `data-win-drag` 的区域：左键按下后移动超过 4px 才开始拖动窗口，单击不触发；
 * - 双击这些区域切换最大化；
 * - 按钮、输入框、链接等交互元素自己处理点击，不抢它们的按下事件。
 *
 * 拖动前若窗口处于最大化，先还原再拖（否则无边框窗口直接拖不动）。
 */

const MOVE_PX = 4;

/** 不能拿来拖动窗口的元素：它们自己要处理点击或文字选择 */
export const INTERACTIVE_SELECTOR = [
  "button",
  "a",
  "input",
  "textarea",
  "select",
  "label",
  "[role='button']",
  "[role='tab']",
  "[role='menuitem']",
  "[contenteditable='true']",
  ".dd",
  ".emoji-mask",
  ".emoji-pop",
  ".page-icon",
].join(", ");

/** 从按下点开始跟踪，移动够了就把拖动交给系统。顶栏和 `data-win-drag` 区域共用。 */
export function startWindowDragTracking(sx: number, sy: number): void {
  let win: ReturnType<typeof getCurrentWindow>;
  try {
    win = getCurrentWindow();
  } catch {
    return; // 浏览器预览里没有 Tauri 窗口
  }
  let started = false;
  const cleanup = () => {
    document.removeEventListener("mousemove", onMove, true);
    document.removeEventListener("mouseup", onUp, true);
  };
  const onMove = (ev: MouseEvent) => {
    if (started) return;
    if (Math.abs(ev.clientX - sx) + Math.abs(ev.clientY - sy) < MOVE_PX) return;
    started = true;
    cleanup();
    void win
      .isMaximized()
      .then(async (max) => {
        if (max) await win.unmaximize();
        await win.startDragging();
      })
      .catch(() => {
        /* 没有权限或浏览器预览：静默跳过，不影响点击 */
      });
  };
  const onUp = () => cleanup();
  document.addEventListener("mousemove", onMove, true);
  document.addEventListener("mouseup", onUp, true);
}

/** 目标是否落在可拖动区域（且不是交互元素） */
function isDragZone(target: EventTarget | null): boolean {
  const el = target as Element | null;
  if (!el || typeof el.closest !== "function") return false;
  if (!el.closest("[data-win-drag]")) return false;
  return !el.closest(INTERACTIVE_SELECTOR);
}

/**
 * 在 document 上统一接管所有 `[data-win-drag]` 区域（拖动 + 双击最大化）。
 * 返回卸载函数。顶栏自己有 capture 阶段的处理，不标这个属性，所以不会重复触发。
 */
export function installWindowDragZones(): () => void {
  const onDown = (e: MouseEvent) => {
    if (e.button !== 0 || e.detail !== 1 || !isDragZone(e.target)) return;
    startWindowDragTracking(e.clientX, e.clientY);
  };
  const onDblClick = (e: MouseEvent) => {
    if (!isDragZone(e.target)) return;
    try {
      void getCurrentWindow().toggleMaximize().catch(() => {});
    } catch {
      /* 浏览器预览里没有 Tauri 窗口 */
    }
  };
  document.addEventListener("mousedown", onDown, false);
  document.addEventListener("dblclick", onDblClick, false);
  return () => {
    document.removeEventListener("mousedown", onDown, false);
    document.removeEventListener("dblclick", onDblClick, false);
  };
}
