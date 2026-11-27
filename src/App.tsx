import { useCallback, useEffect, useRef, useState } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Search, X } from "lucide-react";
import { api } from "./api";
import { useApp } from "./store";
import Sidebar from "./components/Sidebar";
import TopBar from "./components/TopBar";
import EditorPane from "./components/EditorPane";
import SearchPane from "./components/SearchPane";
import TrashPane from "./components/TrashPane";
import AiPanel from "./components/AiPanel";
import SettingsModal from "./components/SettingsModal";
import DbPane from "./components/DbPane";
import DueBanner from "./components/DueBanner";
import { ConfirmHost } from "./confirm";
import "@blocknote/mantine/style.css";
import "@blocknote/core/fonts/inter.css";

const qc = new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 5000 } } });

function Shell() {
  const { sel, selDb, selViewId, view, aiOpen, settingsOpen, query, set } = useApp();
  const searchRef = useRef<HTMLInputElement>(null);
  const [searchFocus, setSearchFocus] = useState(false);

  const refresh = useCallback(async () => {
    const [folders, pages, dbs, favorites, config] = await Promise.all([
      api.folderList(),
      api.pageList(),
      api.dbList(),
      api.favoritesList(),
      api.settingsGet(),
    ]);
    set({ folders, pages, dbs, favorites, config });
    return pages;
  }, [set]);

  const boot = useCallback(async () => {
    const w = await api.workspaceGet();
    set({ wsDefault: w.default, wsMissing: w.missing ?? null });
    if (w.missing) {
      const config = await api.settingsGet();
      set({
        settingsOpen: true,
        config,
        ws: null,
        folders: [],
        pages: [],
        dbs: [],
        favorites: [],
        sel: null,
        selDb: null,
      });
      return;
    }
    if (!w.path) await api.workspaceOpen(w.default);
    const pages = await refresh();
    const cur = useApp.getState().sel;
    if (cur == null && pages.length > 0) set({ sel: pages[0].id });
    set({ ws: (await api.workspaceGet()).path });
  }, [refresh, set]);

  useEffect(() => {
    boot();
  }, [boot]);

  // Ctrl+P focuses the search box (AppFlowy opens its command palette)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") {
        e.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  const openPage = useCallback(
    async (id: number, highlight?: string) => {
      set({
        sel: id,
        selDb: null,
        view: "editor",
        highlight: highlight ? { pageId: id, term: highlight } : null,
      });
      qc.invalidateQueries({ queryKey: ["page", id] });
    },
    [set],
  );

  const openDb = useCallback(
    (id: number) => {
      const db = useApp.getState().dbs.find((d) => d.id === id);
      set({ sel: null, selDb: id, selViewId: db?.views[0]?.id ?? null, view: "editor" });
    },
    [set],
  );

  const focusSearch = useCallback(() => {
    searchRef.current?.focus();
    searchRef.current?.select();
  }, []);

  const doSearch = async () => {
    const q = query.trim();
    if (!q) return;
    const results = await api.searchQuery(q, 30);
    set({ results, view: "search" });
  };

  const clearSearch = useCallback(() => {
    set({ query: "" });
    if (useApp.getState().view === "search") set({ view: "editor" });
  }, [set]);

  const onSearchKey = (e: React.KeyboardEvent<HTMLInputElement>) => {
    // 中文输入法确认候选词的 Enter 不算“搜索”，否则会拿半截拼音去搜
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter") {
      e.preventDefault();
      doSearch();
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (query) clearSearch();
      else searchRef.current?.blur();
    }
  };

  return (
    <div className="shell">
      <div className="body">
        <Sidebar
          onOpen={openPage}
          onOpenDb={openDb}
          onOpenTrash={() => set({ view: "trash", sel: null, selDb: null })}
          onOpenSettings={() => set({ settingsOpen: true })}
          onSearch={focusSearch}
        />
        <main className="main">
          <TopBar onRefresh={refresh} />
          <div
            className={
              "searchbar" +
              (searchFocus ? " focus" : "") +
              (view === "search" ? " active" : "")
            }
          >
            <Search size={15} className="searchbar-ico" />
            <input
              ref={searchRef}
              placeholder="搜索页面内容"
              value={query}
              aria-label="搜索页面内容"
              spellCheck={false}
              onChange={(e) => set({ query: e.target.value })}
              onFocus={() => setSearchFocus(true)}
              onBlur={() => setSearchFocus(false)}
              onKeyDown={onSearchKey}
            />
            <span className="searchbar-slot">
              {query.length > 0 && (
                <button
                  className="searchbar-clear"
                  title="清除（Esc）"
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={clearSearch}
                >
                  <X size={14} />
                </button>
              )}
              <kbd className="searchbar-kbd">{query.trim() ? "Enter" : "Ctrl P"}</kbd>
            </span>
          </div>
          <DueBanner onOpen={openDb} />
          <div className="content">
            {view === "trash" ? (
              <TrashPane onChanged={refresh} />
            ) : view === "search" ? (
              <SearchPane onOpen={openPage} />
            ) : selDb != null ? (
              <DbPane key={selDb + ":" + (selViewId ?? 0)} id={selDb} />
            ) : sel != null ? (
              <EditorPane key={sel} id={sel} />
            ) : (
              <div className="pane-empty">左侧新建一个页面开始写；或点右上角 ✨ 让 AI 帮忙。</div>
            )}
          </div>
        </main>
        {aiOpen && <AiPanel />}
      </div>
      {settingsOpen && <SettingsModal onWorkspace={boot} />}
      <ConfirmHost />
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