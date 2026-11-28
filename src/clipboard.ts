/**
 * 复制文本。
 *
 * 桌面壳（WebView2）里 `navigator.clipboard.writeText` 可能弹出一个原生的「权限提示」窗口，
 * 打断操作；`document.execCommand("copy")` 走用户手势、不弹权限框，所以先从它开始，
 * 失败再退回 async clipboard API。
 */
export async function copyText(text: string): Promise<boolean> {
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.setAttribute("readonly", "");
    ta.style.position = "fixed";
    ta.style.top = "-1000px";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    ta.remove();
    if (ok) return true;
  } catch {
    /* fall through to the async API */
  }
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
