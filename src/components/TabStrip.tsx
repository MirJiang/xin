import { Bot, FileAudio, FileSpreadsheet, FileText, FileVideo, Image as ImageIcon, Table2, X } from "lucide-react";
import type { Database, ExtFile, Page } from "../api";
import { tabKey, type Tab } from "../store";

/**
 * 打开的文档页签条：一个打开的文件一个页签。
 * 页面/数据库的标题从 store 里现取，外部文件取 `ext_file` 的名字，
 * 所以重命名/换名后页签会跟着变。
 */
function extIcon(kind?: string) {
  switch (kind) {
    case "image":
      return <ImageIcon size={13} />;
    case "audio":
      return <FileAudio size={13} />;
    case "video":
      return <FileVideo size={13} />;
    case "office":
      return <FileSpreadsheet size={13} />;
    case "table":
      return <Table2 size={13} />;
    default:
      return <FileText size={13} />;
  }
}

export default function TabStrip({
  tabs,
  pages,
  dbs,
  extFiles,
  extDirty,
  dirtyTabs,
  active,
  onActivate,
  onClose,
  onMenu,
}: {
  tabs: Tab[];
  pages: Page[];
  dbs: Database[];
  extFiles: ExtFile[];
  extDirty: Record<number, boolean>;
  dirtyTabs?: Record<string, boolean>;
  active: Tab | null;
  onActivate: (t: Tab) => void;
  onClose: (t: Tab) => void;
  onMenu?: (t: Tab, e: React.MouseEvent) => void;
}) {
  if (tabs.length === 0) return null;
  const activeKey = active ? tabKey(active) : "";

  return (
    <div className="tabstrip" role="tablist" aria-label="打开的页面" data-tauri-drag-region>
      {tabs.map((t) => {
        const on = tabKey(t) === activeKey;
        const page = t.kind === "page" ? pages.find((p) => p.id === t.id) : undefined;
        const db = t.kind === "db" ? dbs.find((d) => d.id === t.id) : undefined;
        const ext = t.kind === "ext" ? extFiles.find((f) => f.id === t.id) : undefined;
        const title =
          t.kind === "ai"
            ? "AI 助手"
            : page?.title || db?.name || ext?.name || "未命名";
        const dirty =
          (t.kind === "ext" && extDirty[t.id]) || (t.kind !== "ext" && !!dirtyTabs?.[tabKey(t)]);
        const missing = t.kind === "ext" && ext?.missing;
        return (
          <div
            key={tabKey(t)}
            role="tab"
            aria-selected={on}
            title={t.kind === "ai" ? "AI 助手" : ext?.path || title}
            className={"tab" + (on ? " on" : "") + (missing ? " missing" : "") + (dirty ? " dirty" : "")}
            onClick={() => onActivate(t)}
            onContextMenu={(e) => onMenu?.(t, e)}
            onAuxClick={(e) => {
              if (e.button === 1) {
                e.preventDefault();
                onClose(t);
              }
            }}
          >
            <span className="tab-ico">
              {page?.icon ? (
                <span className="tab-emoji">{page.icon}</span>
              ) : t.kind === "ai" ? (
                <Bot size={13} />
              ) : t.kind === "ext" ? (
                extIcon(ext?.kind)
              ) : t.kind === "db" ? (
                <Table2 size={13} />
              ) : (
                <FileText size={13} />
              )}
            </span>
            <span className="tab-name">{title}</span>
            {dirty && <span className="tab-dot" title="未保存" />}
            <button
              className="tab-close"
              title="关闭页签"
              onClick={(e) => {
                e.stopPropagation();
                onClose(t);
              }}
            >
              <X size={12} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
