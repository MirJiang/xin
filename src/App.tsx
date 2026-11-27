import { useCallback, useEffect, useRef } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Search } from "lucide-react";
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
import "@blocknote/mantine/style.css";
import "@blocknote/core/fonts/inter.css";

const qc = new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 5000 } } });

function Shell() {
  const { sel, selDb, selViewId, view, aiOpen, settingsOpen, query, set } = useApp();
  const searchRef = useRef<HTMLInputElement>(null);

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
          <div className="searchbar">
            <Search size={14} />
            <input
              ref={searchRef}
              placeholder="搜索页面内容（Enter 搜索 · Ctrl+P 聚焦）"
              value={query}
              onChange={(e) => set({ query: e.target.value })}
              onKeyDown={(e) => e.key === "Enter" && doSearch()}
            />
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