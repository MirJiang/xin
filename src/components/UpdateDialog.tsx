//! 更新弹窗：展示更新内容（notes），支持取消 / 下载，下载进度就在弹窗内，
//! 下载完成后同一弹窗里出现「重启并安装」。
import { useEffect, useRef } from "react";
import { ArrowUpCircle, X } from "lucide-react";
import { useUpdate } from "../update";

/** MB，一位小数 */
const mb = (n: number) => (n / 1024 / 1024).toFixed(1);

export default function UpdateDialog() {
  const open = useUpdate((s) => s.open);
  const info = useUpdate((s) => s.info);
  const phase = useUpdate((s) => s.phase);
  const staged = useUpdate((s) => s.staged);
  const downloaded = useUpdate((s) => s.downloaded);
  const total = useUpdate((s) => s.total);
  const message = useUpdate((s) => s.message);
  const close = useUpdate((s) => s.closeDialog);
  const startDownload = useUpdate((s) => s.startDownload);
  const install = useUpdate((s) => s.install);
  const primaryRef = useRef<HTMLButtonElement>(null);

  const downloading = phase === "downloading";
  const pct = total > 0 ? Math.min(100, Math.round((downloaded / total) * 100)) : 0;

  useEffect(() => {
    if (!open) return;
    primaryRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      close();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [open, close, phase]);

  if (!open || !info) return null;

  return (
    <div className="modal-mask" onClick={close}>
      <div
        className="upd-card"
        role="dialog"
        aria-modal="true"
        aria-label="软件更新"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="upd-head">
          <div className="upd-title">
            <ArrowUpCircle size={16} />
            <span>
              发现新版本 <b>{info.latest}</b>
            </span>
          </div>
          <button
            className="upd-close"
            aria-label="关闭"
            onClick={close}
            disabled={downloading || phase === "installing"}
          >
            <X size={15} />
          </button>
        </div>

        <div className="upd-sub">
          当前 {info.current} · 更新包 {mb(info.size)} MB
        </div>

        <div className="upd-notes" role="document">
          {info.notes.trim() || "本次更新没有附更新说明。"}
        </div>

        {downloading && (
          <>
            <div
              className="upd-progress"
              role="progressbar"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={pct}
            >
              <div className="upd-progress-fill" style={{ width: `${pct}%` }} />
            </div>
            <div className="upd-status">
              {pct >= 100
                ? "下载完成，正在校验签名并解压…"
                : `正在下载 ${pct}%（${mb(downloaded)} / ${mb(total)} MB）`}
            </div>
          </>
        )}

        {phase === "downloaded" && staged && (
          <div className="upd-status ok">
            已下载 {staged.version}（{mb(staged.size)} MB），点「重启并安装」后应用会关闭并自动重开。
          </div>
        )}

        {phase === "error" && <div className="upd-status err">{message}</div>}

        <div className="upd-actions">
          <button
            className="btn-ghost"
            onClick={close}
            disabled={downloading || phase === "installing"}
          >
            {phase === "downloaded" ? "稍后" : "取消"}
          </button>
          {(phase === "ready" || phase === "error") && (
            <button ref={primaryRef} className="btn-primary" onClick={() => void startDownload()}>
              下载
            </button>
          )}
          {downloading && (
            <button className="btn-primary" disabled>
              下载中 {pct}%
            </button>
          )}
          {phase === "downloaded" && (
            <button ref={primaryRef} className="btn-primary" onClick={() => void install()}>
              重启并安装
            </button>
          )}
          {phase === "installing" && (
            <button className="btn-primary" disabled>
              正在安装…
            </button>
          )}
        </div>

        {message && phase === "downloaded" && <div className="upd-status">{message}</div>}
      </div>
    </div>
  );
}
