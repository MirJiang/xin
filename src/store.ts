import { create } from "zustand";
import type { Config, Database, Folder, Hit, Msg, Page, TrashItem } from "./api";

export type View = "editor" | "search" | "trash";

interface AppState {
  ws: string | null;
  wsDefault: string;
  wsMissing: string | null;
  folders: Folder[];
  pages: Page[];
  dbs: Database[];
  favorites: TrashItem[];
  sel: number | null;
  selDb: number | null;
  selViewId: number | null;
  expanded: Record<number, boolean>;
  view: View;
  query: string;
  results: Hit[];
  aiOpen: boolean;
  chat: Msg[];
  streaming: boolean;
  settingsOpen: boolean;
  config: Config | null;
  saveState: "idle" | "saving" | "saved";
  lastTask: string | null;
  /** Opened from search: scroll to / flash this term once the page is rendered. */
  highlight: { pageId: number; term: string } | null;
  insertMd: ((md: string, mode: "append" | "replace") => void) | null;
  set: (p: Partial<AppState>) => void;
  toggle: (id: number) => void;
}

export const useApp = create<AppState>((set) => ({  ws: null,
  wsDefault: "",
  wsMissing: null,
  folders: [],
  pages: [],
  dbs: [],
  favorites: [],
  sel: null,
  selDb: null,
  selViewId: null,
  expanded: {},
  view: "editor",
  query: "",
  results: [],
  aiOpen: false,
  chat: [],
  streaming: false,
  settingsOpen: false,
  config: null,
  saveState: "idle",
  lastTask: null,
  highlight: null,
  insertMd: null,
  set: (p) => set(p),
  toggle: (id) =>
    set((s) => ({ expanded: { ...s.expanded, [id]: !s.expanded[id] } })),
}));
// Dev-only handle so the CDP test route can inspect state (stripped from prod builds).
if (import.meta.env.DEV && typeof window !== "undefined") {
  (window as unknown as { __xin?: typeof useApp }).__xin = useApp;
}
