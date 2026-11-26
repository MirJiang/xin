import { useCallback, useEffect } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Search, Settings, Sparkles } from "lucide-react";
import { api } from "./api";
import { useApp } from "./store";
import Sidebar from "./components/Sidebar";
import EditorPane from "./components/EditorPane";
import SearchPane from "./components/SearchPane";
import AiPanel from "./components/AiPanel";
import SettingsModal from "./components/SettingsModal";
import DbPane from "./components/DbPane";
import "@blocknote/mantine/style.css";
import "@blocknote/core/fonts/inter.css";

const qc = new QueryClient({ defaultOptions: { queries: { retry: 1, staleTime: 5000 } } });

function Shell() {
  const { ws, sel, selDb, selViewId, view, aiOpen, settingsOpen, query, set } = useApp();

  const refresh = useCallback(async () => {
    const [folders, pages, dbs, config] = await Promise.all([
      api.folderList(),
      api.pageList(),
      api.dbList(),
      api.settingsGet(),
    ]);
    set({ folders, pages, dbs, config });
    return pages;
  }, [set]);

  const boot = useCallback(async () => {
    const w = await api.workspaceGet();
    set({ wsDefault: w.default, wsMissing: w.missing ?? null });
    if (w.missing) {
      // The configured workspace vanished: do not create an empty one silently.
      const config = await api.settingsGet();
      set({
        settingsOpen: true,
        config,
        ws: null,
        folders: [],
        pages: [],
        dbs: [],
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

  const openPage = useCallback(
    async (id: number) => {
      set({ sel: id, selDb: null, view: "editor" });
      qc.invalidateQueries({ queryKey: ["page", id] });
    },
    [set],
  );

  const openDb = useCallback(
    (id: number) => {
      const db = useApp.getState().dbs.find((d) => d.id === id);
      set({
        sel: null,
        selDb: id,
        selViewId: db?.views[0]?.id ?? null,
        view: "editor",
      });
    },
    [set],
  );

  const doSearch = async () => {
    const q = query.trim();
    if (!q) return;
    const results = await api.searchQuery(q, 30);
    set({ results, view: "search" });
  };

  const wsName = ws ? ws.split(/[\\/]/).filter(Boolean).pop() : "…";

  return (
    <div className="shell">
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark" />
          <span className="brand-name">Xin</span>
          <span className="brand-sub" title={ws ?? ""}>
            {wsName}
          </span>
        </div>
        <div className="searchbox">
          <Search size={14} />
          <input
            placeholder="全文搜索（Enter）"
            value={query}
            onChange={(e) => set({ query: e.target.value })}
            onKeyDown={(e) => e.key === "Enter" && doSearch()}
          />
        </div>
        <div className="topbar-actions">
          <button
            className={"icon-btn" + (aiOpen ? " on" : "")}
            title="AI 助手"
            onClick={() => set({ aiOpen: !aiOpen })}
          >
            <Sparkles size={16} />
          </button>
          <button className="icon-btn" title="设置" onClick={() => set({ settingsOpen: true })}>
            <Settings size={16} />
          </button>
        </div>
      </header>
      <div className="body">
        <Sidebar onOpen={openPage} onOpenDb={openDb} />
        <main className="main">
          {view === "search" ? (
            <SearchPane onOpen={openPage} />
          ) : selDb != null ? (
            <DbPane key={selDb + ":" + (selViewId ?? 0)} id={selDb} />
          ) : sel != null ? (
            <EditorPane key={sel} id={sel} />
          ) : (
            <div className="pane-empty">
              左侧新建一个页面开始写；或点右上角 ✨ 让 AI 帮忙。
            </div>
          )}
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