import { useMemo, useRef, useState } from "react";
import { ChevronRight, MoreHorizontal, Share2, Sparkles, Star } from "lucide-react";
import { api } from "../api";
import type { Page } from "../api";
import { useApp } from "../store";
import Dropdown from "./Dropdown";
import EmojiPicker from "./EmojiPicker";
import { confirmDialog, promptDialog } from "../confirm";

/** Top bar: breadcrumb (workspace / folder chain / page) + page actions, AppFlowy-style. */
export default function TopBar({ onRefresh }: { onRefresh: () => void }) {
  const { folders, pages, sel, selDb, dbs, view, set, ws, aiOpen } = useApp();
  const [picker, setPicker] = useState<{ x: number; y: number } | null>(null);
  const iconRef = useRef<HTMLButtonElement>(null);

  const page: Page | undefined = useMemo(
    () => (sel != null ? pages.find((p) => p.id === sel) : undefined),
    [pages, sel],
  );
  const db = useMemo(() => (selDb != null ? dbs.find((d) => d.id === selDb) : undefined), [dbs, selDb]);

  const chain = useMemo(() => {
    if (!page) return [];
    const out: string[] = [];
    let fid = page.folder_id;
    while (fid != null) {
      const f = folders.find((x) => x.id === fid);
      if (!f) break;
      out.unshift(f.name);
      fid = f.parent_id;
    }
    return out;
  }, [page, folders]);

  const wsName = ws ? ws.split(/[\\/]/).filter(Boolean).pop() ?? "" : "";
  const title = page?.title || db?.name || (view === "trash" ? "回收站" : view === "search" ? "搜索" : "");

  const rename = async () => {
    if (page) {
      const next = await promptDialog("重命名页面", page.title);
      if (next && next.trim()) {
        await api.pageRename(page.id, next.trim());
        onRefresh();
      }
    } else if (db) {
      const next = await promptDialog("重命名数据库", db.name);
      if (next && next.trim()) await api.dbRename(db.id, next.trim());
      onRefresh();
    }
  };

  const copyLink = async () => {
    const link = page ? `xin://page/${page.id}` : db ? `xin://database/${db.id}` : "";
    if (link) await navigator.clipboard.writeText(link);
  };

  const remove = async () => {
    if (page) {
      if (!(await confirmDialog(`把「${page.title}」移到回收站？`))) return;
      await api.pageDelete(page.id);
      set({ sel: null });
    } else if (db) {
      if (!(await confirmDialog(`把「${db.name}」移到回收站？`))) return;
      await api.dbDelete(db.id);
      set({ selDb: null });
    }
    onRefresh();
  };

  const toggleFav = async () => {
    if (page) await api.pageSetFavorite(page.id, !page.favorite);
    else if (db) await api.dbSetFavorite(db.id, !db.favorite);
    onRefresh();
  };

  const fav = page?.favorite ?? db?.favorite ?? false;

  return (
    <header className="topbar">
      <div className="crumb">
        <span className="crumb-ws" title={ws ?? ""}>
          {wsName}
        </span>
        {chain.map((c) => (
          <span key={c} className="crumb-part">
            <ChevronRight size={13} className="crumb-sep" />
            {c}
          </span>
        ))}
        {(page || db) && (
          <span className="crumb-part crumb-cur">
            <ChevronRight size={13} className="crumb-sep" />
            {page && (
              <button
                ref={iconRef}
                className="page-icon"
                title="设置页面图标"
                onClick={() =>
                  setPicker({
                    x: iconRef.current?.getBoundingClientRect().left ?? 80,
                    y: (iconRef.current?.getBoundingClientRect().bottom ?? 60) + 6,
                  })
                }
              >
                {page.icon ?? "＋"}
              </button>
            )}
            {title}
          </span>
        )}
        {!page && !db && title && (
          <span className="crumb-part crumb-cur">
            <ChevronRight size={13} className="crumb-sep" />
            {title}
          </span>
        )}
      </div>

      <div className="topbar-actions">
        <button
          className={"icon-btn" + (aiOpen ? " on" : "")}
          title="AI 助手"
          onClick={() => set({ aiOpen: !aiOpen })}
        >
          <Sparkles size={16} />
        </button>
        {(page || db) && (
          <button
            className={"icon-btn" + (fav ? " on" : "")}
            title={fav ? "取消收藏" : "收藏"}
            onClick={toggleFav}
          >
            <Star size={16} fill={fav ? "currentColor" : "none"} />
          </button>
        )}
        {(page || db) && (
          <button className="icon-btn" title="分享（本地单用户，暂不实现协作）" disabled>
            <Share2 size={16} />
          </button>
        )}
        {(page || db) && (
          <Dropdown
            label="页面操作"
            align="right"
            trigger={<MoreHorizontal size={16} />}
            items={[
              { key: "ren", label: "重命名", onSelect: rename },
              { key: "link", label: "复制链接", onSelect: copyLink },
              { key: "del", label: "移到回收站", danger: true, onSelect: remove },
            ]}
          />
        )}
      </div>

      {picker && page && (
        <EmojiPicker
          icon={page.icon}
          anchor={picker}
          onClose={() => setPicker(null)}
          onPick={async (emoji) => {
            setPicker(null);
            await api.pageSetIcon(page.id, emoji);
            onRefresh();
          }}
        />
      )}
    </header>
  );
}