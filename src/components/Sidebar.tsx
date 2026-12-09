import { useCallback, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { confirmDialog, promptDialog } from "../confirm";
import {
  CheckSquare,
  ChevronDown,
  ChevronRight,
  Copy,
  FilePlus2,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  Image as ImageIcon,
  Link2,
  Pencil,
  Search,
  Settings,
  Star,
  Table2,
  Trash2,
  EyeOff,
} from "lucide-react";
import { api } from "../api";
import type { Database, ExtFile, Folder as F, Page } from "../api";
import { addVaultByPath, keepTabs, replacePage, useApp } from "../store";
import { createUntitledPage, forgetAutoNamed } from "../newPage";
import VaultTree from "./VaultTree";
import Dropdown from "./Dropdown";
import { ctxSep, openContextMenu, type CtxEntry } from "../contextmenu";
import { copyText as copyString } from "../clipboard";

type Draft = { kind: "folder" | "db"; parent: number | null } | null;

/**
 * AppFlowy sidebar structure (verified against appflowy_flutter
 * workspace/presentation/home/menu/sidebar/sidebar.dart):
 *   top menu → workspace/user card → search → new page → scrollable tree
 *   (favorites, then "个人" section) → footer (settings)
 */
export default function Sidebar({
  onOpen,
  onOpenDb,
  onOpenSettings,
  onSearch,
  onOpenExt,
  onPickFiles,
  onAdoptPath,
}: {
  onOpen: (id: number) => void;
  onOpenDb: (id: number) => void;
  onOpenSettings: () => void;
  onSearch: () => void;
  onOpenExt: (id: number) => void;
  onPickFiles: () => void;
  onAdoptPath: (path: string) => void;
}) {
  const {
    folders,
    pages,
    sel,
    selDb,
    selExt,
    expanded,
    toggle,
    set,
    dbs,
    favorites,
    ws,
    view,
    extFiles,
    wsFiles,
    vaults,
  } = useApp();
  const [draft, setDraft] = useState<Draft>(null);
  const [draftName, setDraftName] = useState("");
  const [renaming, setRenaming] = useState<{ kind: "folder" | "page"; id: number } | null>(null);
  const [renameName, setRenameName] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [personal, setPersonal] = useState(true);
  const [multi, setMulti] = useState(false);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [dropTarget, setDropTarget] = useState<number | "root" | null>(null);
  const [bulkMenu, setBulkMenu] = useState(false);
  /** 防止连点「新建页面」建出好几个空页 */
  const creating = useRef(false);



  const refresh = async () => {
    const [folders, pages, dbs, favorites] = await Promise.all([
      api.folderList(),
      api.pageList(),
      api.dbList(),
      api.favoritesList(),
    ]);
    const cur = useApp.getState().sel;
    const patch: Partial<ReturnType<typeof useApp.getState>> = {
      folders,
      pages,
      dbs,
      favorites,
      tabs: keepTabs(useApp.getState().tabs, pages, dbs),
    };
    // 选中的页面被删掉后先清空，由 App 决定落到哪个页签上
    if (cur != null && !pages.some((p) => p.id === cur)) patch.sel = null;
    set(patch);
  };

  /** 新建页面：不问名字，直接建一个默认标题的页面并打开内容页。 */
  const startNewPage = async (folderId: number | null) => {
    if (creating.current) return;
    creating.current = true;
    try {
      if (folderId != null) {
        const cur = useApp.getState();
        set({ expanded: { ...cur.expanded, [folderId]: true } });
      }
      const p = await createUntitledPage(folderId);
      await refresh();
      onOpen(p.id);
    } catch (e) {
      setErr(String(e));
    } finally {
      creating.current = false;
    }
  };

  // databases nest like pages: inside a folder when `folderId` is given (null = workspace root)
  const startNewDb = (folderId: number | null = null) => {
    setDraft({ kind: "db", parent: folderId });
    setDraftName("");
  };

  const commitDraft = async () => {
    if (!draft || !draftName.trim()) {
      setDraft(null);
      return;
    }
    try {
      let openDbId: number | null = null;
      if (draft.kind === "folder") await api.folderCreate(draft.parent, draftName.trim());
      else {
        const d = await api.dbCreate(draftName.trim(), draft.parent);
        openDbId = d.id;
      }
      setDraft(null);
      setDraftName("");
      // refresh first: opening a db reads it back from the store
      await refresh();
      if (openDbId != null) onOpenDb(openDbId);
    } catch (e) {
      // never fail silently: keep the draft open and show why
      setErr(String(e));
      await refresh();
    }
  };

  const commitRename = async () => {
    if (!renaming || !renameName.trim()) {
      setRenaming(null);
      return;
    }
    try {
      if (renaming.kind === "folder") await api.folderRename(renaming.id, renameName.trim());
      else {
        // 用户自己起名了：内容页不要再按第一行覆盖
        forgetAutoNamed(renaming.id);
        const p = await api.pageRename(renaming.id, renameName.trim());
        replacePage(p);
      }
    } catch (e) {
      setErr(String(e));
    } finally {
      setRenaming(null);
      refresh();
    }
  };

  const del = async (kind: "folder" | "page", id: number, name: string) => {
    if (
      !(await confirmDialog(
        `删除「${name}」？${kind === "folder" ? "其下所有页面与数据库一并删除，且不可恢复。" : "删除后不可恢复。"}`,
      ))
    )
      return;
    if (kind === "folder") await api.folderDelete(id);
    else {
      await api.pageDelete(id);
      if (sel === id) set({ sel: null });
    }
    refresh();
  };

  const startRename = (kind: "folder" | "page", id: number, name: string) => {
    setRenaming({ kind, id });
    setRenameName(name);
  };

  // ---------- right-click menus ----------

  const copyText = async (text: string) => {
    if (!(await copyString(text))) setErr("复制失败：剪贴板不可用");
  };

  const absPath = (rel: string) => {
    const base = (ws ?? "").replace(/[\\/]+$/, "");
    const sep = base.includes("\\") ? "\\" : "/";
    return base + sep + rel.split("/").join(sep);
  };

  const pageMenu = (p: Page): CtxEntry[] => [
    { key: "open", label: "打开", icon: <FileText size={13} />, onSelect: () => onOpen(p.id) },
    {
      key: "new-sub",
      label: "在此新建页面",
      icon: <FilePlus2 size={13} />,
      onSelect: () => {
        if (p.folder_id != null) set({ expanded: { ...expanded, [p.folder_id]: true } });
        startNewPage(p.folder_id);
      },
    },
    { key: "ren", label: "重命名", icon: <Pencil size={13} />, onSelect: () => startRename("page", p.id, p.title) },
    {
      key: "fav",
      label: p.favorite ? "取消收藏" : "收藏",
      icon: <Star size={13} />,
      onSelect: async () => {
        await api.pageSetFavorite(p.id, !p.favorite);
        refresh();
      },
    },
    ctxSep,
    { key: "link", label: "复制链接", icon: <Link2 size={13} />, onSelect: () => copyText(`xin://page/${p.id}`) },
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
      onSelect: () => del("page", p.id, p.title),
    },
  ];

  const folderMenu = (f: F): CtxEntry[] => [
    {
      key: "toggle",
      label: expanded[f.id] ? "折叠" : "展开",
      icon: expanded[f.id] ? <ChevronDown size={13} /> : <ChevronRight size={13} />,
      onSelect: () => toggle(f.id),
    },
    { key: "ren", label: "重命名", icon: <Pencil size={13} />, onSelect: () => startRename("folder", f.id, f.name) },
    ctxSep,
    {
      key: "new-page",
      label: "在此新建页面",
      icon: <FilePlus2 size={13} />,
      onSelect: () => {
        set({ expanded: { ...expanded, [f.id]: true } });
        startNewPage(f.id);
      },
    },
    {
      key: "new-db",
      label: "在此新建数据库",
      icon: <Table2 size={13} />,
      onSelect: () => {
        set({ expanded: { ...expanded, [f.id]: true } });
        startNewDb(f.id);
      },
    },
    {
      key: "new-sub",
      label: "新建子文件夹",
      icon: <FolderPlus size={13} />,
      onSelect: () => {
        set({ expanded: { ...expanded, [f.id]: true } });
        setDraft({ kind: "folder", parent: f.id });
        setDraftName("");
      },
    },
    ctxSep,
    {
      key: "del",
      label: "删除文件夹",
      icon: <Trash2 size={13} />,
      danger: true,
      onSelect: () => del("folder", f.id, f.name),
    },
  ];

  const dbMenu = (d: Database): CtxEntry[] => [
    { key: "open", label: "打开", icon: <Table2 size={13} />, onSelect: () => onOpenDb(d.id) },
    {
      key: "ren",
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
        refresh();
      },
    },
    ctxSep,
    {
      key: "link",
      label: "复制链接",
      icon: <Link2 size={13} />,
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
        if (selDb === d.id) set({ selDb: null });
        refresh();
      },
    },
  ];

  /** 侧栏空白处：新建类通用操作。 */
  const blankMenu = (): CtxEntry[] => [
    { key: "page", label: "新建页面", icon: <FilePlus2 size={13} />, onSelect: () => startNewPage(null) },
    { key: "db", label: "新建数据库", icon: <Table2 size={13} />, onSelect: () => startNewDb(null) },
    {
      key: "folder",
      label: "新建文件夹",
      icon: <FolderPlus size={13} />,
      onSelect: () => {
        setDraft({ kind: "folder", parent: null });
        setDraftName("");
      },
    },
    ctxSep,
    { key: "search", label: "搜索", shortcut: "Ctrl P", icon: <Search size={13} />, onSelect: onSearch },
    { key: "settings", label: "设置…", icon: <Settings size={13} />, onSelect: onOpenSettings },
  ];

  const movePages = async (ids: number[], folderId: number | null) => {
    for (const id of ids) {
      try {
        await api.pageMove(id, folderId);
      } catch (e) {
        setErr(String(e));
      }
    }
    setPicked(new Set());
    await refresh();
  };

  const bulkDelete = async () => {
    const ids = [...picked];
    if (!ids.length) return;
    if (!(await confirmDialog(`删除选中的 ${ids.length} 个页面？（不可恢复）`))) return;
    for (const id of ids) await api.pageDelete(id);
    setPicked(new Set());
    if (sel != null && ids.includes(sel)) set({ sel: null });
    await refresh();
  };

  // ---------- 页面/文件夹拖动搬家（pointer 事件） ----------
  // 为什么不用 HTML5 DnD：Tauri 的 dragDropEnabled（默认开）会替换 WebView2 的
  // IDropTarget，页面内的 dragstart/dragover/drop 在 Windows 桌面端全部不派发
  // （wry 里 RevokeDragDrop + RegisterDragDrop 可证）。而外部文件拖入又必须保留
  // dragDropEnabled 才能拿到真实路径，所以内部拖拽改用 pointer 事件。
  const [nodeDrag, setNodeDrag] = useState<{
    kind: "page" | "folder";
    id: number;
    label: string;
    x: number;
    y: number;
  } | null>(null);
  const pendingDrag = useRef<{ kind: "page" | "folder"; id: number; label: string; x: number; y: number } | null>(
    null,
  );
  const dragNow = useRef<typeof nodeDrag>(null);
  const dropNow = useRef<number | "root" | null>(null);
  const didDrag = useRef(false);
  /** 拖动松手后的那一次 click 要吃掉，否则会顺手把页面打开 */
  const swallowClick = () => {
    if (!didDrag.current) return false;
    didDrag.current = false;
    return true;
  };

  const setDrop = (v: number | "root" | null) => {
    if (dropNow.current === v) return;
    dropNow.current = v;
    setDropTarget(v);
  };

  const moveNode = useCallback(
    async (d: { kind: "page" | "folder"; id: number }, target: number | "root" | null) => {
      if (target == null) return;
      const folderId = target === "root" ? null : target;
      if (d.kind === "folder" && folderId === d.id) return;
      try {
        if (d.kind === "page") await api.pageMove(d.id, folderId);
        else await api.folderMove(d.id, folderId);
        const exp = useApp.getState().expanded;
        set({ expanded: { ...exp, ...(folderId != null ? { [folderId]: true } : {}) } });
        await refresh();
      } catch (e) {
        setErr(String(e));
      }
    },
    [refresh, set],
  );

  const startNodeDrag = (e: React.PointerEvent, kind: "page" | "folder", id: number, label: string) => {
    if (multi || e.button !== 0) return;
    const t = e.target as HTMLElement;
    // 行内按钮/复选框/重命名输入框不参与拖动
    if (t.closest(".row-actions, input, .chev, .row-cb")) return;
    pendingDrag.current = { kind, id, label, x: e.clientX, y: e.clientY };
  };

  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const p = pendingDrag.current;
      if (!dragNow.current && p) {
        if (Math.hypot(e.clientX - p.x, e.clientY - p.y) < 6) return; // 6px 才开始算拖，避免误拖
        pendingDrag.current = null;
        dragNow.current = { ...p, x: e.clientX, y: e.clientY };
        setNodeDrag(dragNow.current);
        document.body.classList.add("node-dragging");
        return;
      }
      const d = dragNow.current;
      if (!d) return;
      dragNow.current = { ...d, x: e.clientX, y: e.clientY };
      setNodeDrag(dragNow.current);
      const el = document.elementFromPoint(e.clientX, e.clientY) as HTMLElement | null;
      const folderEl = el?.closest?.("[data-drop-folder]") as HTMLElement | null;
      if (folderEl?.dataset.dropFolder) setDrop(Number(folderEl.dataset.dropFolder));
      else if (el?.closest?.("[data-drop-root]")) setDrop("root");
      else setDrop(null);
    };
    const onUp = () => {
      pendingDrag.current = null;
      const d = dragNow.current;
      const target = dropNow.current;
      dragNow.current = null;
      setNodeDrag(null);
      setDrop(null);
      document.body.classList.remove("node-dragging");
      if (!d) return;
      didDrag.current = true;
      void moveNode(d, target);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };
  }, [moveNode, set]);

  const pageFilename = (p: Page) => p.rel_path.split("/").pop() || `${p.title || "未命名"}.md`;
  const pageRow = (p: Page, depth: number) => (
    <div
      key={"p" + p.id}
      className={
        "row page" +
        (sel === p.id && view === "editor" ? " active" : "") +
        (picked.has(p.id) ? " picked" : "") +
        (nodeDrag?.kind === "page" && nodeDrag.id === p.id ? " dragging" : "")
      }
      style={{ paddingLeft: 10 + depth * 14 }}
      onPointerDown={(e) => startNodeDrag(e, "page", p.id, p.title || "未命名")}
      onClick={() => (swallowClick() ? undefined : multi ? togglePick(p.id) : onOpen(p.id))}
      onContextMenu={(e) => openContextMenu(e, pageMenu(p))}
    >
      {multi && (
        <input
          type="checkbox"
          className="cb row-cb"
          checked={picked.has(p.id)}
          onClick={(e) => e.stopPropagation()}
          onChange={() => togglePick(p.id)}
        />
      )}
      {p.icon ? <span className="row-emoji">{p.icon}</span> : <FileText size={15} className="row-ico" />}
      {renaming?.kind === "page" && renaming.id === p.id ? (
        <input
          className="inline-input"
          autoFocus
          value={renameName}
          onChange={(e) => setRenameName(e.target.value)}
          onBlur={commitRename}
          onKeyDown={(e) => e.key === "Enter" && commitRename()}
          onClick={(e) => e.stopPropagation()}
        />
      ) : (
        <span className="row-name">{pageFilename(p)}</span>
      )}
      <span className="row-actions" onClick={(e) => e.stopPropagation()}>
        <Dropdown
          label="页面菜单"
          items={[
            {
              key: "fav",
              label: p.favorite ? "取消收藏" : "收藏",
              icon: <Star size={13} />,
              onSelect: async () => {
                await api.pageSetFavorite(p.id, !p.favorite);
                refresh();
              },
            },
            { key: "ren", label: "重命名", icon: <Pencil size={13} />, onSelect: () => startRename("page", p.id, p.title) },
            {
              key: "del",
              label: "删除",
              icon: <Trash2 size={13} />,
              danger: true,
              onSelect: () => del("page", p.id, p.title),
            },
          ]}
        />
      </span>
    </div>
  );

  const draftRow = (depth: number) =>
    draft && (
      <div className="row" style={{ paddingLeft: 10 + depth * 14 }}>
        <input
          className="inline-input"
          autoFocus
          placeholder={draft.kind === "folder" ? "文件夹名…" : "数据库名称…"}
          value={draftName}
          onChange={(e) => setDraftName(e.target.value)}
          onBlur={commitDraft}
          onKeyDown={(e) => e.key === "Enter" && commitDraft()}
        />
      </div>
    );

  const togglePick = (id: number) =>
    setPicked((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });

  const dbRow = (d: Database, depth: number) => (
    <div
      key={"db" + d.id}
      className={"row db-row" + (selDb === d.id ? " active" : "")}
      style={{ paddingLeft: 10 + depth * 14 }}
      onClick={() => onOpenDb(d.id)}
      onContextMenu={(e) => openContextMenu(e, dbMenu(d))}
    >
      <Table2 size={15} className="row-ico" />
      <span className="row-name">{d.name}</span>
      <span className="row-count">{d.row_count}</span>
    </div>
  );

  const folderNode = (f: F, depth: number): ReactNode => {
    const open = !!expanded[f.id];
    const kids = folders.filter((x) => x.parent_id === f.id);
    const kidPages = pages.filter((p) => p.folder_id === f.id);
    const kidDbs = dbs.filter((d) => d.folder_id === f.id);
    return (
      <div key={"f" + f.id}>
        <div
          className={
            "row folder" +
            (dropTarget === f.id ? " drop-on" : "") +
            (nodeDrag?.kind === "folder" && nodeDrag.id === f.id ? " dragging" : "")
          }
          style={{ paddingLeft: 6 + depth * 14 }}
          data-drop-folder={f.id}
          onPointerDown={(e) => startNodeDrag(e, "folder", f.id, f.name)}
          onContextMenu={(e) => openContextMenu(e, folderMenu(f))}
        >
          <button className="chev" onClick={() => toggle(f.id)}>
            {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
          </button>
          <Folder size={15} className="row-ico folder-ico" />
          {renaming?.kind === "folder" && renaming.id === f.id ? (
            <input
              className="inline-input"
              autoFocus
              value={renameName}
              onChange={(e) => setRenameName(e.target.value)}
              onBlur={commitRename}
              onKeyDown={(e) => e.key === "Enter" && commitRename()}
            />
          ) : (
            <span className="row-name" onClick={() => toggle(f.id)}>
              {f.name}
            </span>
          )}
          <span className="row-actions">
            <button
              title="新建页面"
              onClick={() => {
                set({ expanded: { ...expanded, [f.id]: true } });
                startNewPage(f.id);
              }}
            >
              <FilePlus2 size={13} />
            </button>
            <button
              title="新建数据库"
              onClick={() => {
                set({ expanded: { ...expanded, [f.id]: true } });
                startNewDb(f.id);
              }}
            >
              <Table2 size={13} />
            </button>
            <button
              title="新建子文件夹"
              onClick={() => {
                set({ expanded: { ...expanded, [f.id]: true } });
                setDraft({ kind: "folder", parent: f.id });
                setDraftName("");
              }}
            >
              <FolderPlus size={13} />
            </button>
            <button title="重命名" onClick={() => startRename("folder", f.id, f.name)}>
              <Pencil size={13} />
            </button>
            <button title="删除" onClick={() => del("folder", f.id, f.name)}>
              <Trash2 size={13} />
            </button>
          </span>
        </div>
        {open && (
          <div>
            {kids.map((k) => folderNode(k, depth + 1))}
            {kidPages.map((p) => pageRow(p, depth + 1))}
            {kidDbs.map((d) => dbRow(d, depth + 1))}
            {draft?.parent === f.id && draftRow(depth + 1)}
          </div>
        )}
      </div>
    );
  };

  const rootPages = pages.filter((p) => p.folder_id === null);
  const rootDbs = dbs.filter((d) => d.folder_id == null);  const wsName = ws ? ws.split(/[\\/]/).filter(Boolean).pop() : "工作区";
  /** 已经能在某棵文件夹树里看到的文件，不在"外部"里重复列一遍 */
  const looseExtFiles = (() => {
    if (vaults.length === 0) return extFiles;
    const roots = vaults.map((v) => v.path.replace(/\\/g, "/").toLowerCase().replace(/\/+$/, ""));
    return extFiles.filter((f) => {
      const p = f.path.replace(/\\/g, "/").toLowerCase();
      return !roots.some((r) => r && p.startsWith(r + "/"));
    });
  })();
  const byTitle = (a: { title: string }, b: { title: string }) =>
    a.title.localeCompare(b.title, "zh-Hans-CN");
  const favPages = favorites.filter((f) => f.kind === "page").sort(byTitle);
  const favDbs = favorites.filter((f) => f.kind === "database").sort(byTitle);

  /** 外部文件行图标：按渲染类型区分 */
  const extRowIcon = (kind: string) =>
    kind === "image" ? (
      <ImageIcon size={14} />
    ) : kind === "table" ? (
      <Table2 size={14} />
    ) : (
      <FileText size={14} />
    );

  /** 外部文件右键菜单：都是对"引用"操作，不动磁盘文件 */
  const extMenu = (f: ExtFile): CtxEntry[] => [
    { key: "open", label: "打开", icon: <FileText size={13} />, onSelect: () => onOpenExt(f.id) },
    {
      key: "reveal",
      label: "在资源管理器中显示",
      icon: <FolderOpen size={13} />,
      onSelect: () => void api.extReveal(f.id),
    },
    {
      key: "default",
      label: "用系统默认程序打开",
      icon: <Link2 size={13} />,
      onSelect: () => void api.extOpenDefault(f.id),
    },
    { key: "copy", label: "复制路径", icon: <Copy size={13} />, onSelect: () => void copyString(f.path) },
    ctxSep,
    {
      key: "pin",
      label: f.pinned ? "取消固定" : "固定到顶部",
      icon: <Star size={13} />,
      onSelect: async () => {
        const next = await api.extPin(f.id, !f.pinned).catch(() => null);
        if (!next) return;
        set({ extFiles: useApp.getState().extFiles.map((x) => (x.id === next.id ? next : x)) });
      },
    },
    {
      key: "forget",
      label: "移除（不删文件）",
      icon: <EyeOff size={13} />,
      onSelect: async () => {
        if (!(await confirmDialog(`不再在 Xin 里显示「${f.name}」？\n原文件不会被删除。`))) return;
        await api.extForget(f.id).catch(() => {});
        const st = useApp.getState();
        set({
          extFiles: st.extFiles.filter((x) => x.id !== f.id),
          tabs: st.tabs.filter((t) => !(t.kind === "ext" && t.id === f.id)),
        });
      },
    },
    {
      key: "delete",
      label: "删除文件（移到回收站）",
      icon: <Trash2 size={13} />,
      danger: true,
      onSelect: async () => {
        if (
          !(await confirmDialog(
            `把「${f.name}」移到回收站？\n\n${f.path}\n\n文件会从原位置消失（可从回收站恢复），同时从列表移除。`,
          ))
        )
          return;
        try {
          await api.extDelete(f.id);
          const st = useApp.getState();
          set({
            extFiles: st.extFiles.filter((x) => x.id !== f.id),
            tabs: st.tabs.filter((t) => !(t.kind === "ext" && t.id === f.id)),
          });
        } catch (e) {
          setErr(String(e));
        }
      },
    },
  ];

  return (
    <aside
      className="sidebar"
      onContextMenu={(e) => {
        // 行自己接了菜单；工具条/卡片保留系统菜单
        const t = e.target as HTMLElement;
        if (t.closest(".ws-card, .side-search, .side-new-wrap, .row, .bulk-bar")) return;
        openContextMenu(e, blankMenu());
      }}
    >
      {/* 侧栏顶部一条：拖动窗口（和 ws-card 一样，按钮自己处理点击） */}
      <div className="sidebar-drag" data-win-drag aria-hidden="true" />
      {/* workspace card (AppFlowy: SidebarWorkspace / SidebarUser) */}
      <div className="ws-card" data-win-drag>
        <span className="ws-avatar">{(wsName ?? "X").slice(0, 1).toUpperCase()}</span>
        <span className="ws-name" title={ws ?? ""}>
          {wsName}
        </span>
        <Dropdown
          label="工作区菜单"
          align="left"
          items={[
            { key: "settings", label: "设置…", icon: <Settings size={13} />, onSelect: onOpenSettings },
            { key: "search", label: "搜索（Ctrl+P）", icon: <Search size={13} />, onSelect: onSearch },
            {
              key: "folder",
              label: "新建文件夹",
              icon: <FolderPlus size={13} />,
              onSelect: () => {
                set({ expanded: { ...expanded } });
                setDraft({ kind: "folder", parent: null });
                setDraftName("");
              },
            },
          ]}
        />
      </div>

      {/* search */}
      <button className="side-search" onClick={onSearch} title="搜索（Ctrl+P）">
        <Search size={15} />
        <span>搜索</span>
        <span className="kbd">Ctrl P</span>
      </button>

      {/* new page / new database (AppFlowy: 新建 → 文档 | 数据库) */}
      <div className="side-new-wrap">
        <button className="side-new" onClick={() => startNewPage(null)} title="新建文档">
          <FilePlus2 size={15} />
          <span>新建页面</span>
        </button>
        <Dropdown
          label="新建类型"
          align="left"
          trigger={<ChevronDown size={13} />}
          items={[
            {
              key: "page",
              label: "文档",
              icon: <FileText size={13} />,
              onSelect: () => startNewPage(null),
            },
            {
              key: "db",
              label: "数据库（表格 / 看板 / 日历）",
              icon: <Table2 size={13} />,
              onSelect: () => startNewDb(),
            },
          ]}
        />
      </div>

      <div className="side-scroll">
        {err && (
          <div className="side-err" title={err} onClick={() => setErr(null)}>
            {err.slice(0, 90)}
          </div>
        )}
        {/* favorites */}
        {favorites.length > 0 && (
          <>
            <div className="sec-head">收藏</div>
            {favPages.map((f) => (
              <div
                key={"fav" + f.id}
                className={"row page" + (sel === f.id && view === "editor" ? " active" : "")}
                style={{ paddingLeft: 10 }}
                onClick={() => onOpen(f.id)}
                onContextMenu={(e) => {
                  const p = pages.find((x) => x.id === f.id);
                  if (p) openContextMenu(e, pageMenu(p));
                }}
              >
                <Star size={14} className="row-ico star" />
                <span className="row-name">{f.title}</span>
              </div>
            ))}
            {favDbs.map((f) => (
              <div
                key={"favdb" + f.id}
                className={"row db-row" + (selDb === f.id ? " active" : "")}
                style={{ paddingLeft: 10 }}
                onClick={() => onOpenDb(f.id)}
                onContextMenu={(e) => {
                  const d = dbs.find((x) => x.id === f.id);
                  if (d) openContextMenu(e, dbMenu(d));
                }}
              >
                <Star size={14} className="row-ico star" />
                <span className="row-name">{f.title}</span>
              </div>
            ))}
          </>
        )}

        {/* 外部：有接入的文件/文件夹时才显示（没有就不占位置；拖入仍可随时接入） */}
        {(extFiles.length > 0 || vaults.length > 0) && (
          <>
        <div className="sec-head sec-head-row">
          <span>外部</span>
          <span className="sec-actions always">
            <button title="打开外部文件…" aria-label="打开外部文件" onClick={onPickFiles}>
              <FilePlus2 size={13} />
            </button>
            <button
              title="接入文件夹…"
              aria-label="接入文件夹"
              onClick={async () => {
                try {
                  const path = await api.vaultPick();
                  if (!path) return;
                  await addVaultByPath(path);
                } catch (e) {
                  setErr(String(e));
                }
              }}
            >
              <FolderPlus size={13} />
            </button>
          </span>
        </div>

        {/* 先文件夹（树），再散装文件；树里已经能看到的文件不重复列 */}
        {vaults.length > 0 && <VaultTree onOpenFile={(p) => onAdoptPath(p)} />}
        {looseExtFiles.map((f) => (
          <div
            key={"ext" + f.id}
            className={
              "row ext-row" +
              (selExt === f.id && view === "editor" ? " active" : "") +
              (f.missing ? " missing" : "")
            }
            style={{ paddingLeft: 10 }}
            title={f.path}
            onClick={() => onOpenExt(f.id)}
            onContextMenu={(e) => openContextMenu(e, extMenu(f))}
          >
            <span className="row-ico">{extRowIcon(f.kind)}</span>
            <span className="row-name">{f.name}</span>
            {f.pinned && <Star size={12} className="row-ico star" />}
            {f.missing && <span className="ext-badge">缺失</span>}
          </div>
        ))}
          </>
        )}

        {/* 工作区：页面树 + 工作区目录里散落的非页面文件（点一下才接入） */}
        <div className="sec-head sec-head-row">
          <button className="sec-toggle" onClick={() => setPersonal((v) => !v)}>
            {personal ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
            <span>工作区</span>
            {wsFiles.length > 0 && <span className="sec-count">{wsFiles.length} 个文件</span>}
          </button>
          <span className="sec-actions">
            <button
              title={multi ? "退出多选" : "多选页面"}
              className={multi ? "on" : ""}
              onClick={() => {
                setMulti((m) => !m);
                setPicked(new Set());
              }}
            >
              <CheckSquare size={13} />
            </button>
            <button title="在此新建页面" onClick={() => startNewPage(null)}>
              <FilePlus2 size={13} />
            </button>
            <button title="在此新建数据库" onClick={() => startNewDb(null)}>
              <Table2 size={13} />
            </button>
            <button
              title="新建文件夹"
              onClick={() => {
                setPersonal(true);
                setDraft({ kind: "folder", parent: null });
                setDraftName("");
              }}
            >
              <FolderPlus size={13} />
            </button>
          </span>
        </div>
        {multi && (
          <div className="bulk-bar side-bulk">
            <span>已选 {picked.size}</span>
            <button
              className="small"
              disabled={picked.size === 0}
              onClick={() => setBulkMenu((v) => !v)}
            >
              移动到…
            </button>
            <button className="small danger" disabled={picked.size === 0} onClick={bulkDelete}>
              删除
            </button>
            {bulkMenu && (
              <div className="bulk-menu">
                <button onClick={() => { setBulkMenu(false); movePages([...picked], null); }}>
                  根目录
                </button>
                {folders.map((f) => (
                  <button key={f.id} onClick={() => { setBulkMenu(false); movePages([...picked], f.id); }}>
                    {f.name}
                  </button>
                ))}
                {folders.length === 0 && <span className="muted small">还没有文件夹</span>}
              </div>
            )}
          </div>
        )}
        {personal && (
          <div
            className={"tree-root-drop" + (dropTarget === "root" ? " drop-on" : "")}
            data-drop-root="1"
          >
            {folders.filter((f) => f.parent_id === null).map((f) => folderNode(f, 0))}
            {rootPages.map((p) => pageRow(p, 0))}
            {rootDbs.map((d) => dbRow(d, 0))}
            {draft?.parent === null && draftRow(0)}
            {folders.length === 0 && pages.length === 0 && dbs.length === 0 && !draft && (
              <div className="tree-empty">还没有页面，点「新建页面」建文档或数据库。</div>
            )}

            {/* 工作区目录里散落的非页面文件：点一下才接入。只有"删除"，没有"移除"（本来就没有引用可移除） */}
            {wsFiles.slice(0, 20).map((f) => (
              <div
                key={"ws" + f.path}
                className="row ext-row"
                style={{ paddingLeft: 10 }}
                title={f.rel}
                onClick={() => onAdoptPath(f.path)}
                onContextMenu={(e) =>
                  openContextMenu(e, [
                    { key: "open", label: "打开", icon: <FileText size={13} />, onSelect: () => onAdoptPath(f.path) },
                    { key: "copy", label: "复制路径", icon: <Copy size={13} />, onSelect: () => void copyString(f.path) },
                    ctxSep,
                    {
                      key: "delete",
                      label: "删除（移到回收站）",
                      icon: <Trash2 size={13} />,
                      danger: true,
                      onSelect: async () => {
                        if (
                          !(await confirmDialog(
                            `把「${f.name}」移到回收站？\n\n${f.rel}\n\n这是工作区里的文件（可从回收站恢复）。`,
                          ))
                        )
                          return;
                        try {
                          await api.wsDelete(f.path);
                          set({ wsFiles: useApp.getState().wsFiles.filter((x) => x.path !== f.path) });
                        } catch (e2) {
                          setErr(String(e2));
                        }
                      },
                    },
                  ])
                }
              >
                <span className="row-ico">{extRowIcon(f.kind)}</span>
                <span className="row-name">{f.name}</span>
              </div>
            ))}
            {wsFiles.length > 20 && (
              <div className="side-hint">还有 {wsFiles.length - 20} 个文件没有列出</div>
            )}
          </div>
        )}
      </div>

      {/* 拖动中的浮标（pointer 拖拽，见 startNodeDrag） */}
      {nodeDrag && (
        <div className="node-ghost" style={{ left: nodeDrag.x + 14, top: nodeDrag.y + 8 }}>
          {nodeDrag.kind === "folder" ? <Folder size={13} /> : <FileText size={13} />}
          <span>{nodeDrag.label}</span>
        </div>
      )}
    </aside>
  );
}