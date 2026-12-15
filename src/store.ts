import { create } from "zustand";
import { api } from "./api";
import type {
  AssetsInfo,
  Config,
  Database,
  ExtFile,
  ExtFolder,
  Folder,
  Msg,
  NodeRef,
  Page,
  VaultChildren,
  WsFile,
} from "./api";

export type View = "editor" | "settings";

/**
 * 打开的文档（一个页签），多个页面/数据库/外部文件可以同时开着。
 * `ext` 是"接进来的外部文件"（`ext_file` 表里的一条），文件仍在原路径。
 */
export type Tab = { kind: "page" | "db" | "ext" | "ai"; id: number };

export const tabKey = (t: Tab) => t.kind + ":" + t.id;

/** 页面/数据库/外部文件被移走后，对应页签要一起收起；AI 页签始终保留 */
export const keepTabs = (tabs: Tab[], pages: Page[], dbs: Database[], extFiles: ExtFile[] = []) =>
  tabs.filter((t) =>
    t.kind === "ai"
      ? true
      : t.kind === "page"
        ? pages.some((p) => p.id === t.id)
        : t.kind === "db"
          ? dbs.some((d) => d.id === t.id)
          : extFiles.some((f) => f.id === t.id),
  );

interface AppState {
  ws: string | null;
  wsDefault: string;
  /** 首次启动还没选工作区：显示选目录界面 */
  wsSetup: boolean;
  wsMissing: string | null;
  folders: Folder[];
  pages: Page[];
  dbs: Database[];
  favorites: NodeRef[];
  /** 接入过的外部文件（不复制，只记门牌） */
  extFiles: ExtFile[];
  /** 工作区里散落的非页面文件（只在侧栏列出来，点一下才接入） */
  wsFiles: WsFile[];
  /** 接入的文件夹（轻量 vault）+ 按需加载的树缓存 */
  vaults: ExtFolder[];
  vaultChildren: Record<string, VaultChildren>;
  vaultOpen: Record<string, boolean>;
  /** 外部文件是否有未保存的修改（页签上打点） */
  extDirty: Record<number, boolean>;
  setExtDirty: (id: number, dirty: boolean) => void;
  /** 页面是否有未保存的修改（自动保存前的 800ms / 冲突时） */
  dirtyTabs: Record<string, boolean>;
  setDirty: (key: string, dirty: boolean) => void;
  /** 本地资源服务地址（图片/视频/PDF 预览）；bridge 模式同样可用 */
  assets: AssetsInfo | null;
  /** 打开中的文档页签，顺序即显示顺序 */
  tabs: Tab[];
  sel: number | null;
  selDb: number | null;
  selExt: number | null;
  selViewId: number | null;
  expanded: Record<number, boolean>;
  view: View;
  /** 打开设置页时定位的分区（例如「关于」）；关闭设置后清空 */
  settingsSec: string | null;
  /** 搜索弹窗是否打开（Ctrl+P / Ctrl+F / 菜单里的搜索） */
  searchOpen: boolean;
  chat: Msg[];
  streaming: boolean;
  config: Config | null;
  saveState: "idle" | "saving" | "saved";
  /** Opened from search: scroll to / flash this term once the page is rendered. */
  highlight: { pageId: number; term: string } | null;
  /** 从搜索打开外部文本文件：定位行号并选中关键字。 */
  extHighlight: { fileId: number; term: string; line?: number | null; nonce: number } | null;
  set: (p: Partial<AppState>) => void;
  toggle: (id: number) => void;
}

export const useApp = create<AppState>((set) => ({
  ws: null,
  wsDefault: "",
  wsSetup: false,
  wsMissing: null,
  folders: [],
  pages: [],
  dbs: [],
  favorites: [],
  extFiles: [],
  wsFiles: [],
  vaults: [],
  vaultChildren: {},
  vaultOpen: {},
  extDirty: {},
  setExtDirty: (id, dirty) => set((s) => ({ extDirty: { ...s.extDirty, [id]: dirty } })),
  dirtyTabs: {},
  setDirty: (key, dirty) =>
    set((s) => {
      const next = { ...s.dirtyTabs };
      if (dirty) next[key] = true;
      else delete next[key];
      return { dirtyTabs: next };
    }),
  assets: null,
  tabs: [],
  sel: null,
  selDb: null,
  selExt: null,
  selViewId: null,
  expanded: {},
  view: "editor",
  settingsSec: null,
  searchOpen: false,
  chat: [],
  streaming: false,
  config: null,
  saveState: "idle",
  highlight: null,
  extHighlight: null,
  set: (p) => set(p),
  toggle: (id) =>
    set((s) => ({ expanded: { ...s.expanded, [id]: !s.expanded[id] } })),
}));

/** 页面改名后立刻同步侧栏、收藏与页签标题（不用等下一轮轮询）。 */
export const replacePage = (page: Page) => {
  useApp.setState((s) => ({
    pages: s.pages.map((p) => (p.id === page.id ? page : p)),
    favorites: s.favorites.map((f) =>
      f.kind === "page" && f.id === page.id ? { ...f, title: page.title } : f,
    ),
  }));
};

/**
 * 打开一个已接入的外部文件（补页签 + 切选中）。
 * 侧栏、页签条、拖入都走这里，保证状态一致。
 */
/**
 * 打开 AI 页签（单例）：已有就只切过去，没有就追加到页签末尾。
 * AI 是工作区级会话，不绑定当前页面，所以清空 sel/selDb/selExt。
 */
export const openAiTab = () => {
  const s = useApp.getState();
  const tabs = s.tabs.some((t) => t.kind === "ai") ? s.tabs : [...s.tabs, { kind: "ai" as const, id: 0 }];
  useApp.setState({ view: "editor", sel: null, selDb: null, selExt: null, tabs });
};

export const openExtTab = (id: number) => {
  const s = useApp.getState();
  const exists = s.tabs.some((t) => t.kind === "ext" && t.id === id);
  useApp.setState({
    view: "editor",
    sel: null,
    selDb: null,
    selExt: id,
    tabs: exists ? s.tabs : [...s.tabs, { kind: "ext" as const, id }],
  });
};

/** 本地资源 URL：`<base>/ext/<id>?t=<token>&v=<mtime>`（v 用来破缓存） */
export const extAssetUrl = (id: number, mtime?: number) => {
  const a = useApp.getState().assets;
  if (!a) return "";
  return `${a.base}/ext/${id}?t=${encodeURIComponent(a.token)}${mtime ? `&v=${mtime}` : ""}`;
};

// ---------- 接入的文件夹（轻量 vault）：按需加载的树 ----------

export const loadVaults = async () => {
  const vaults = await api.vaultList().catch(() => [] as ExtFolder[]);
  useApp.setState({ vaults });
};

/** 展开/收起一个目录；展开时按需拉一次子项 */
export const toggleVaultDir = async (path: string) => {
  const s = useApp.getState();
  const open = !s.vaultOpen[path];
  useApp.setState({ vaultOpen: { ...s.vaultOpen, [path]: open } });
  if (!open || s.vaultChildren[path]) return;
  try {
    const kids = await api.vaultChildren(path);
    useApp.setState((cur) => ({ vaultChildren: { ...cur.vaultChildren, [path]: kids } }));
  } catch {
    /* 目录被删/移走：留空即可 */
  }
};

/** 强制重新拉一次目录内容（右键「刷新」） */
export const reloadVaultDir = async (path: string) => {
  try {
    const kids = await api.vaultChildren(path);
    useApp.setState((cur) => ({
      vaultChildren: { ...cur.vaultChildren, [path]: kids },
      vaultOpen: { ...cur.vaultOpen, [path]: true },
    }));
  } catch {
    /* ignore */
  }
};

export const addVaultByPath = async (path: string) => {
  await api.vaultAdd(path);
  await loadVaults();
};

export const removeVault = async (id: number, path: string) => {
  await api.vaultRemove(id);
  const s = useApp.getState();
  const children = { ...s.vaultChildren };
  for (const key of Object.keys(children)) {
    if (key === path || key.startsWith(path + "/")) delete children[key];
  }
  useApp.setState({ vaultChildren: children });
  await loadVaults();
};

// Dev-only handle so the CDP test route can inspect state (stripped from prod builds).
if (import.meta.env.DEV && typeof window !== "undefined") {
  (window as unknown as { __xin?: typeof useApp }).__xin = useApp;
}
