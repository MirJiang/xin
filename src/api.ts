import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface Folder {
  id: number;
  parent_id: number | null;
  name: string;
  sort: number;
}
export interface Page {
  id: number;
  folder_id: number | null;
  title: string;
  slug: string;
  rel_path: string;
  mtime: number;
  created: number;
}
export interface Hit {
  id: number;
  title: string;
  snippet: string;
}
export interface AiSettings {
  provider: string;
  model: string;
  base_url: string;
  api_key: string;
  ollama_url: string;
}
export interface Config {
  workspace: string | null;
  ai: AiSettings;
}
export interface Msg {
  role: string;
  content: string;
}

/** In Tauri use IPC; in a plain browser (web dev / CDP tests) use the --bridge HTTP server. */
const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const BRIDGE = "http://127.0.0.1:8788";

async function call<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) return invoke<T>(name, args);
  const res = await fetch(`${BRIDGE}/cmd/${name}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(args ?? {}),
  });
  const j = (await res.json()) as { ok: boolean; value: T; error?: string };
  if (!j.ok) throw new Error(j.error ?? "bridge error");
  return j.value;
}

/** AI stream events: Tauri events or bridge SSE. Returns unsubscribe. */
export function onAiEvent(handler: (event: string, payload: unknown) => void): () => void {
  if (inTauri) {
    const p1 = listen("ai-delta", (e) => handler("ai-delta", e.payload));
    const p2 = listen("ai-done", (e) => handler("ai-done", e.payload));
    return () => {
      p1.then((f) => f());
      p2.then((f) => f());
    };
  }
  const es = new EventSource(`${BRIDGE}/events`);
  es.onmessage = (m) => {
    const j = JSON.parse(m.data) as { event: string; payload: unknown };
    handler(j.event, j.payload);
  };
  return () => es.close();
}

export const api = {
  workspaceGet: () => call<{ path: string | null; default: string }>("workspace_get"),
  workspaceOpen: (path: string) => call<{ path: string }>("workspace_open", { path }),
  folderList: () => call<Folder[]>("folder_list"),
  folderCreate: (parentId: number | null, name: string) =>
    call<Folder>("folder_create", { parentId, name }),
  folderRename: (id: number, name: string) => call<void>("folder_rename", { id, name }),
  folderMove: (id: number, parentId: number | null) =>
    call<void>("folder_move", { id, parentId }),
  folderDelete: (id: number) => call<void>("folder_delete", { id }),
  pageList: () => call<Page[]>("page_list"),
  pageCreate: (folderId: number | null, title: string, blocks?: unknown) =>
    call<Page>("page_create", { folderId, title, blocks }),
  pageRename: (id: number, title: string) => call<Page>("page_rename", { id, title }),
  pageMove: (id: number, folderId: number | null) =>
    call<Page>("page_move", { id, folderId }),
  pageDelete: (id: number) => call<void>("page_delete", { id }),
  pageLoad: (id: number) =>
    call<{ page: Page; blocks: unknown[]; markdown: string }>("page_load", { id }),
  pageSave: (id: number, blocks: unknown) => call<Page>("page_save", { id, blocks }),
  pageExportMd: (id: number) => call<string>("page_export_md", { id }),
  searchQuery: (text: string, limit?: number) => call<Hit[]>("search_query", { text, limit }),
  searchReindex: () => call<void>("search_reindex"),
  settingsGet: () => call<Config>("settings_get"),
  settingsSet: (config: Config) => call<void>("settings_set", { config }),
  aiSettingsGet: () => call<AiSettings>("ai_settings_get"),
  aiSettingsSet: (ai: AiSettings) => call<void>("ai_settings_set", { ai }),
  aiChat: (streamId: string, messages: Msg[]) =>
    call<string>("ai_chat", { streamId, messages }),
  aiTask: (task: string, pageId: number) => call<string>("ai_task", { task, pageId }),
};