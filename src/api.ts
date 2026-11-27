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
  icon: string | null;
  favorite: boolean;
  cover: string | null;
}
export interface PageComment {
  id: number;
  author: string;
  content: string;
  resolved: boolean;
  created: number;
}
export interface TrashItem {
  kind: "page" | "database";
  id: number;
  title: string;
  deleted_at: number;
  subtitle: string | null;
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
export interface McpSettings {
  enabled: boolean;
  policy: "read" | "rw" | "all" | string;
  tools: Record<string, boolean>;
  approval: boolean;
}
export interface McpPending {
  id: number;
  tool: string;
  args: unknown;
  created: number;
  status: "pending" | "approved" | "rejected" | string;
  result: string | null;
}
export interface Config {
  workspace: string | null;
  ai: AiSettings;
  mcp: McpSettings;
}
export interface Msg {
  role: string;
  content: string;
}

export type FieldType =
  | "text"
  | "number"
  | "select"
  | "multi_select"
  | "date"
  | "checkbox"
  | "url";

export interface FieldOption {
  id: string;
  name: string;
  color?: string;
}
export interface DbField {
  id: number;
  database_id: number;
  name: string;
  type: FieldType;
  config: { options?: FieldOption[] };
  sort: number;
}
export interface DbView {
  id: number;
  database_id: number;
  name: string;
  type: "grid" | "board" | "calendar";
  config: {
    groupBy?: number;
    dateField?: number;
    sort?: { fieldId: number; desc: boolean };
    calendarMode?: "month" | "week";
    weekStart?: 0 | 1;
    endField?: number | null;
    filters?: { fieldId: number; op: string; value?: string }[];
    colWidths?: Record<string, number>;
    rowHeight?: "compact" | "normal" | "tall";
    frozen?: number;
  };
  sort: number;
}
export interface Database {
  id: number;
  name: string;
  created: number;
  mtime: number;
  fields: DbField[];
  views: DbView[];
  row_count: number;
  favorite: boolean;
}
export interface DbRow {
  id: number;
  database_id: number;
  data: Record<string, unknown>;
  sort: number;
  created: number;
  mtime: number;
}

export interface SyncStatus {
  initialized: boolean;
  branch: string;
  remote: string | null;
  dirty: number;
  ahead: number;
  behind: number;
  last_commit: string | null;
  last_time: string | null;
  error: string | null;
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
  workspaceGet: () =>
    call<{ path: string | null; default: string; missing?: string | null }>("workspace_get"),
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
  aiCancel: (streamId: string) => call<void>("ai_cancel", { streamId }),
  aiModels: () => call<string[]>("ai_models"),

  // database domain (P2)
  dbList: () => call<Database[]>("db_list"),
  dbCreate: (name: string) => call<Database>("db_create", { name }),
  dbRename: (id: number, name: string) => call<Database>("db_rename", { id, name }),
  dbDelete: (id: number) => call<void>("db_delete", { id }),
  dbLoad: (id: number) => call<{ database: Database; rows: DbRow[] }>("db_load", { id }),
  fieldCreate: (dbId: number, name: string, ty: FieldType, config?: unknown) =>
    call<DbField>("field_create", { dbId, name, ty, config }),
  fieldUpdate: (id: number, name?: string, config?: unknown) =>
    call<DbField>("field_update", { id, name, config }),
  fieldDelete: (id: number) => call<void>("field_delete", { id }),
  fieldMove: (id: number, delta: number) => call<DbField[]>("field_move", { id, delta }),
  fieldConvert: (id: number, ty: FieldType) => call<DbField>("field_convert", { id, ty }),
  rowsDelete: (ids: number[]) => call<void>("rows_delete", { ids }),
  rowsPatch: (ids: number[], patch: Record<string, unknown>) =>
    call<void>("rows_patch", { ids, patch }),
  rowsReorder: (dbId: number, ids: number[]) => call<DbRow[]>("rows_reorder", { dbId, ids }),
  viewUpdate: (id: number, name?: string, config?: unknown) =>
    call<DbView>("view_update", { id, name, config }),
  rowList: (dbId: number) => call<DbRow[]>("row_list", { dbId }),
  rowCreate: (dbId: number, data?: Record<string, unknown>) =>
    call<DbRow>("row_create", { dbId, data }),
  rowUpdate: (id: number, data: Record<string, unknown>) =>
    call<DbRow>("row_update", { id, data }),
  rowPatch: (id: number, patch: Record<string, unknown>) =>
    call<DbRow>("row_patch", { id, patch }),
  rowMove: (id: number, sort: number) => call<DbRow>("row_move", { id, sort }),
  rowDelete: (id: number) => call<void>("row_delete", { id }),

  // trash / favorites / page meta (P2.5)
  pagePurge: (id: number) => call<void>("page_purge", { id }),
  pageSetIcon: (id: number, icon: string | null) => call<Page>("page_set_icon", { id, icon }),
  pageSetFavorite: (id: number, favorite: boolean) =>
    call<Page>("page_set_favorite", { id, favorite }),
  pageSetCover: (id: number, cover: string | null) => call<Page>("page_set_cover", { id, cover }),
  commentsList: (pageId: number) => call<PageComment[]>("comments_list", { pageId }),
  commentAdd: (pageId: number, content: string) =>
    call<PageComment>("comment_add", { pageId, content }),
  commentResolve: (id: number, resolved: boolean) =>
    call<void>("comment_resolve", { id, resolved }),
  commentDelete: (id: number) => call<void>("comment_delete", { id }),
  attachSave: (filename: string, data: string) =>
    call<string>("attach_save", { filename, data }),
  attachPath: (rel: string) => call<string>("attach_path", { rel }),
  dbSetFavorite: (id: number, favorite: boolean) =>
    call<void>("db_set_favorite", { id, favorite }),
  trashList: () => call<TrashItem[]>("trash_list"),
  trashRestore: (kind: "page" | "database", id: number) =>
    call<void>("trash_restore", { kind, id }),
  trashPurge: (kind: "page" | "database", id: number) =>
    call<void>("trash_purge", { kind, id }),
  favoritesList: () => call<TrashItem[]>("favorites_list"),

  // views + sync (P3)
  viewCreate: (dbId: number, name: string, ty: "grid" | "board" | "calendar") =>
    call<DbView>("view_create", { dbId, name, ty }),
  viewDelete: (id: number) => call<void>("view_delete", { id }),
  syncStatus: () => call<SyncStatus>("sync_status"),
  syncInit: () => call<SyncStatus>("sync_init"),
  syncSetRemote: (url: string) => call<SyncStatus>("sync_set_remote", { url }),
  syncCommit: (message: string) => call<SyncStatus>("sync_commit", { message }),
  syncPull: () => call<SyncStatus>("sync_pull"),
  syncPush: () => call<SyncStatus>("sync_push"),

  // MCP permissions / approval
  mcpPendingList: () => call<McpPending[]>("mcp_pending_list"),
  mcpApprove: (id: number) => call<unknown>("mcp_pending_approve", { id }),
  mcpReject: (id: number) => call<void>("mcp_pending_reject", { id }),

  // AI chat history
  chatSessionOpen: (pageId: number | null) =>
    call<{ id: number; title: string; messages: Msg[] }>("chat_session_open", { pageId }),
  chatAppend: (sessionId: number, role: string, content: string) =>
    call<void>("chat_append", { sessionId, role, content }),
  chatSessionGet: (id: number) =>
    call<{ id: number; title: string; page_id: number | null; messages: Msg[] }>("chat_session_get", { id }),
  chatSessions: () =>
    call<{ id: number; page_id: number | null; title: string; mtime: number }[]>("chat_sessions"),
  chatNewSession: (pageId: number | null) => call<number>("chat_new_session", { pageId }),
  chatClear: (sessionId: number) => call<void>("chat_clear", { sessionId }),

  // reminders
  dueTasks: () =>
    call<
      { database: string; database_id: number; row_id: number; title: string; date: string; overdue: boolean }[]
    >("due_tasks"),
};