import { useState } from "react";
import type { ReactNode } from "react";
import {
  ChevronDown,
  ChevronRight,
  FilePlus2,
  FileText,
  Folder,
  FolderPlus,
  Pencil,
  Table2,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import type { Folder as F, Page } from "../api";
import { useApp } from "../store";

type Draft = { kind: "folder" | "page"; parent: number | null } | null;

export default function Sidebar({ onOpen, onOpenDb }: { onOpen: (id: number) => void; onOpenDb: (id: number) => void }) {
  const { folders, pages, sel, expanded, toggle, set, dbs, selDb } = useApp();
  const [draft, setDraft] = useState<Draft>(null);
  const [draftName, setDraftName] = useState("");
  const [renaming, setRenaming] = useState<{ kind: "folder" | "page"; id: number } | null>(null);
  const [renameName, setRenameName] = useState("");

  const refresh = async () => {
    const [folders, pages, dbs] = await Promise.all([
      api.folderList(),
      api.pageList(),
      api.dbList(),
    ]);
    const cur = useApp.getState().sel;
    const patch: Partial<ReturnType<typeof useApp.getState>> = { folders, pages, dbs };
    if (cur != null && !pages.some((p) => p.id === cur)) {
      patch.sel = pages[0]?.id ?? null;
    }
    set(patch);
  };

  const commitDraft = async () => {
    if (!draft || !draftName.trim()) {
      setDraft(null);
      return;
    }
    if (draft.kind === "folder") await api.folderCreate(draft.parent, draftName.trim());
    else {
      const p = await api.pageCreate(draft.parent, draftName.trim());
      onOpen(p.id);
    }
    setDraft(null);
    setDraftName("");
    refresh();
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
    if (!window.confirm(`删除「${name}」？${kind === "folder" ? "其下所有页面一并删除。" : ""}`)) return;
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

  const pageRow = (p: Page, depth: number) => (
    <div
      key={"p" + p.id}
      className={"row page" + (sel === p.id ? " active" : "")}
      style={{ paddingLeft: 10 + depth * 14 }}
      onClick={() => onOpen(p.id)}
    >
      <FileText size={15} className="row-ico" />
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
        <span className="row-name">{p.title}</span>
      )}
      <span className="row-actions" onClick={(e) => e.stopPropagation()}>
        <button title="重命名" onClick={() => startRename("page", p.id, p.title)}>
          <Pencil size={13} />
        </button>
        <button title="删除" onClick={() => del("page", p.id, p.title)}>
          <Trash2 size={13} />
        </button>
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

  const folderNode = (f: F, depth: number): ReactNode => {
    const open = !!expanded[f.id];
    const kids = folders.filter((x) => x.parent_id === f.id);
    const kidPages = pages.filter((p) => p.folder_id === f.id);
    return (
      <div key={"f" + f.id}>
        <div className="row folder" style={{ paddingLeft: 6 + depth * 14 }}>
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
            <button title="新建页面" onClick={() => { set({ expanded: { ...expanded, [f.id]: true } }); setDraft({ kind: "page", parent: f.id }); setDraftName(""); }}>
              <FilePlus2 size={13} />
            </button>
            <button title="新建子文件夹" onClick={() => { set({ expanded: { ...expanded, [f.id]: true } }); setDraft({ kind: "folder", parent: f.id }); setDraftName(""); }}>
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

  return (
    <aside className="sidebar">
      <div className="side-head">
        <span>页面</span>
        <span className="side-head-actions">
          <button title="新建根文件夹" onClick={() => { setDraft({ kind: "folder", parent: null }); setDraftName(""); }}>
            <FolderPlus size={15} />
          </button>
          <button title="新建根页面" onClick={() => { setDraft({ kind: "page", parent: null }); setDraftName(""); }}>
            <FilePlus2 size={15} />
          </button>
        </span>
      </div>
      <div className="tree">
        {folders.filter((f) => f.parent_id === null).map((f) => folderNode(f, 0))}
        {rootPages.map((p) => pageRow(p, 0))}
        {draft?.parent === null && draftRow(0)}
        {folders.length === 0 && pages.length === 0 && !draft && (
          <div className="tree-empty">还没有页面，点右上角 ＋ 新建。</div>
        )}
      </div>
      <div className="side-head db-head">
        <span>数据库</span>
        <span className="side-head-actions">
          <button
            title="新建数据库"
            onClick={async () => {
              const name = window.prompt("数据库名称", "新数据库");
              if (!name) return;
              const d = await api.dbCreate(name);
              await refresh();
              onOpenDb(d.id);
            }}
          >
            <Table2 size={15} />
          </button>
        </span>
      </div>
      <div className="tree db-tree">
        {dbs.map((d) => (
          <div
            key={"db" + d.id}
            className={"row db-row" + (selDb === d.id ? " active" : "")}
            onClick={() => onOpenDb(d.id)}
          >
            <Table2 size={15} className="row-ico" />
            <span className="row-name">{d.name}</span>
            <span className="row-count">{d.row_count}</span>
          </div>
        ))}
        {dbs.length === 0 && <div className="tree-empty">没有数据库。</div>}
      </div>
    </aside>
  );
}