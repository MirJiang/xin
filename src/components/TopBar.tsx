import { useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ArrowUpCircle, Bot, Minus, Settings, Square, X } from "lucide-react";
import { api } from "../api";
import type { Page } from "../api";
import { useApp, openAiTab } from "../store";
import { useUpdate } from "../update";
import EmojiPicker from "./EmojiPicker";

/**
 * 顶栏：左边是打开的文档页签（`children`），右边是 AI / 更新 / 设置 + 自绘窗口按钮。
 *
 * 页面级的收藏、分享、⋯ 菜单都撤了：
 * - 收藏在内容页里（编辑器状态条 / 数据库工具栏，和「＋、删除」放一起）；
 * - 重命名 / 复制链接 / 删除走右键菜单。
 */
export default function TopBar({
  onRefresh,
  children,
}: {
  onRefresh: () => void;
  children?: ReactNode;
}) {
  const { pages, sel, view, set, tabs } = useApp();
  const [picker, setPicker] = useState<{ x: number; y: number } | null>(null);
  const iconRef = useRef<HTMLButtonElement>(null);

  const updateInfo = useUpdate((s) => s.info);
  const updatePhase = useUpdate((s) => s.phase);
  const updatePct = useUpdate((s) =>
    s.total > 0 ? Math.min(100, Math.round((s.downloaded / s.total) * 100)) : 0
  );
  const openUpdate = useUpdate((s) => s.openDialog);

  // 设置是独立内容页：页面图标不出现
  const inSettings = view === "settings";
  const aiActive =
    view === "editor" &&
    sel == null &&
    tabs.some((t) => t.kind === "ai");
  const page: Page | undefined = useMemo(
    () => (!inSettings && sel != null ? pages.find((p) => p.id === sel) : undefined),
    [inSettings, pages, sel],
  );

  const updateLabel =
    updatePhase === "downloading"
      ? `${updatePct}%`
      : updatePhase === "downloaded"
        ? "待重启"
        : (updateInfo?.latest ?? "");

  // 无边框窗口：拖动由 data-tauri-drag-region 负责，双击标题区切换最大化
  const onHeaderDoubleClick = (e: React.MouseEvent) => {
    if ((e.target as HTMLElement).closest("button, input, .dd, .page-icon")) return;
    void getCurrentWindow().toggleMaximize();
  };

  return (
    <header className="topbar" data-tauri-drag-region onDoubleClick={onHeaderDoubleClick}>
      {/* 页签占据了原来面包屑的位置；空白处仍可拖动窗口 */}
      <div className="topbar-tabs" data-tauri-drag-region>
        {children}
      </div>

      <div className="topbar-actions" data-tauri-drag-region>
        {page && (
          <button
            ref={iconRef}
            className="page-icon topbar-icon"
            title="设置页面图标"
            onClick={() =>
              setPicker({
                x: iconRef.current?.getBoundingClientRect().left ?? 80,
                y: (iconRef.current?.getBoundingClientRect().bottom ?? 60) + 6,
              })
            }
          >
            {page.icon ?? "＋"}
          </button>
        )}

        <button
          className={"icon-btn" + (aiActive ? " on" : "")}
          title="AI 助手"
          onClick={openAiTab}
        >
          <Bot size={16} />
        </button>

        {updateInfo && (
          <button
            className={"icon-btn upd-top" + (updatePhase === "downloaded" ? " on" : "")}
            title={`发现新版本 ${updateInfo.latest}，点击查看更新内容`}
            onClick={openUpdate}
          >
            <ArrowUpCircle size={16} />
            <span className="upd-top-label">{updateLabel}</span>
          </button>
        )}

        <button
          className={"icon-btn" + (inSettings ? " on" : "")}
          title="设置"
          onClick={() => set({ view: "settings" })}
        >
          <Settings size={16} />
        </button>

        {/* 自绘窗口按钮（无边框模式，没有系统标题栏） */}
        <span className="win-ctl">
          <button
            className="win-btn"
            title="最小化"
            onClick={() => void getCurrentWindow().minimize()}
          >
            <Minus size={15} />
          </button>
          <button
            className="win-btn"
            title="最大化 / 还原"
            onClick={() => void getCurrentWindow().toggleMaximize()}
          >
            <Square size={11} />
          </button>
          <button
            className="win-btn close"
            title="关闭"
            onClick={() => void getCurrentWindow().close()}
          >
            <X size={15} />
          </button>
        </span>
      </div>

      {picker && page && (
        <EmojiPicker
          icon={page.icon}
          anchor={picker}
          onClose={() => setPicker(null)}
          onPick={async (emoji) => {
            setPicker(null);
            await api.pageSetIcon(page.id, emoji);
            onRefresh();
          }}
        />
      )}
    </header>
  );
}
