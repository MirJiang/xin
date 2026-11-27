import { useEffect, useState } from "react";
import { Clock, FolderSearch, Search, X } from "lucide-react";
import { useApp } from "../store";

const HIST_KEY = "xin.searchHistory";

export default function SearchPane({ onOpen }: { onOpen: (id: number, highlight?: string) => void }) {
  const { query, results, folders, pages, set } = useApp();
  const [history, setHistory] = useState<string[]>([]);
  const [onlyFolder, setOnlyFolder] = useState(false);

  useEffect(() => {
    try {
      setHistory(JSON.parse(localStorage.getItem(HIST_KEY) ?? "[]"));
    } catch {
      setHistory([]);
    }
  }, []);

  const pushHistory = (q: string) => {
    const next = [q, ...history.filter((h) => h !== q)].slice(0, 10);
    setHistory(next);
    localStorage.setItem(HIST_KEY, JSON.stringify(next));
  };

  // "限定当前文件夹"：只保留选中文档所在文件夹（含子文件夹）里的页面
  const pageById = new Map(pages.map((p) => [p.id, p]));
  const selRoot = (() => {
    const cur = useApp.getState().sel;
    if (!cur) return null;
    const p = pageById.get(cur);
    return p ? p.folder_id : null;
  })();
  const folderSet = new Set<number>();
  if (selRoot != null) {
    const walk = (fid: number) => {
      folderSet.add(fid);
      for (const f of folders) if (f.parent_id === fid) walk(f.id);
    };
    walk(selRoot);
  }
  const shown = onlyFolder && folderSet.size > 0
    ? results.filter((h) => {
        const p = pageById.get(h.id);
        return p?.folder_id != null && folderSet.has(p.folder_id);
      })
    : results;

  return (
    <div className="search-pane">
      <div className="search-head">
        <Search size={16} />
        <span>
          「{query}」的搜索结果 · {shown.length} 条
        </span>
        {folderSet.size > 0 && (
          <label className="search-toggle">
            <input type="checkbox" checked={onlyFolder} onChange={(e) => setOnlyFolder(e.target.checked)} />
            <FolderSearch size={13} /> 仅当前文件夹
          </label>
        )}
      </div>

      {history.length > 0 && (
        <div className="search-history">
          <Clock size={13} />
          {history.map((h) => (
            <button
              key={h}
              className="hist-chip"
              onClick={() => {
                set({ query: h });
                pushHistory(h);
              }}
            >
              {h}
            </button>
          ))}
          <button
            className="hist-clear"
            title="清空历史"
            onClick={() => {
              localStorage.removeItem(HIST_KEY);
              setHistory([]);
            }}
          >
            <X size={12} />
          </button>
        </div>
      )}

      {shown.length === 0 && <div className="pane-empty">没有命中。换个词试试（支持中文 substring）。</div>}
      {shown.map((h) => (
        <button
          key={h.id}
          className="hit"
          onClick={() => {
            pushHistory(query.trim() || h.title);
            onOpen(h.id, query.trim() || undefined);
          }}
        >
          <span className="hit-title">{h.title}</span>
          <span className="hit-snippet">{h.snippet}</span>
        </button>
      ))}
    </div>
  );
}