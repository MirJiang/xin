import { invoke } from "@tauri-apps/api/core";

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

export const api = {
  workspaceGet: () => invoke<{ path: string | null; default: string }>("workspace_get"),
  workspaceOpen: (path: string) => invoke<{ path: string }>("workspace_open", { path }),
  folderList: () => invoke<Folder[]>("folder_list"),
  folderCreate: (parentId: number | null, name: string) =>
    invoke<Folder>("folder_create", { parentId, name }),
  folderRename: (id: number, name: string) => invoke<void>("folder_rename", { id, name }),
  folderMove: (id: number, parentId: number | null) =>
    invoke<void>("folder_move", { id, parentId }),
  folderDelete: (id: number) => invoke<void>("folder_delete", { id }),
  pageList: () => invoke<Page[]>("page_list"),
  pageCreate: (folderId: number | null, title: string, blocks?: unknown) =>
    invoke<Page>("page_create", { folderId, title, blocks }),
  pageRename: (id: number, title: string) => invoke<Page>("page_rename", { id, title }),
  pageMove: (id: number, folderId: number | null) =>
    invoke<Page>("page_move", { id, folderId }),
  pageDelete: (id: number) => invoke<void>("page_delete", { id }),
  pageLoad: (id: number) =>
    invoke<{ page: Page; blocks: unknown[]; markdown: string }>("page_load", { id }),
  pageSave: (id: number, blocks: unknown) => invoke<Page>("page_save", { id, blocks }),
  pageExportMd: (id: number) => invoke<string>("page_export_md", { id }),
  searchQuery: (text: string, limit?: number) => invoke<Hit[]>("search_query", { text, limit }),
  searchReindex: () => invoke<void>("search_reindex"),
  settingsGet: () => invoke<Config>("settings_get"),
  settingsSet: (config: Config) => invoke<void>("settings_set", { config }),
  aiSettingsGet: () => invoke<AiSettings>("ai_settings_get"),
  aiSettingsSet: (ai: AiSettings) => invoke<void>("ai_settings_set", { ai }),
  aiChat: (streamId: string, messages: Msg[]) =>
    invoke<string>("ai_chat", { streamId, messages }),
  aiTask: (task: string, pageId: number) => invoke<string>("ai_task", { task, pageId }),
};