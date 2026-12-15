//! 搜索弹窗（Ctrl+P / Ctrl+F / 菜单里的搜索都打开它）。
//! 输入即搜（200ms 防抖），↑↓ 选择、Enter 打开命中的页面并定位高亮，Esc 关闭。
import { useEffect, useMemo, useRef, useState } from "react";
import { Clock, FolderSearch, Search, X } from "lucide-react";
import { api, type Hit } from "../api";
import { useApp, openExtTab } from "../store";

const HIST_KEY = "xin.searchHistory";

export default function SearchDialog({ onOpen }: { onOpen: (id: number, highlight?: string) => void }) {
  const set = useApp((s) => s.set);
  const folders = useApp((s) => s.folders);
  const pages = useApp((s) => s.pages);
  const [q, setQ] = useState("");
  const [hits, setHits] = useState<Hit[]>([]);
  const [idx, setIdx] = useState(0);
  const [history, setHistory] = useState<string[]>([]);
  const [onlyFolder, setOnlyFolder] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  // 「仅当前文件夹」：当前页面所在文件夹（含子文件夹）。过滤放在后端做，
  // 这样 limit 截断发生在过滤之后，不会出现“本文件夹有结果却被别处挤掉”。
  const pageById = useMemo(() => new Map(pages.map((p) => [p.id, p])), [pages]);
  const folderSet = useMemo(() => {
    const cur = useApp.getState().sel;
    const p = cur != null ? pageById.get(cur) : undefined;
    const set_ = new Set<number>();
    if (!p || p.folder_id == null) return set_;
    const walk = (fid: number) => {
      set_.add(fid);
      for (const f of folders) if (f.parent_id === fid) walk(f.id);
    };
    walk(p.folder_id);
    return set_;
  }, [folders, pageById]);
  const folderKey = useMemo(
    () => Array.from(folderSet).sort((a, b) => a - b).join(","),
    [folderSet]
  );

  useEffect(() => {
    try {
      setHistory(JSON.parse(localStorage.getItem(HIST_KEY) ?? "[]"));
    } catch {
      setHistory([]);
    }
    const t = window.setTimeout(() => inputRef.current?.focus(), 0);
    return () => window.clearTimeout(t);
  }, []);

  // 输入即搜：防抖 200ms；查询直接扫文件（没有索引要维护），中文单字也能命中。
  useEffect(() => {
    const term = q.trim();
    if (!term) {
      setHits([]);
      setIdx(0);
      return;
    }
    let alive = true;
    const timer = window.setTimeout(async () => {
      try {
        const ids = onlyFolder && folderKey ? folderKey.split(",").map(Number) : undefined;
        const found = await api.searchQuery(term, 30, ids);
        if (alive) {
          setHits(found);
          setIdx(0);
        }
      } catch {
        if (alive) setHits([]);
      }
    }, 200);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [q, onlyFolder, folderKey]);

  const close = () => set({ searchOpen: false });

  const pushHistory = (text: string) => {
    const value = text.trim();
    if (!value) return;
    const next = [value, ...history.filter((h) => h !== value)].slice(0, 10);
    setHistory(next);
    localStorage.setItem(HIST_KEY, JSON.stringify(next));
  };

  // 命中已经在后端按 folder_ids 过滤过（见上面的 effect）。
  const shown = hits;

  const openHit = (h: Hit) => {
    pushHistory(q.trim() || h.title);
    set({ searchOpen: false });
    // 外部文件的命中路由到 ext 页签（索引里用独立 id 空间区分 page / ext）
    if (h.kind === "ext") {
      useApp.setState({ extHighlight: { fileId: h.id, term: q.trim(), line: h.line, nonce: Date.now() } });
      openExtTab(h.id);
      return;
    }
    onOpen(h.id, q.trim() || undefined);
  };

  const onKey = (e: React.KeyboardEvent<HTMLInputElement>) => {
    // 中文输入法确认候选词的 Enter 不算“打开”
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setIdx((i) => Math.min(shown.length - 1, i + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setIdx((i) => Math.max(0, i - 1));
    } else if (e.key === "Enter") {
      e.preventDefault();
      const hit = shown[Math.min(idx, shown.length - 1)];
      if (hit) openHit(hit);
    }
  };

  return (
    <div className="modal-mask search-mask" onClick={close}>
      <div
        className="search-card"
        role="dialog"
        aria-modal="true"
        aria-label="搜索"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="search-input-row">
          <Search size={16} className="searchbar-ico" />
          <input
            ref={inputRef}
            className="search-input"
            placeholder="搜索页面、TXT、日志的标题和关键字…"
            aria-label="搜索页面内容"
            spellCheck={false}
            value={q}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={onKey}
          />
          {q.length > 0 && (
            <button className="searchbar-clear" title="清除" onClick={() => setQ("")}>
              <X size={14} />
            </button>
          )}
          <kbd className="searchbar-kbd">Esc</kbd>
        </div>

        {history.length > 0 && !q && (
          <div className="search-history">
            <Clock size={13} />
            {history.map((h) => (
              <button key={h} className="hist-chip" onClick={() => setQ(h)}>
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

        {q.trim() && (
          <div className="search-head">
            <span>{shown.length} 条结果</span>
            {folderSet.size > 0 && (
              <label className="search-toggle">
                <input
                  type="checkbox"
                  checked={onlyFolder}
                  onChange={(e) => setOnlyFolder(e.target.checked)}
                />
                <FolderSearch size={13} /> 仅当前文件夹
              </label>
            )}
          </div>
        )}

        <div className="search-body">
          {q.trim() && shown.length === 0 && (
            <div className="search-empty">没有命中。换个词试试（支持中文关键字）。</div>
          )}
          {shown.map((h, i) => (
            <button
              key={h.id}
              className={"hit" + (i === idx ? " on" : "")}
              onMouseEnter={() => setIdx(i)}
              onClick={() => openHit(h)}
            >
              <span className="hit-title">{h.title}{h.line ? <span className="hit-line">第 {h.line} 行</span> : null}</span>
              <span className="hit-snippet">{h.snippet}</span>
            </button>
          ))}
        </div>

        <div className="search-foot">↑↓ 选择 · Enter 打开 · Esc 关闭</div>
      </div>
    </div>
  );
}
