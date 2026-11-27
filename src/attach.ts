import { api } from "./api";

export const BRIDGE_BASE = "http://127.0.0.1:8788";
export const inTauriEnv = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** Turn a workspace-relative attachment path into something the UI can load. */
export async function attachmentUrl(rel: string): Promise<string> {
  if (!rel) return "";
  if (/^(https?:|data:|blob:)/.test(rel)) return rel;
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
