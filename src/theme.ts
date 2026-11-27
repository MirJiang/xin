/**
 * 主题：浅色 / 深色 / 跟随系统。
 *
 * 只落一个 DOM 属性：`<html data-theme="light|dark">`；颜色全部由 app.css 的变量表接管。
 * 界面不用强调色（墨色即强调），所以这里没有配色选择。
 * index.html 有一小段预渲染脚本，避免深色下先闪一下白。
 */

import { useSyncExternalStore } from "react";

export type ThemeMode = "light" | "dark" | "system";
export type Resolved = "light" | "dark";

export const THEME_MODES: { mode: ThemeMode; label: string }[] = [
  { mode: "light", label: "浅色" },
  { mode: "dark", label: "深色" },
  { mode: "system", label: "跟随系统" },
];

const THEME_KEY = "xin.theme";
const DARK_MQ = "(prefers-color-scheme: dark)";

export function isThemeMode(v: unknown): v is ThemeMode {
  return v === "light" || v === "dark" || v === "system";
}

function readStore(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStore(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* 隐私模式写不进去也不影响当前渲染 */
  }
}

export function savedTheme(): ThemeMode {
  const v = readStore(THEME_KEY);
  return isThemeMode(v) ? v : "system";
}

function systemPrefersDark(): boolean {
  return typeof matchMedia === "function" && matchMedia(DARK_MQ).matches;
}

export function resolveTheme(mode: ThemeMode): Resolved {
  if (mode === "system") return systemPrefersDark() ? "dark" : "light";
  return mode;
}

/* ---------- 外部 store：主题状态 ---------- */

export interface ThemeState {
  mode: ThemeMode;
  theme: Resolved;
}

let state: ThemeState = {
  mode: savedTheme(),
  theme: resolveTheme(savedTheme()),
};

const listeners = new Set<() => void>();

function emit() {
  for (const fn of listeners) fn();
}

function subscribe(fn: () => void) {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

export function themeState(): ThemeState {
  return state;
}

/** 主题状态；组件需要跟着变（BlockNote theme、设置里的分段控件）时用它。 */
export function useThemeState(): ThemeState {
  return useSyncExternalStore(subscribe, themeState, themeState);
}

/** 把当前选择写到 <html data-theme color-scheme>。 */
export function applyTheme(mode: ThemeMode = savedTheme()) {
  const theme = resolveTheme(mode);
  const root = document.documentElement;
  root.dataset.theme = theme;
  root.style.colorScheme = theme;
  state = { mode, theme };
  emit();
}

export function setThemeMode(mode: ThemeMode) {
  writeStore(THEME_KEY, mode);
  applyTheme(mode);
}

/** 跟随系统时，系统切换深浅色要实时跟上。返回取消订阅。 */
export function watchSystemTheme(): () => void {
  if (typeof matchMedia !== "function") return () => {};
  const mq = matchMedia(DARK_MQ);
  const onChange = () => {
    if (state.mode === "system") applyTheme("system");
  };
  mq.addEventListener("change", onChange);
  return () => mq.removeEventListener("change", onChange);
}
