import type { ReactNode } from "react";
import {
  ChevronDown,
  ChevronRight,
  Copy,
  EyeOff,
  FileAudio,
  FileSpreadsheet,
  FileText,
  FileVideo,
  Folder,
  Image as ImageIcon,
  Table2,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import { confirmDialog } from "../confirm";
import { ctxSep, openContextMenu, type CtxEntry } from "../contextmenu";
import { removeVault, reloadVaultDir, toggleVaultDir, useApp } from "../store";
import { copyText as copyString } from "../clipboard";

/** `C:/a/b/c.md` → `C:/a/b`（Windows/Unix 都能用） */
function parentOf(path: string): string {
  const norm = path.replace(/\\/g, "/").replace(/\/+$/, "");
  const i = norm.lastIndexOf("/");
  return i > 0 ? norm.slice(0, i) : norm;
}

/**
 * 接入的文件夹（轻量 vault）的树。
 * 只按需加载：展开一个目录才列它的直接子项；点文件才真正 `ext_adopt`（不复制）。
 */
function fileIcon(kind: string) {
  switch (kind) {
    case "image":
      return <ImageIcon size={14} />;
    case "audio":
      return <FileAudio size={14} />;
    case "video":
      return <FileVideo size={14} />;
    case "office":
      return <FileSpreadsheet size={14} />;
    case "table":
      return <Table2 size={14} />;
    default:
      return <FileText size={14} />;
  }
}

export default function VaultTree({ onOpenFile }: { onOpenFile: (path: string) => void }) {
  const vaults = useApp((s) => s.vaults);
  const children = useApp((s) => s.vaultChildren);
  const open = useApp((s) => s.vaultOpen);

  const dirMenu = (path: string, name: string, folderId?: number): CtxEntry[] => [
    {
      key: "refresh",
      label: "刷新",
      icon: <ChevronRight size={13} />,
      onSelect: () => void reloadVaultDir(path),
    },
    ...(folderId != null
      ? ([
          ctxSep,
          {
            key: "remove",
            label: "移除（不删文件）",
            icon: <EyeOff size={13} />,
            onSelect: async () => {
              if (!(await confirmDialog(`不再把「${name}」接进来？\n里面的文件不会被动。`))) return;
              await removeVault(folderId, path);
            },
          },
        ] as CtxEntry[])
      : []),
    {
      key: "delete",
      label: folderId != null ? "删除整个文件夹（移到回收站）" : "删除文件夹（移到回收站）",
      icon: <Trash2 size={13} />,
      danger: true,
      onSelect: async () => {
        if (
          !(await confirmDialog(
            `把「${name}」整个移到回收站？\n\n${path}\n\n文件夹里的东西都会进回收站（可从回收站恢复）。`,
          ))
        )
          return;
        try {
          await api.vaultDelete(path);
          if (folderId != null) await removeVault(folderId, path);
          else await reloadVaultDir(parentOf(path));
        } catch (e) {
          await confirmDialog(`删除失败：${String(e)}`);
        }
      },
    },
  ];

  /** 文件行菜单：外来文件，只能删（"移除"是给已接入记录用的，这里没有记录） */
  const fileMenu = (path: string, name: string): CtxEntry[] => [
    { key: "open", label: "打开", icon: <FileText size={13} />, onSelect: () => onOpenFile(path) },
    { key: "copy", label: "复制路径", icon: <Copy size={13} />, onSelect: () => void copyString(path) },
    ctxSep,
    {
      key: "delete",
      label: "删除（移到回收站）",
      icon: <Trash2 size={13} />,
      danger: true,
      onSelect: async () => {
        if (!(await confirmDialog(`把「${name}」移到回收站？\n\n${path}\n\n可从回收站恢复。`))) return;
        try {
          await api.vaultDelete(path);
          await reloadVaultDir(parentOf(path));
        } catch (e) {
          await confirmDialog(`删除失败：${String(e)}`);
        }
      },
    },
  ];

  const renderDir = (path: string, name: string, depth: number, folderId?: number): ReactNode => {
    const isOpen = !!open[path];
    const kids = children[path];
    return (
      <div key={"v" + path}>
        <div
          className={"row vault-row" + (isOpen ? " open" : "")}
          style={{ paddingLeft: 6 + depth * 14 }}
          title={path}
          onClick={() => void toggleVaultDir(path)}
          onContextMenu={(e) => openContextMenu(e, dirMenu(path, name, folderId))}
        >
          {isOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          <Folder size={14} className="row-ico folder-ico" />
          <span className="row-name">{name}</span>
        </div>
        {isOpen && kids && (
          <>
            {kids.dirs.map((d) => renderDir(d.path, d.name, depth + 1))}
            {kids.files.map((f) => (
              <div
                key={"f" + f.path}
                className="row ext-row vault-file"
                style={{ paddingLeft: 10 + (depth + 1) * 14 }}
                title={f.path}
                onClick={() => onOpenFile(f.path)}
                onContextMenu={(e) => openContextMenu(e, fileMenu(f.path, f.name))}
              >
                <span className="row-ico">{fileIcon(f.kind)}</span>
                <span className="row-name">{f.name}</span>
              </div>
            ))}
            {kids.truncated && <div className="side-hint">目录较大，只列出了一部分</div>}
            {!kids.dirs.length && !kids.files.length && <div className="side-hint">空目录</div>}
          </>
        )}
      </div>
    );
  };

  return (
    <>
      {vaults.map((v) =>
        v.missing ? (
          <div key={"mv" + v.id} className="row ext-row missing" title={v.path} onClick={() => void removeVault(v.id, v.path)}>
            <span className="row-ico">
              <Folder size={14} />
            </span>
            <span className="row-name">{v.name}</span>
            <span className="ext-badge">缺失</span>
          </div>
        ) : (
          renderDir(v.path, v.name, 0, v.id)
        ),
      )}
    </>
  );
}
