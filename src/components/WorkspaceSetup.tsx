import { useState } from "react";
import { FolderOpen, Loader2 } from "lucide-react";
import { api } from "../api";
import { useApp } from "../store";

/**
 * 首次启动：先让用户选工作区目录，而不是悄悄用默认目录建一个。
 * 复用确认框的样式（`.modal-mask` / `.confirm-card` / `.confirm-actions`），保持一致。
 */
export default function WorkspaceSetup({ onDone }: { onDone: () => Promise<void> }) {
  const wsDefault = useApp((s) => s.wsDefault);
  const [busy, setBusy] = useState<"pick" | "default" | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const open = async (path: string) => {
    try {
      await api.workspaceOpen(path);
      await onDone();
    } catch (e) {
      setErr(String(e));
    } finally {
      setBusy(null);
    }
  };

  const pick = async () => {
    setBusy("pick");
    setErr(null);
    try {
      // 优先用系统文件夹对话框；拿不到（无对话框环境）就退回手输
      let dir: string | null = null;
      try {
        dir = await api.vaultPick();
      } catch {
        const { promptDialog } = await import("../confirm");
        dir = await promptDialog("粘贴工作区文件夹的完整路径", wsDefault);
      }
      if (!dir) {
        setBusy(null);
        return;
      }
      await open(dir);
    } catch (e) {
      setErr(String(e));
      setBusy(null);
    }
  };

  const useDefault = async () => {
    setBusy("default");
    setErr(null);
    await open(wsDefault);
  };

  return (
    <div className="modal-mask confirm-mask">
      <div className="confirm-card ws-setup" role="dialog" aria-modal="true" aria-labelledby="ws-setup-title">
        <h2 id="ws-setup-title" className="ws-setup-title">
          先选一个工作区
        </h2>
        <p className="ws-setup-desc">
          页面、数据库、附件都会存在这个文件夹里，
          <b>它就是一个普通的目录</b>，随时可以在设置里更换。
        </p>
        <div className="ws-setup-path" title={wsDefault}>
          <FolderOpen size={14} />
          <span>{wsDefault}</span>
        </div>
        <p className="ws-setup-hint">默认位置在「文档」下；也可以选你已经在用的笔记目录。</p>
        {err && <div className="ws-setup-err">{err}</div>}
        <div className="confirm-actions">
          <button className="btn-ghost" onClick={() => void useDefault()} disabled={busy != null}>
            {busy === "default" ? <Loader2 size={14} className="spin" /> : null} 用默认位置
          </button>
          <button className="btn-primary" onClick={() => void pick()} disabled={busy != null}>
            {busy === "pick" ? <Loader2 size={14} className="spin" /> : null} 选择文件夹…
          </button>
        </div>
      </div>
    </div>
  );
}
