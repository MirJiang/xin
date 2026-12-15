import { useCallback, useEffect, useState } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { installWindowDragZones } from "./windowDrag";
import {
  Copy,
  FilePlus2,
  FolderOpen,
  Pencil,
  Search,
  Settings,
  Star,
  Table2,
  Trash2,
  Layers,
  X,
} from "lucide-react";
import { api } from "./api";
import type { Database, Page } from "./api";
import { copyText as copyString } from "./clipboard";
import { keepTabs, openAiTab, openExtTab, replacePage, tabKey, useApp, type Tab } from "./store";
import { createUntitledPage, forgetAutoNamed } from "./newPage";
import { inTauriEnv } from "./attach";
import Sidebar from "./components/Sidebar";
import TopBar from "./components/TopBar";
import TabStrip from "./components/TabStrip";
import EditorPane from "./components/EditorPane";
import FilePane from "./components/FilePane";
import SearchDialog from "./components/SearchDialog";
import AiPanel from "./components/AiPanel";
import SettingsPage from "./components/SettingsPage";
import DbPane from "./components/DbPane";
import DueBanner from "./components/DueBanner";
import { ConfirmHost, alertDialog, confirmDialog, promptDialog } from "./confirm";
import WorkspaceSetup from "./components/WorkspaceSetup";
import UpdateDialog from "./components/UpdateDialog";
import { startUpdateWatcher } from "./update";
import {
  ContextMenuHost,
  ctxSep,
  isEditableTarget,
  openContextMenu,
  type CtxEntry,
} from "./contextmenu";
import "@blocknote/mantine/style.css";
import "@blocknote/core/fonts/inter.css";

const qc = new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 5000 } } });

/** 无边框窗口的调整大小热区（8 个方向） */
type ResizeDir =
  | "East"
  | "North"
  | "NorthEast"
  | "NorthWest"
  | "South"
  | "SouthEast"
  | "SouthWest"
  | "West";

// 顶边不做缩放（那一圈要用来拖动窗口）；顶部两个角仍可缩放
const RESIZE_GRIPS: { dir: ResizeDir; cls: string }[] = [
  { dir: "South", cls: "rz-s" },
  { dir: "West", cls: "rz-w" },
  { dir: "East", cls: "rz-e" },
  { dir: "NorthWest", cls: "rz-nw" },
  { dir: "NorthEast", cls: "rz-ne" },
  { dir: "SouthWest", cls: "rz-sw" },
  { dir: "SouthEast", cls: "rz-se" },
];

function Shell() {
  const { sel, selDb, selExt, selViewId, view, searchOpen, tabs, pages, dbs, extFiles, extDirty, dirtyTabs, wsSetup, set } =
    useApp();
  // 拖动中：位置跟着光标走，图标按"文件 / 文件夹"切换（不再铺全屏遮罩）
  const [drag, setDrag] = useState<
    | (Partial<Awaited<ReturnType<typeof api.dropProbe>>> & {
        n: number;
        x: number;
        y: number;
      })
    | null
  >(null);

  // 无边框窗口：顶边一圈、侧栏顶部等 `data-win-drag` 区域统一接管拖动与双击最大化
  useEffect(() => installWindowDragZones(), []);

  const refresh = useCallback(async () => {
    const [folders, pages, dbs, favorites, config, wsFiles, vaults] = await Promise.all([
      api.folderList(),
      api.pageList(),
      api.dbList(),
      api.favoritesList(),
      api.settingsGet(),
      api.wsFiles(200).catch(() => [] as Awaited<ReturnType<typeof api.wsFiles>>),
      api.vaultList().catch(() => [] as Awaited<ReturnType<typeof api.vaultList>>),
    ]);
    // 页面/数据库/外部文件被删掉后，对应页签一起收起
    const s = useApp.getState();
    const tabs = keepTabs(s.tabs, pages, dbs, s.extFiles);
    set({ folders, pages, dbs, favorites, config, tabs, wsFiles, vaults });
    return pages;
  }, [set]);

  /**
   * 轻量刷新（没有真正的文件监听，用轮询兜底）：
   * 外部文件列表 / 工作区文件 / 接入的文件夹 / 展开着的目录树。
   * 窗口不可见时跳过；只有内容真的变了才 set，避免每 5 秒把界面刷一遍。
   */
  useEffect(() => {
    const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
    let busy = false;
    const tick = async () => {
      if (busy || typeof document === "undefined" || document.hidden) return;
      busy = true;
      try {
        const s = useApp.getState();
        const [extFiles, wsFiles, vaults, pages, folders, dbs] = await Promise.all([
          api.extList().catch(() => null),
          api.wsFiles(200).catch(() => null),
          api.vaultList().catch(() => null),
          api.pageList().catch(() => null),
          api.folderList().catch(() => null),
          api.dbList().catch(() => null),
        ]);
        const patch: Record<string, unknown> = {};
        if (extFiles && !same(extFiles, s.extFiles)) patch.extFiles = extFiles;
        if (wsFiles && !same(wsFiles, s.wsFiles)) patch.wsFiles = wsFiles;
        if (vaults && !same(vaults, s.vaults)) patch.vaults = vaults;
        if (pages && !same(pages, s.pages)) patch.pages = pages;
        if (folders && !same(folders, s.folders)) patch.folders = folders;
        if (dbs && !same(dbs, s.dbs)) patch.dbs = dbs;
        if (Object.keys(patch).length) set(patch);
        // 展开发文件夹：只刷展开了且有缓存的那几个（最多 8 个，避免目录多时打满磁盘）
        const openDirs = Object.keys(s.vaultOpen)
          .filter((p) => s.vaultOpen[p] && s.vaultChildren[p])
          .slice(0, 8);
        for (const dir of openDirs) {
          const kids = await api.vaultChildren(dir).catch(() => null);
          const cur = useApp.getState().vaultChildren[dir];
          if (kids && !same(kids, cur)) {
            useApp.setState((st) => ({ vaultChildren: { ...st.vaultChildren, [dir]: kids } }));
          }
        }
      } finally {
        busy = false;
      }
    };
    const timer = window.setInterval(tick, 5000);
    const onVisible = () => {
      if (!document.hidden) void tick();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [set]);

  /**
   * 事件层：内核用 notify + notify-debouncer-full 监听工作区 pages 与已接入文件夹，
   * 这里每 800ms 取一次"变化的路径"，攒 300ms 再刷新（等价于 chokidar 的 awaitWriteFinish）。
   * 5 秒的全量轮询保留，专门兜漏事件/网络盘这种不支持原生事件的情况。
   */
  useEffect(() => {
    let since = Date.now();
    let pending = 0;
    const timer = window.setInterval(async () => {
      if (document.hidden) return;
      try {
        const paths = await api.fsRecent(since);
        since = Date.now();
        if (!paths.length) return;
        // 空串 = 缓冲区溢出之类，直接全量
        window.clearTimeout(pending);
        pending = window.setTimeout(() => void refresh(), 300);
      } catch {
        /* 事件层不可用就靠轮询 */
      }
    }, 800);
    return () => {
      window.clearInterval(timer);
      window.clearTimeout(pending);
    };
  }, [refresh]);

  /** 恢复上次的页签（页面 / 数据库 / 外部文件 / AI）；没有可恢复的就返回 false */
  const restoreTabs = useCallback(async () => {
    const saved = await api.tabsList().catch(() => []);
    const s = useApp.getState();
    if (!saved.length || s.config?.ext?.restore_tabs === false) return false;
    const tabs: Tab[] = [];
    for (const t of saved) {
      const ok =
        t.kind === "ai"
          ? true
          : t.kind === "page"
            ? s.pages.some((p) => p.id === t.ref_id)
            : t.kind === "db"
              ? s.dbs.some((d) => d.id === t.ref_id)
              : s.extFiles.some((f) => f.id === t.ref_id);
      if (!ok) continue;
      if (!tabs.some((x) => tabKey(x) === `${t.kind}:${t.ref_id}`)) {
        tabs.push({ kind: t.kind as Tab["kind"], id: t.ref_id });
      }
    }
    if (!tabs.length) return false;
    const activeSaved = saved.find((t) => t.active);
    const act =
      (activeSaved && tabs.find((x) => x.kind === activeSaved.kind && x.id === activeSaved.ref_id)) ||
      tabs[0];
    set({
      tabs,
      sel: act.kind === "page" ? act.id : null,
      selDb: act.kind === "db" ? act.id : null,
      selExt: act.kind === "ext" ? act.id : null,
      view: "editor",
    });
    return true;
  }, [set]);

  /** 工作区就绪之后的引导（首次选目录、切换工作区都会走这里） */
  const bootRest = useCallback(async () => {
    const pages = await refresh();
    // 已接入的外部文件 + 本地资源服务（图片/视频/PDF 预览要用）
    const [extFiles, assets] = await Promise.all([
      api.extList().catch(() => [] as Awaited<ReturnType<typeof api.extList>>),
      api.assetsInfo().catch(() => null),
    ]);
    set({ extFiles, assets });
    // 上次的页签优先；没有历史才回落到第一个页面
    const restored = await restoreTabs();
    if (!restored) {
      const s = useApp.getState();
      if (s.sel == null && s.selExt == null && pages.length > 0) {
        set({ sel: pages[0].id, tabs: [{ kind: "page", id: pages[0].id }] });
      }
    }
    set({ ws: (await api.workspaceGet()).path, wsSetup: false });
    // 首次启动/还没有 agent 时后台扫一遍本机（不阻塞界面）
    const cur = useApp.getState().config;
    if (cur && (cur.agents?.items?.length ?? 0) === 0) {
      void api
        .agentDiscover()
        .then((agents) => {
          const c2 = useApp.getState().config;
          if (c2) set({ config: { ...c2, agents } });
        })
        .catch(() => {});
    }
  }, [refresh, restoreTabs, set]);

  const boot = useCallback(async () => {
    const w = await api.workspaceGet();
    set({ wsDefault: w.default, wsMissing: w.missing ?? null });
    if (w.missing) {
      const config = await api.settingsGet();
      set({
        view: "settings",
        config,
        ws: null,
        folders: [],
        pages: [],
        dbs: [],
        favorites: [],
        extFiles: [],
        sel: null,
        selDb: null,
        selExt: null,
      });
      return;
    }
    // 第一次打开：**先让用户选工作区目录**，不要悄悄用默认目录建一个
    if (!w.path) {
      set({ wsSetup: true });
      return;
    }
    await bootRest();
  }, [bootRest, set]);

  useEffect(() => {
    boot()
      .then(() => {
        // If this launch is a post-update boot, tell the helper the new version is healthy.
        void api.updateMarkHealthy().catch(() => {});
      })
      .catch(() => {});
  }, [boot]);

  // Background update check: silent. When a newer version exists the sidebar shows an
  // update button (bottom-left); installing still requires the user to click in the
  // dialog. No update → no button at all. 启动后检查一次 + 每 30 分钟自动再查 +
  // 窗口获得焦点时补查，这样发版后不用手动点「检查更新」也能发现。
  useEffect(() => startUpdateWatcher(), []);

  // Pick up pages/databases created by MCP (or another window) without a manual reload.
  // Skip Settings so a background refresh cannot overwrite an unsaved settings form.
  useEffect(() => {
    const timer = window.setInterval(() => {
      const s = useApp.getState();
      if (document.visibilityState === "visible" && s.ws && s.view !== "settings" && !s.wsMissing) {
        void refresh().catch(() => {});
      }
    }, 5000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  /** 搜索弹窗：侧栏、右键菜单、Ctrl+P / Ctrl+F 都打开它 */
  const openSearch = useCallback(() => set({ searchOpen: true }), [set]);

  // Ctrl+P（命令面板）和 Ctrl+F（内容页查找）都打开搜索弹窗
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const key = e.key.toLowerCase();
      if (key !== "p" && key !== "f") return;
      // 文本/日志编辑器自己处理 Ctrl+F，避免两层搜索面板同时弹出。
      if (key === "f" && e.target instanceof Element && e.target.closest(".cm-content, .big-scroll")) return;
      e.preventDefault();
      set({ searchOpen: true });
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [set]);

  /** 打开文档时顺手补一个页签（已开着就只切换） */
  const addTab = useCallback(
    (t: Tab) => {
      const s = useApp.getState();
      if (s.tabs.some((x) => tabKey(x) === tabKey(t))) return;
      set({ tabs: [...s.tabs, t] });
    },
    [set],
  );

  const openPage = useCallback(
    async (id: number, highlight?: string) => {
      addTab({ kind: "page", id });
      set({
        sel: id,
        selDb: null,
        selExt: null,
        view: "editor",
        highlight: highlight ? { pageId: id, term: highlight } : null,
      });
      // 从别的页签切回来时丢掉旧缓存，避免 EditorPane 用旧 blocks 定格（tab 切换会卸载编辑器）
      qc.removeQueries({ queryKey: ["page", id] });
    },
    [addTab, set],
  );

  const openDb = useCallback(
    (id: number) => {
      addTab({ kind: "db", id });
      const db = useApp.getState().dbs.find((d) => d.id === id);
      set({ sel: null, selDb: id, selExt: null, selViewId: db?.views[0]?.id ?? null, view: "editor" });
    },
    [addTab, set],
  );

  /** 拖入 / 文件对话框选中的路径 → 接入并打开（文件留在原位置） */
  const adoptPaths = useCallback(
    async (paths: string[]) => {
      if (!paths.length) return;
      try {
        const r = await api.extAdopt(paths);
        set({ extFiles: await api.extList().catch(() => useApp.getState().extFiles) });
        // 文件夹直接接成「外部文件夹」，不弹窗、不追问
        if (r.folders.length) {
          const fresh = await api.vaultList().catch(() => null);
          if (fresh) set({ vaults: fresh });
        }
        for (const f of r.files) addTab({ kind: "ext", id: f.id });
        if (r.files.length) openExtTab(r.files[0].id);
        // 拖进来的东西"有问题"时不打断：只在控制台留痕，界面上靠缺失/空状态提示
        if (r.skipped.length) {
          console.warn("[xin] 部分项目没有接入：", r.skipped);
        }
      } catch (e) {
        await alertDialog(`打开外部文件失败：${String(e)}`);
      }
    },
    [addTab, set],
  );

  /** 「打开…」按钮：原生对话框；拿不到（bridge 模式/平台不支持）就退回手输路径 */
  const pickExternal = useCallback(async () => {
    let paths: string[] = [];
    try {
      paths = await api.extOpenDialog();
    } catch {
      const p = await promptDialog("粘贴文件的完整路径（也可以直接把文件拖进窗口）", "");
      if (!p) return;
      paths = [p.trim()];
    }
    if (!paths.length) return;
    await adoptPaths(paths);
  }, [adoptPaths]);

  /** 关闭一组页签：有 AI 页签或未保存内容时先确认；关掉当前页签就切到相邻一个 */
  const closeTabs = useCallback(
    async (targets: Tab[]) => {
      if (!targets.length) return;
      const s = useApp.getState();
      const hasAi = targets.some((t) => t.kind === "ai");
      const dirtyExt = targets.filter((t) => t.kind === "ext" && s.extDirty[t.id]);
      const dirtyPage = targets.filter((t) => t.kind === "page" && s.dirtyTabs[tabKey(t)]);
      if (hasAi || dirtyExt.length || dirtyPage.length) {
        const parts: string[] = [];
        if (hasAi) parts.push("AI 页签");
        if (dirtyExt.length) parts.push(`${dirtyExt.length} 个未保存的外部文件`);
        if (dirtyPage.length) parts.push(`${dirtyPage.length} 个未保存的页面`);
        const loss = dirtyExt.length || dirtyPage.length ? "，未保存的修改会丢失" : "";
        if (
          !(await confirmDialog(
            `关闭 ${targets.length} 个页签？其中包含：${parts.join("、")}${loss}。`,
          ))
        ) {
          return;
        }
      }
      const drop = new Set(targets.map((t) => tabKey(t)));
      const before = s.tabs;
      const activeKey =
        s.selExt != null
          ? `ext:${s.selExt}`
          : s.selDb != null
            ? `db:${s.selDb}`
            : s.sel != null
              ? `page:${s.sel}`
              : before.some((t) => t.kind === "ai")
                ? "ai:0"
                : "";
      const activeClosed = drop.has(activeKey);
      const idx = before.findIndex((t) => tabKey(t) === activeKey);
      const tabs = before.filter((t) => !drop.has(tabKey(t)));
      set({ tabs });
      if (!activeClosed) return;
      // 优先右邻，其次左邻
      const right = before.slice(idx + 1).find((t) => !drop.has(tabKey(t)));
      const left = [...before.slice(0, idx)].reverse().find((t) => !drop.has(tabKey(t)));
      const next = right ?? left;
      if (!next) {
        set({ sel: null, selDb: null, selExt: null });
        return;
      }
      if (next.kind === "page") void openPage(next.id);
      else if (next.kind === "db") openDb(next.id);
      else if (next.kind === "ai") openAiTab();
      else openExtTab(next.id);
    },
    [openDb, openPage, set],
  );

  const closeTab = useCallback((t: Tab) => void closeTabs([t]), [closeTabs]);

  const tabMenu = useCallback(
    (t: Tab, e: React.MouseEvent) => {
      e.preventDefault();
      e.stopPropagation();
      const idx = tabs.findIndex((x) => tabKey(x) === tabKey(t));
      if (idx < 0) return;
      const left = tabs.slice(0, idx);
      const right = tabs.slice(idx + 1);
      openContextMenu(e, [
        {
          key: "all",
          label: "关闭所有",
          icon: <X size={13} />,
          onSelect: () => void closeTabs([...tabs]),
        },
        {
          key: "current",
          label: "关闭当前",
          icon: <X size={13} />,
          onSelect: () => void closeTabs([t]),
        },
        {
          key: "right",
          label: "关闭右侧",
          icon: <X size={13} />,
          disabled: right.length === 0,
          onSelect: () => void closeTabs(right),
        },
        {
          key: "left",
          label: "关闭左侧",
          icon: <X size={13} />,
          disabled: left.length === 0,
          onSelect: () => void closeTabs(left),
        },
      ]);
    },
    [tabs, closeTabs],
  );

  // 当前文档被删掉后（sel/selDb/selExt 清空），自动落到还剩的页签上
  useEffect(() => {
    const s = useApp.getState();
    if (
      s.view !== "editor" ||
      s.sel != null ||
      s.selDb != null ||
      s.selExt != null ||
      s.tabs.length === 0 ||
      s.tabs.some((t) => t.kind === "ai")
    )
      return;
    const last = s.tabs[s.tabs.length - 1];
    if (last.kind === "page") void openPage(last.id);
    else if (last.kind === "db") openDb(last.id);
    else if (last.kind === "ai") openAiTab();
    else openExtTab(last.id);
  }, [sel, selDb, selExt, tabs, view, openPage, openDb]);

  // 页签记忆：顺序 + 当前激活项，防抖落库（工作区一多打开就能恢复）
  useEffect(() => {
    if (!useApp.getState().ws) return;
    const t = window.setTimeout(() => {
      const s = useApp.getState();
      if (s.wsMissing) return;
      void api
        .tabsSave(
          s.tabs.map((x, i) => ({
            kind: x.kind,
            ref_id: x.id,
            ord: i,
            active:
              (x.kind === "page" && s.sel === x.id) ||
              (x.kind === "db" && s.selDb === x.id) ||
              (x.kind === "ext" && s.selExt === x.id) ||
              (x.kind === "ai" &&
                s.sel == null &&
                s.selDb == null &&
                s.selExt == null &&
                s.tabs.some((t) => t.kind === "ai")),
          })),
        )
        .catch(() => {});
    }, 400);
    return () => window.clearTimeout(t);
  }, [tabs, sel, selDb, selExt, view]);

  // 拖入外部文件：桌面版走 Tauri 的原生拖放事件（能拿到真实路径）；
  // 浏览器调试模式没有这个事件，只能靠「打开…」按钮。
  useEffect(() => {
    if (!inTauriEnv) return;
    let un: (() => void) | undefined;
    void (async () => {
      try {
        const { getCurrentWebview } = await import("@tauri-apps/api/webview");
        un = await getCurrentWebview().onDragDropEvent((e) => {
          const p = e.payload;
          const at = (pos?: { x: number; y: number }) =>
            pos ? { x: pos.x / (window.devicePixelRatio || 1), y: pos.y / (window.devicePixelRatio || 1) } : undefined;
          if (p.type === "enter") {
            // 先显示"正在拖 N 项"，同时问内核里面是文件还是文件夹
            setDrag({ n: p.paths.length, x: 0, y: 0, ...at(p.position) });
            void api
              .dropProbe(p.paths)
              .then((d) => {
                const cur = useApp.getState();
                void cur; // 只为取最新位置，下面用函数式更新
                setDrag((prev) => (prev ? { ...prev, ...d } : prev));
              })
              .catch(() => {});
          } else if (p.type === "over") {
            setDrag((prev) => (prev ? { ...prev, ...at(p.position) } : prev));
          } else if (p.type === "leave") setDrag(null);
          else if (p.type === "drop") {
            setDrag(null);
            void adoptPaths(p.paths);
          }
        });
      } catch {
        /* 老版本/无拖放支持：忽略 */
      }
    })();
    return () => un?.();
  }, [adoptPaths]);



  // ---------- right-click menus (global + page/db) ----------

  const copyText = async (text: string) => {
    if (!(await copyString(text))) await alertDialog(`复制失败，剪贴板不可用：\n${text}`);
  };

  const absPath = (rel: string) => {
    const base = (useApp.getState().ws ?? "").replace(/[\\/]+$/, "");
    const sep = base.includes("\\") ? "\\" : "/";
    return base + sep + rel.split("/").join(sep);
  };

  const createPage = useCallback(
    async (folderId: number | null) => {
      // 不再先问名字：直接建一个默认名的页面并打开，标题随后跟着第一行输入走
      try {
        const p = await createUntitledPage(folderId);
        await refresh();
        openPage(p.id);
      } catch (e) {
        await alertDialog(`新建页面失败：${String(e)}`);
      }
    },
    [refresh, openPage],
  );

  const createDb = useCallback(async () => {
    const name = await promptDialog("新建数据库名称", "新数据库");
    if (name == null) return;
    try {
      const d = await api.dbCreate(name.trim() || "新数据库");
      await refresh();
      openDb(d.id);
    } catch (e) {
      await alertDialog(`新建数据库失败：${String(e)}`);
    }
  }, [refresh, openDb]);

  const genericMenu = useCallback(
    (): CtxEntry[] => [
      {
        key: "new-page",
        label: "新建页面",
        icon: <FilePlus2 size={13} />,
        onSelect: () => createPage(null),
      },
      {
        key: "new-db",
        label: "新建数据库",
        icon: <Table2 size={13} />,
        onSelect: createDb,
      },
      ctxSep,
      {
        key: "search",
        label: "搜索",
        shortcut: "Ctrl P / Ctrl F",
        icon: <Search size={13} />,
        onSelect: openSearch,
      },
      {
        key: "settings",
        label: "设置…",
        icon: <Settings size={13} />,
        onSelect: () => set({ view: "settings" }),
      },
    ],
    [createPage, createDb, openSearch, set],
  );

  const pageMenu = useCallback(
    (p: Page): CtxEntry[] => [
      {
        key: "open",
        label: "打开",
        icon: <FolderOpen size={13} />,
        onSelect: () => openPage(p.id),
      },
      {
        key: "rename",
        label: "重命名",
        icon: <Pencil size={13} />,
        onSelect: async () => {
          const n = await promptDialog("重命名页面", p.title);
          if (n == null || !n.trim()) return;
          forgetAutoNamed(p.id);
          try {
            const saved = await api.pageRename(p.id, n.trim());
            replacePage(saved);
            await refresh();
          } catch (e) {
            await alertDialog(`重命名失败：${String(e)}`);
          }
        },
      },
      {
        key: "fav",
        label: p.favorite ? "取消收藏" : "收藏",
        icon: <Star size={13} />,
        onSelect: async () => {
          await api.pageSetFavorite(p.id, !p.favorite);
          await refresh();
        },
      },
      ctxSep,
      {
        key: "link",
        label: "复制链接",
        icon: <Copy size={13} />,
        onSelect: () => copyText(`xin://page/${p.id}`),
      },
      {
        key: "path",
        label: "复制文件路径",
        icon: <Copy size={13} />,
        onSelect: () => copyText(absPath(p.rel_path)),
      },
      ctxSep,
      {
        key: "del",
        label: "删除",
        icon: <Trash2 size={13} />,
        danger: true,
        onSelect: async () => {
          if (!(await confirmDialog(`删除「${p.title}」？删除后不可恢复。`))) return;
          await api.pageDelete(p.id);
          if (useApp.getState().sel === p.id) set({ sel: null });
          await refresh();
        },
      },
    ],
    [openPage, refresh, set],
  );

  const dbMenu = useCallback(
    (d: Database): CtxEntry[] => [
      {
        key: "open",
        label: "打开",
        icon: <FolderOpen size={13} />,
        onSelect: () => openDb(d.id),
      },
      {
        key: "rename",
        label: "重命名",
        icon: <Pencil size={13} />,
        onSelect: async () => {
          const n = await promptDialog("重命名数据库", d.name);
          if (n == null || !n.trim()) return;
          await api.dbRename(d.id, n.trim());
          await refresh();
        },
      },
      {
        key: "fav",
        label: d.favorite ? "取消收藏" : "收藏",
        icon: <Star size={13} />,
        onSelect: async () => {
          await api.dbSetFavorite(d.id, !d.favorite);
          await refresh();
        },
      },
      ctxSep,
      {
        key: "link",
        label: "复制链接",
        icon: <Copy size={13} />,
        onSelect: () => copyText(`xin://database/${d.id}`),
      },
      ctxSep,
      {
        key: "del",
        label: "删除",
        icon: <Trash2 size={13} />,
        danger: true,
        onSelect: async () => {
          if (!(await confirmDialog(`删除数据库「${d.name}」？其所有行与视图一并删除，不可恢复。`))) return;
          await api.dbDelete(d.id);
          if (useApp.getState().selDb === d.id) set({ selDb: null });
          await refresh();
        },
      },
    ],
    [openDb, refresh, set],
  );

  // 兜底：任何没被组件自己接管的区域都给一个合适的菜单
  useEffect(() => {
    const onCtx = (e: MouseEvent) => {
      const t = e.target as HTMLElement | null;
      if (!t || typeof t.closest !== "function") return;
      if (isEditableTarget(e.target)) return; // 文本框保留系统菜单
      if (t.closest(".ctx-pop, .dd-pop, .modal-mask, .confirm-mask")) return;
      const s = useApp.getState();
      const page = s.sel != null ? s.pages.find((p) => p.id === s.sel) : undefined;
      const db = s.selDb != null ? s.dbs.find((d) => d.id === s.selDb) : undefined;
      openContextMenu(e, page ? pageMenu(page) : db ? dbMenu(db) : genericMenu());
    };
    document.addEventListener("contextmenu", onCtx);
    return () => document.removeEventListener("contextmenu", onCtx);
  }, [genericMenu, pageMenu, dbMenu]);

  return (
    <div className="shell">
      {/* 窗口最上面一圈：按下拖动、双击最大化（不是顶栏本身，顶栏自己有一套） */}
      <div className="win-drag-band" data-win-drag aria-hidden="true" />
      <div className="body">
        <Sidebar
          onOpen={openPage}
          onOpenDb={openDb}
          onOpenSettings={() => set({ view: "settings" })}
          onSearch={openSearch}
          onOpenExt={openExtTab}
          onPickFiles={pickExternal}
          onAdoptPath={(path) => void adoptPaths([path])}
        />
        <main className="main">
          <TopBar onRefresh={refresh}>
            <TabStrip
              tabs={tabs}
              pages={pages}
              dbs={dbs}
              extFiles={extFiles}
              extDirty={extDirty}
              dirtyTabs={dirtyTabs}
              active={
                view !== "editor"
                  ? null
                  : selExt != null
                    ? { kind: "ext", id: selExt }
                    : selDb != null
                      ? { kind: "db", id: selDb }
                      : sel != null
                        ? { kind: "page", id: sel }
                        : tabs.some((t) => t.kind === "ai")
                          ? { kind: "ai", id: 0 }
                          : null
              }
              onActivate={(t) => {
                if (t.kind === "page") void openPage(t.id);
                else if (t.kind === "db") openDb(t.id);
                else if (t.kind === "ai") openAiTab();
                else openExtTab(t.id);
              }}
              onClose={closeTab}
              onMenu={tabMenu}
            />
          </TopBar>
          <DueBanner onOpen={openDb} />
          <div className="content">
            {view === "settings" ? (
              <SettingsPage onWorkspace={boot} />
            ) : selExt != null ? (
              <FilePane key={selExt} id={selExt} />
            ) : selDb != null ? (
              <DbPane key={selDb + ":" + (selViewId ?? 0)} id={selDb} />
            ) : sel != null ? (
              <EditorPane key={sel} id={sel} />
            ) : tabs.some((t) => t.kind === "ai") ? (
              <AiPanel />
            ) : (
              <div className="pane-empty">
                左侧点「新建页面」写文档，或点下拉箭头新建数据库（表格/看板/日历）；点右上角的机器人图标在页签里和本地 Agent 对话；搜索用 Ctrl+F。
                外部文件直接拖进窗口就能打开（留在原位置，不复制）。
              </div>
            )}
          </div>
        </main>
      </div>
      {wsSetup && <WorkspaceSetup onDone={bootRest} />}
      {drag && (
        <div
          className="drop-chip"
          style={{
            left: Math.min(drag.x + 16, window.innerWidth - 240),
            top: Math.min(drag.y + 12, window.innerHeight - 56),
          }}
        >
          {drag.folders && !drag.files ? (
            <FolderOpen size={15} className="drop-ico folder" />
          ) : drag.files && !drag.folders ? (
            <FilePlus2 size={15} className="drop-ico" />
          ) : (
            <Layers size={15} className="drop-ico" />
          )}
          <span className="drop-name">
            {drag.folders && !drag.files
              ? drag.folders > 1
                ? `${drag.folders} 个文件夹`
                : `文件夹 · ${drag.sample}`
              : drag.files && !drag.folders
                ? drag.files > 1
                  ? `${drag.files} 个文件`
                  : `文件 · ${drag.sample}`
                : `${drag.n} 项`}
          </span>
          <span className="drop-tip">松开打开</span>
        </div>
      )}
      <ConfirmHost />
      {searchOpen && <SearchDialog onOpen={openPage} />}
      <UpdateDialog />
      <ContextMenuHost />
      {/* 无边框窗口：边缘/角上的隐形拖拽条用来调整窗口大小 */}
      {RESIZE_GRIPS.map((g) => (
        <div
          key={g.cls}
          className={"rz " + g.cls}
          onPointerDown={(e) => {
            e.preventDefault();
            void getCurrentWindow().startResizeDragging(g.dir);
          }}
        />
      ))}
    </div>
  );
}

export default function App() {
  return (
    <QueryClientProvider client={qc}>
      <Shell />
    </QueryClientProvider>
  );
}