import { useState } from "react";
import type { ReactNode } from "react";
import {
  CheckSquare,
  ChevronDown,
  ChevronRight,
  FilePlus2,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  Pencil,
  Search,
  Settings,
  Star,
  Table2,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import type { Folder as F, Page } from "../api";
import { useApp } from "../store";
import Dropdown from "./Dropdown";

type Draft = { kind: "folder" | "page"; parent: number | null } | null;

/**
 * AppFlowy sidebar structure (verified against appflowy_flutter
 * workspace/presentation/home/menu/sidebar/sidebar.dart):
 *   top menu → workspace/user card → search → new page → scrollable tree
 *   (favorites, then "个人" section) → footer (trash | settings)
 */
export default function Sidebar({
  onOpen,
  onOpenDb,
  onOpenTrash,
  onOpenSettings,
  onSearch,
}: {
  onOpen: (id: number) => void;
  onOpenDb: (id: number) => void;
  onOpenTrash: () => void;
  onOpenSettings: () => void;
  onSearch: () => void;
}) {
  const { folders, pages, sel, selDb, expanded, toggle, set, dbs, favorites, ws, view } = useApp();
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

  const refresh = async () => {
    const [folders, pages, dbs, favorites] = await Promise.all([
      api.folderList(),
      api.pageList(),
      api.dbList(),
      api.favoritesList(),
    ]);
    const cur = useApp.getState().sel;
    const patch: Partial<ReturnType<typeof useApp.getState>> = { folders, pages, dbs, favorites };
    if (cur != null && !pages.some((p) => p.id === cur)) patch.sel = pages[0]?.id ?? null;
    set(patch);
  };

  const startNewPage = (folderId: number | null) => {
    setDraft({ kind: "page", parent: folderId });
    setDraftName("");
  };

  const commitDraft = async () => {
    if (!draft || !draftName.trim()) {
      setDraft(null);
      return;
    }
    try {
      if (draft.kind === "folder") await api.folderCreate(draft.parent, draftName.trim());
      else {
        const p = await api.pageCreate(draft.parent, draftName.trim());
        onOpen(p.id);
      }
      setDraft(null);
      setDraftName("");
      await refresh();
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
    if (renaming.kind === "folder") await api.folderRename(renaming.id, renameName.trim());
    else await api.pageRename(renaming.id, renameName.trim());
    setRenaming(null);
    refresh();
  };

  const del = async (kind: "folder" | "page", id: number, name: string) => {
    if (!window.confirm(`删除「${name}」？${kind === "folder" ? "其下所有页面一并删除。" : "会移到回收站，可还原。"}`)) return;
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
    if (!window.confirm(`删除选中的 ${ids.length} 个页面？（移到回收站，可还原）`)) return;
    for (const id of ids) await api.pageDelete(id);
    setPicked(new Set());
    if (sel != null && ids.includes(sel)) set({ sel: null });
    await refresh();
  };

  const onRowDragStart = (e: React.DragEvent, kind: "page" | "folder", id: number) => {
    e.dataTransfer.setData("text/xin-node", kind + ":" + id);
    e.dataTransfer.effectAllowed = "move";
  };

  const onRowDrop = async (e: React.DragEvent, targetFolder: number | null) => {
    e.preventDefault();
    e.stopPropagation();
    setDropTarget(null);
    const raw = e.dataTransfer.getData("text/xin-node");
    if (!raw) return;
    const [kind, idStr] = raw.split(":");
    const id = Number(idStr);
    try {
      if (kind === "page") {
        await api.pageMove(id, targetFolder);
      } else {
        if (targetFolder === id) return;
        await api.folderMove(id, targetFolder);
      }
      set({ expanded: { ...expanded, ...(targetFolder != null ? { [targetFolder]: true } : {}) } });
      await refresh();
    } catch (ex) {
      setErr(String(ex));
    }
  };

  const pageRow = (p: Page, depth: number) => (
    <div
      key={"p" + p.id}
      className={
        "row page" +
        (sel === p.id && view === "editor" ? " active" : "") +
        (picked.has(p.id) ? " picked" : "")
      }
      style={{ paddingLeft: 10 + depth * 14 }}
      draggable={!multi}
      onDragStart={(e) => onRowDragStart(e, "page", p.id)}
      onClick={() => (multi ? togglePick(p.id) : onOpen(p.id))}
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
        <span className="row-name">{p.title || "未命名"}</span>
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
              label: "移到回收站",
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
          placeholder={draft.kind === "folder" ? "文件夹名…" : "页面标题…"}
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

  const folderNode = (f: F, depth: number): ReactNode => {
    const open = !!expanded[f.id];
    const kids = folders.filter((x) => x.parent_id === f.id);
    const kidPages = pages.filter((p) => p.folder_id === f.id);
    return (
      <div key={"f" + f.id}>
        <div
          className={"row folder" + (dropTarget === f.id ? " drop-on" : "")}
          style={{ paddingLeft: 6 + depth * 14 }}
          draggable={!multi}
          onDragStart={(e) => onRowDragStart(e, "folder", f.id)}
          onDragOver={(e) => {
            if (!e.dataTransfer.types.includes("text/xin-node")) return;
            e.preventDefault();
            setDropTarget(f.id);
          }}
          onDragLeave={() => setDropTarget((t) => (t === f.id ? null : t))}
          onDrop={(e) => onRowDrop(e, f.id)}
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
            {draft?.parent === f.id && draftRow(depth + 1)}
          </div>
        )}
      </div>
    );
  };

  const rootPages = pages.filter((p) => p.folder_id === null);
  const wsName = ws ? ws.split(/[\\/]/).filter(Boolean).pop() : "工作区";
  const byTitle = (a: { title: string }, b: { title: string }) =>
    a.title.localeCompare(b.title, "zh-Hans-CN");
  const favPages = favorites.filter((f) => f.kind === "page").sort(byTitle);
  const favDbs = favorites.filter((f) => f.kind === "database").sort(byTitle);

  return (
    <aside className="sidebar">
      {/* workspace card (AppFlowy: SidebarWorkspace / SidebarUser) */}
      <div className="ws-card">
        <span className="ws-avatar">{(wsName ?? "X").slice(0, 1).toUpperCase()}</span>
        <span className="ws-name" title={ws ?? ""}>
          {wsName}
        </span>
        <Dropdown
          label="工作区菜单"
          align="left"
          items={[
            { key: "settings", label: "设置…", icon: <Settings size={13} />, onSelect: onOpenSettings },
            { key: "trash", label: "回收站", icon: <Trash2 size={13} />, onSelect: onOpenTrash },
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

      {/* new page */}
      <button className="side-new" onClick={() => startNewPage(null)}>
        <FilePlus2 size={15} />
        <span>新建页面</span>
      </button>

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
              >
                <Star size={14} className="row-ico star" />
                <span className="row-name">{f.title}</span>
              </div>
            ))}
          </>
        )}

        {/* personal section (AppFlowy: PersonalSectionFolder for local workspaces) */}
        <div className="sec-head sec-head-row">
          <button className="sec-toggle" onClick={() => setPersonal((v) => !v)}>
            {personal ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
            <span>个人</span>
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
            onDragOver={(e) => {
              if (!e.dataTransfer.types.includes("text/xin-node")) return;
              e.preventDefault();
              setDropTarget("root");
            }}
            onDragLeave={() => setDropTarget((t) => (t === "root" ? null : t))}
            onDrop={(e) => onRowDrop(e, null)}
          >
            {folders.filter((f) => f.parent_id === null).map((f) => folderNode(f, 0))}
            {rootPages.map((p) => pageRow(p, 0))}
            {dbs.map((d) => (
              <div
                key={"db" + d.id}
                className={"row db-row" + (selDb === d.id ? " active" : "")}
                style={{ paddingLeft: 10 }}
                onClick={() => onOpenDb(d.id)}
              >
                <Table2 size={15} className="row-ico" />
                <span className="row-name">{d.name}</span>
                <span className="row-count">{d.row_count}</span>
              </div>
            ))}
            {draft?.parent === null && draftRow(0)}
            {folders.length === 0 && pages.length === 0 && dbs.length === 0 && !draft && (
              <div className="tree-empty">还没有页面，点「新建页面」。</div>
            )}
          </div>
        )}
      </div>

      {/* footer: trash | settings (AppFlowy SidebarFooter) */}
      <div className="side-footer">
        <button
          className={"foot-btn" + (view === "trash" ? " on" : "")}
          onClick={onOpenTrash}
          title="回收站"
        >
          <Trash2 size={15} />
          <span>回收站</span>
        </button>
        <span className="foot-sep" />
        <button className="foot-btn" onClick={onOpenSettings} title="设置">
          <Settings size={15} />
          <span>设置</span>
        </button>
        <span className="foot-sep" />
        <button
          className="foot-btn"
          title="打开/切换工作区"
          onClick={() => {
            set({ settingsOpen: true });
          }}
        >
          <FolderOpen size={15} />
        </button>
      </div>
    </aside>
  );
}