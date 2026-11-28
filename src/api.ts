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
  /** 内容修订号：每次保存 +1，用于 MCP / GUI 的写冲突检测 */
  rev: number;
}
export interface PageComment {
  id: number;
  author: string;
  content: string;
  resolved: boolean;
  created: number;
}
export interface NodeRef {
  kind: "page" | "database";
  id: number;
  title: string;
  subtitle: string | null;
}
export interface Hit {
  id: number;
  /** page | ext */
  kind: string;
  title: string;
  snippet: string;
}
/** 一个模型服务配置（可以有多条，AI 面板里随时切换） */
export interface AiProvider {
  id: string;
  name: string;
  /** "openai" = OpenAI 兼容（含 DeepSeek）| "ollama" = 本地 Ollama */
  kind: "openai" | "ollama" | string;
  base_url: string;
  api_key: string;
  model: string;
}
export interface AiSettings {
  providers: AiProvider[];
  /** 默认使用的 provider id */
  active: string;
}
export interface McpSettings {
  enabled: boolean;
  policy: "read" | "rw" | "all" | string;
  tools: Record<string, boolean>;
}
export interface Config {
  workspace: string | null;
  ai: AiSettings;
  mcp: McpSettings;
  /** 外部文件策略（老配置没有这一段，后端有默认值） */
  ext?: ExtSettings;
}
export interface ExtSettings {
  allow_write: boolean;
  backup: boolean;
  backup_keep: number;
  max_text_mb: number;
  restore_tabs: boolean;
}

/** 一个"接入"的外部文件：路径即身份，内容始终待在原路径 */
export interface ExtFile {
  id: number;
  /** 规范化绝对路径（`/` 分隔） */
  path: string;
  name: string;
  fmt: string;
  /** text | md | table | pdf | image | audio | video | office | unknown */
  kind: string;
  bytes: number;
  hash: string | null;
  mtime: number;
  enc: string | null;
  eol: "lf" | "crlf" | null;
  writable: boolean;
  pinned: boolean;
  missing: boolean;
  opened_at: number;
  /** 第二种显示方式：md 渲染 / table 表格 / code 只读高亮 / 空 */
  preview: "" | "md" | "table" | "code";
}

export interface ExtSkip {
  path: string;
  reason: string;
}

export interface ExtAdopt {
  files: ExtFile[];
  /** 拖进来的文件夹（= 新接入的外部文件夹） */
  folders: ExtFolder[];
  skipped: ExtSkip[];
}

export interface ExtText {
  id: number;
  /** 已统一成 `\n`，写回时按 eol 还原 */
  text: string;
  enc: string;
  eol: string;
  bytes: number;
  hash: string;
  mtime: number;
}

export interface ExtWriteOut {
  file: ExtFile;
  backup: string | null;
}

/** 页签恢复用（kind: page | db | ext） */
export interface OpenTab {
  kind: "page" | "db" | "ext";
  ref_id: number;
  ord: number;
  active: boolean;
}

/** Office 只读近似预览（内核解析 ZIP+XML，不保证版式） */
export type DocBlock =
  | { type: "heading"; level: number; text: string }
  | { type: "paragraph"; text: string }
  | { type: "table"; rows: string[][] };

export interface OfficeSheet {
  name: string;
  rows: string[][];
}

export interface OfficePreview {
  /** docx | xlsx | pptx */
  kind: string;
  blocks: DocBlock[];
  sheets: OfficeSheet[];
  slides: string[][];
  truncated: boolean;
}

export interface AssetsInfo {
  base: string;
  token: string;
}

/** 拖入时的探测结果（只 stat，不接入） */
export interface DropProbe {
  files: number;
  folders: number;
  sample: string;
  sample_is_dir: boolean;
  sample_kind: string;
}

/** 工作区里散落的非页面文件（只是清单，点一下才接入） */
export interface WsFile {  path: string;
  rel: string;
  name: string;
  kind: string;
  bytes: number;
  mtime: number;
}

/** 接入的文件夹（轻量 vault） */
export interface ExtFolder {
  id: number;
  path: string;
  name: string;
  added_at: number;
  missing: boolean;
}

export interface VaultDir {
  path: string;
  name: string;
}

export interface VaultChildren {
  dirs: VaultDir[];
  files: WsFile[];
  truncated: boolean;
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
  /** 所在文件夹（与页面树共用 folder）；null = 工作区根目录 */
  folder_id: number | null;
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

/** 更新包下载进度：桌面版走 Tauri 事件，浏览器调试模式走 bridge SSE。 */
export type UpdateProgress = {
  phase: "downloading" | string;
  downloaded: number;
  total: number;
  percent: number;
};

export function onUpdateProgress(handler: (p: UpdateProgress) => void): () => void {
  if (inTauri) {
    const p = listen<UpdateProgress>("update-progress", (e) => handler(e.payload));
    return () => {
      p.then((off) => off()).catch(() => {});
    };
  }
  const es = new EventSource(`${BRIDGE}/events`);
  es.onmessage = (m) => {
    const j = JSON.parse(m.data) as { event: string; payload: UpdateProgress | null };
    if (j.event === "update-progress" && j.payload) handler(j.payload);
  };
  return () => es.close();
}

/** 一次更新检查的结果（签名清单校验通过后才有） */
export interface UpdateInfo {
  current: string;
  latest: string;
  available: boolean;
  notes: string;
  endpoint: string;
  size: number;
}

/** 一个已经下载并通过签名/哈希校验的更新包（暂存在 %LOCALAPPDATA%\xin\updates\<version>） */
export interface StagedUpdate {
  version: string;
  dir: string;
  files: string[];
  size: number;
}

/** 一个 MCP 副本的版本自证结果（marker 优先，缺失才跑 --version 探测） */
export interface McpBinaryVersion {
  path: string;
  version: string | null;
  source: "marker" | "probe" | "missing" | "unknown";
  error?: string;
  pid?: number;
}

/** 设置 → 关于 的 MCP 诊断：暂存副本 / 安装目录 sidecar / 正在运行的进程 */
export interface McpStatus {
  app: { version: string; build: string };
  staged: McpBinaryVersion;
  installed: McpBinaryVersion;
  running: McpBinaryVersion[];
  note: string;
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
  /** 轻量 rev 探针：编辑器用来发现 MCP/另一窗口的外部写入 */
  pageRev: (id: number) => call<{ id: number; rev: number; mtime: number }>("page_rev", { id }),
  pageSave: (id: number, blocks: unknown, expectedRev?: number | null) =>
    call<Page>("page_save", { id, blocks, expectedRev }),
  pageExportMd: (id: number) => call<string>("page_export_md", { id }),
  searchQuery: (text: string, limit?: number, folderIds?: number[]) =>
    call<Hit[]>("search_query", { text, limit, folderIds }),
  /** 清空外部文件搜索文本缓存（页面搜索直接读文件，不需要索引） */
  extTextRebuild: () => call<number>("ext_text_rebuild"),
  settingsGet: () => call<Config>("settings_get"),
  settingsSet: (config: Config) => call<void>("settings_set", { config }),
  /** 本机路径（给「一键复制 MCP 配置」用；mcp_exe 是独立 xin-mcp，不是 GUI exe） */
  appPaths: () =>
    call<{
      exe: string;
      mcp_exe: string;
      mcp_args: string[];
      mcp_staged: boolean;
      mcp_legacy: boolean;
      mcp_note: string;
      mcp_version: string;
      build: string;
      version: string;
      home: string;
      appdata: string;
    }>("app_paths"),
  /** 只读诊断：MCP 暂存/安装/运行中版本（设置 → 关于 使用） */
  mcpStatus: () => call<McpStatus>("mcp_status"),

  // auto update (signed manifest; disabled when endpoint/pubkey are not configured)
  updateCheck: () => call<UpdateInfo>("update_check"),
  /** 第一步：下载 + 校验 + 解压到暂存目录，应用不退出 */
  updateDownload: () => call<StagedUpdate>("update_download"),
  /** 第二步：安装已下载的版本（应用退出，由更新助手替换并重启）；不传版本则先下载 */
  updateInstall: (version?: string) =>
    call<{ started?: boolean; version?: string; dir?: string; size?: number }>(
      "update_install",
      version ? { version } : undefined
    ),
  updateLastResult: () =>
    call<{ ok: boolean; version: string; error: string | null; time: string } | null>(
      "update_last_result"
    ),
  updateMarkHealthy: () => call<boolean>("update_mark_healthy"),
  aiSettingsGet: () => call<AiSettings>("ai_settings_get"),
  aiSettingsSet: (ai: AiSettings) => call<void>("ai_settings_set", { ai }),
  aiChat: (streamId: string, messages: Msg[], providerId?: string, model?: string) =>
    call<string>("ai_chat", { streamId, messages, providerId, model }),
  aiTask: (task: string, pageId: number, providerId?: string, model?: string) =>
    call<string>("ai_task", { task, pageId, providerId, model }),
  aiCancel: (streamId: string) => call<void>("ai_cancel", { streamId }),
  aiModels: (providerId?: string) => call<string[]>("ai_models", { providerId }),
  /** 用还没保存的表单配置试拉模型列表（顺带验证 key / 地址） */
  aiModelsProbe: (provider: AiProvider) => call<string[]>("ai_models_probe", { provider }),

  // database domain (P2)
  dbList: () => call<Database[]>("db_list"),
  dbCreate: (name: string, folderId?: number | null) =>
    call<Database>("db_create", { name, folderId }),
  dbRename: (id: number, name: string) => call<Database>("db_rename", { id, name }),
  dbDelete: (id: number) => call<void>("db_delete", { id }),
  dbLoad: (id: number) => call<{ database: Database; rows: DbRow[] }>("db_load", { id }),
  /** 导出整库为 CSV/JSON（原生选文件夹）；返回写入的路径与行数 */
  dbExport: (id: number, format: "csv" | "json") =>
    call<{ path: string; rows: number; fields: number }>("db_export", { id, format }),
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

  // favorites / page meta (P2.5)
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
  // ---------- 外部文件（原地打开/编辑/记住） ----------
  extAdopt: (paths: string[]) => call<ExtAdopt>("ext_adopt", { paths }),
  extList: () => call<ExtFile[]>("ext_list"),
  extMeta: (id: number) => call<ExtFile>("ext_meta", { id }),
  extRead: (id: number) => call<ExtText>("ext_read", { id }),
  extWrite: (
    id: number,
    text: string,
    enc: string | null,
    eol: string | null,
    expectMtime: number,
    expectHash: string | null,
  ) =>
    call<ExtWriteOut>("ext_write", { id, text, enc, eol, expectMtime, expectHash }),
  extForget: (id: number) => call<void>("ext_forget", { id }),
  extRelocate: (id: number, path: string) => call<ExtFile>("ext_relocate", { id, path }),
  extPin: (id: number, pinned: boolean) => call<ExtFile>("ext_pin", { id, pinned }),
  extReveal: (id: number) => call<void>("ext_reveal", { id }),
  extOpenDefault: (id: number) => call<void>("ext_open_default", { id }),
  extOpenDialog: () => call<string[]>("ext_open_dialog", {}),
  /** Markdown → 安全 HTML（Rust 侧过滤原始 HTML 与危险链接） */
  mdToHtml: (md: string) => call<string>("md_to_html", { md }),
  /** CSV/TSV → 行×列（Rust 侧解析，带行列上限） */
  csvParse: (text: string) => call<string[][]>("csv_parse", { text }),
  /** 源码 → 只读高亮 HTML（已全量转义） */
  extHighlight: (text: string, fmt: string) => call<string>("ext_highlight", { text, fmt }),
  /** Office 只读近似预览（docx/xlsx/pptx） */
  extOfficePreview: (id: number) => call<OfficePreview>("ext_office_preview", { id }),
  assetsInfo: () => call<AssetsInfo | null>("assets_info", {}),
  tabsSave: (tabs: OpenTab[]) => call<void>("tabs_save", { tabs }),
  tabsList: () => call<OpenTab[]>("tabs_list"),
  /** 工作区里散落的非页面文件（pages/ 下除 .md/.json 之外） */
  wsFiles: (limit?: number) => call<WsFile[]>("ws_files", { limit }),
  /** 事件层：since 之后变化的路径（"" 表示可能漏事件，需要全量校准） */
  fsRecent: (since: number) => call<string[]>("fs_recent", { since, max: 128 }),
  /** 拖入时探一下：几个文件、几个文件夹（只读） */
  dropProbe: (paths: string[]) => call<DropProbe>("drop_probe", { paths }),
  // ---------- 接入的文件夹（轻量 vault） ----------
  vaultPick: () => call<string | null>("vault_pick", {}),
  vaultAdd: (path: string) => call<ExtFolder>("vault_add", { path }),
  vaultList: () => call<ExtFolder[]>("vault_list"),
  vaultRemove: (id: number) => call<void>("vault_remove", { id }),
  vaultChildren: (path: string, limit?: number) =>
    call<VaultChildren>("vault_children", { path, limit }),
  /** 删除已接入文件夹里的东西（文件/子目录，移到回收站） */
  vaultDelete: (path: string) => call<void>("vault_delete", { path }),
  /** 删除外部文件本身（移到回收站）并移除记录 */
  extDelete: (id: number) => call<void>("ext_delete", { id }),
  /** 删除工作区里散落的文件（移到回收站） */
  wsDelete: (path: string) => call<void>("ws_delete", { path }),
  dbSetFavorite: (id: number, favorite: boolean) =>
    call<void>("db_set_favorite", { id, favorite }),
  favoritesList: () => call<NodeRef[]>("favorites_list"),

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