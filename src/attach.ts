import { api } from "./api";
import { useApp } from "./store";

export const BRIDGE_BASE = "http://127.0.0.1:8788";
export const inTauriEnv = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/**
 * 把工作区相对路径（附件/封面）变成 webview 能加载的 URL。
 *
 * 统一走内核的 loopback 只读服务（`/attach/<rel>?t=<token>`，支持 Range）；
 * 它和外部文件预览是同一条通道：随机端口 + 每次启动随机 token + 拒绝 `..`。
 * 拿不到服务信息时退回旧行为（Tauri asset 协议 / bridge `/file/`）。
 */
export async function attachmentUrl(rel: string): Promise<string> {
  if (!rel) return "";
  if (/^(https?:|data:|blob:)/.test(rel)) return rel;
  const assets = useApp.getState().assets;
  if (assets) {
    const enc = rel.split("/").map(encodeURIComponent).join("/");
    return `${assets.base}/attach/${enc}?t=${encodeURIComponent(assets.token)}`;
  }
  if (inTauriEnv) {
    const abs = await api.attachPath(rel);
    const { convertFileSrc } = await import("@tauri-apps/api/core");
    return convertFileSrc(abs);
  }
  return `${BRIDGE_BASE}/file/${rel.split("/").map(encodeURIComponent).join("/")}`;
}

/** Read a File into base64 (data: prefix stripped). */
export function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const fr = new FileReader();
    fr.onload = () => {
      const s = String(fr.result ?? "");
      resolve(s.slice(s.indexOf(",") + 1));
    };
    fr.onerror = () => reject(fr.error);
    fr.readAsDataURL(file);
  });
}

/** Upload a File into the workspace attachments folder; returns the relative path. */
export async function uploadAttachment(file: File): Promise<string> {
  const data = await fileToBase64(file);
  return api.attachSave(file.name || "file", data);
}
