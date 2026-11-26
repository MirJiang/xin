import { create } from "zustand";
import type { Config, Folder, Hit, Msg, Page } from "./api";

export type View = "editor" | "search";

interface AppState {
  ws: string | null;
  wsDefault: string;
  folders: Folder[];
  pages: Page[];
  sel: number | null;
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
  insertMd: ((md: string, mode: "append" | "replace") => void) | null;
  set: (p: Partial<AppState>) => void;
  toggle: (id: number) => void;
}

export const useApp = create<AppState>((set) => ({
  ws: null,
  wsDefault: "",
  folders: [],
  pages: [],
  sel: null,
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
  insertMd: null,
  set: (p) => set(p),
  toggle: (id) =>
    set((s) => ({ expanded: { ...s.expanded, [id]: !s.expanded[id] } })),
}));