//! 更新入口的共享状态：左下角「有新版本」按钮 + 更新弹窗共用。
//!
//! 流程：启动后静默检查（只有发现新版本时按钮才出现）→ 之后每 30 分钟自动再查一次，
//! 窗口重新获得焦点时也补一次（5 分钟内只补一次）→ 点按钮弹窗展示更新内容 →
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
  /** 上次检查成功的时间（毫秒），0 = 还没查过 */
  checkedAt: number;
  /** 检查一次；失败会抛出（调用方决定是否提示）。返回 null 表示未配置更新源等 */
  check: () => Promise<UpdateInfo>;
  openDialog: () => void;
  closeDialog: () => void;
  startDownload: () => Promise<void>;
  install: () => Promise<void>;
};

/** 自动检查节奏：启动后一次，之后定时一次；焦点回来自查一次但不会太频繁。 */
const FIRST_CHECK_MS = 8_000;
const PERIODIC_MS = 30 * 60_000;
const FOCUS_GAP_MS = 5 * 60_000;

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
  checkedAt: 0,

  check: async () => {
    const info = await api.updateCheck();
    const cur = get();
    set({ checkedAt: Date.now() });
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

/**
 * 后台自动检查：启动 8 秒后一次、之后每 30 分钟一次，窗口重新获得焦点时补一次
 * （5 分钟内只补一次）。以前只在启动时查一次，所以刚发版时开着 App 也不会自己发现
 * 新版本，必须点「检查更新」——这就是"升级检测有点慢"的原因。
 * 返回清理函数。
 */
export function startUpdateWatcher(): () => void {
  let stopped = false;

  const silentCheck = () => {
    if (stopped || document.visibilityState !== "visible") return;
    const s = useUpdate.getState();
    // 正在下载/安装时别插一脚
    if (s.phase === "downloading" || s.phase === "installing") return;
    void s.check().catch(() => {
      /* 没配更新源 / 离线：保持安静 */
    });
  };

  const first = window.setTimeout(silentCheck, FIRST_CHECK_MS);
  const periodic = window.setInterval(silentCheck, PERIODIC_MS);

  const onFocus = () => {
    if (Date.now() - useUpdate.getState().checkedAt < FOCUS_GAP_MS) return;
    silentCheck();
  };
  window.addEventListener("focus", onFocus);

  // 切回前台（含最小化恢复）也顺手查一次
  const onVisible = () => {
    if (document.visibilityState === "visible") onFocus();
  };
  document.addEventListener("visibilitychange", onVisible);

  return () => {
    stopped = true;
    window.clearTimeout(first);
    window.clearInterval(periodic);
    window.removeEventListener("focus", onFocus);
    document.removeEventListener("visibilitychange", onVisible);
  };
}
