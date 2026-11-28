//! 更新入口的共享状态：左下角「有新版本」按钮 + 更新弹窗共用。
//!
//! 流程：启动后静默检查（只有发现新版本时按钮才出现）→ 点按钮弹窗展示更新内容 →
//! 「下载」在弹窗内显示进度 → 下载完成后「重启并安装」由更新助手替换并自动重开。
//! 设置 → 关于 的「检查更新」也走这里，保证只有一份状态。
import { create } from "zustand";
import { api, onUpdateProgress, type StagedUpdate, type UpdateInfo } from "./api";

export type UpdatePhase =
  | "idle"
  | "ready"
  | "downloading"
  | "downloaded"
  | "installing"
  | "error";

type UpdateStore = {
  /** 有可用新版本时非空；左下角按钮据此显示/隐藏 */
  info: UpdateInfo | null;
  phase: UpdatePhase;
  /** 已下载、等待「重启并安装」的包 */
  staged: StagedUpdate | null;
  downloaded: number;
  total: number;
  /** 下载/安装错误，或 dry-run 提示 */
  message: string;
  /** 弹窗是否打开 */
  open: boolean;
  /** 检查一次；失败会抛出（调用方决定是否提示）。返回 null 表示未配置更新源等 */
  check: () => Promise<UpdateInfo>;
  openDialog: () => void;
  closeDialog: () => void;
  startDownload: () => Promise<void>;
  install: () => Promise<void>;
};

/** 下载进度监听只挂一次（关掉弹窗也继续收进度，重新打开能看到当前百分比） */
let progressOff: (() => void) | null = null;

export const useUpdate = create<UpdateStore>((set, get) => ({
  info: null,
  phase: "idle",
  staged: null,
  downloaded: 0,
  total: 0,
  message: "",
  open: false,

  check: async () => {
    const info = await api.updateCheck();
    const cur = get();
    if (!info.available) {
      set({ info: null, phase: "idle", staged: null, open: false, message: "" });
      return info;
    }
    // 正在下载时不要被一次检查打断
    if (cur.phase === "downloading") {
      set({ info });
      return info;
    }
    const keep = !!cur.staged && cur.staged.version === info.latest && cur.phase === "downloaded";
    set({
      info,
      phase: keep ? "downloaded" : "ready",
      staged: keep ? cur.staged : null,
      message: "",
    });
    return info;
  },

  openDialog: () => set({ open: true }),

  closeDialog: () => {
    if (get().phase === "downloading" || get().phase === "installing") return;
    set({ open: false });
  },

  startDownload: async () => {
    const { info, phase } = get();
    if (!info || phase === "downloading" || phase === "installing") return;
    set({ phase: "downloading", downloaded: 0, total: info.size, message: "" });
    if (!progressOff) {
      progressOff = onUpdateProgress((p) => {
        const cur = get();
        if (cur.phase !== "downloading") return;
        set({ downloaded: p.downloaded, total: p.total || cur.total });
      });
    }
    try {
      const staged = await api.updateDownload();
      set({ phase: "downloaded", staged });
    } catch (e) {
      set({ phase: "error", message: String(e) });
    }
  },

  install: async () => {
    const { info, staged, phase } = get();
    // 只安装清单里当前最新的版本；暂存的是旧版本时让后端重新下载。
    const version = staged && staged.version === info?.latest ? staged.version : info?.latest;
    if (!version || phase === "installing") return;
    set({ phase: "installing", message: "" });
    try {
      await api.updateInstall(version);
      // 正常路径下应用会退出，这里只可能来自 dry-run
      set({ phase: "downloaded", message: "dry-run 模式：已下载校验，但未替换文件、未重启" });
    } catch (e) {
      set({ phase: "error", message: String(e) });
    }
  },
}));
