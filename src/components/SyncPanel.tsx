import { useEffect, useState } from "react";
import { GitBranch, RefreshCw, Upload, Download, Check } from "lucide-react";
import { api } from "../api";
import type { SyncStatus } from "../api";

/** Git file-level sync panel (spec P3: pages/ + .app/index.sqlite via Git). */
export default function SyncPanel() {
  const [st, setSt] = useState<SyncStatus | null>(null);
  const [remote, setRemote] = useState("");
  const [msg, setMsg] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  const [busy, setBusy] = useState(false);

  const load = async () => {
    try {
      const s = await api.syncStatus();
      setSt(s);
      if (s.remote && !remote) setRemote(s.remote);
    } catch (e) {
      setMsg({ kind: "err", text: String(e) });
    }
  };

  useEffect(() => {
    load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const run = async (fn: () => Promise<SyncStatus>, okText: string) => {
    setBusy(true);
    setMsg(null);
    try {
      const s = await fn();
      setSt(s);
      setMsg({ kind: "ok", text: okText });
    } catch (e) {
      setMsg({ kind: "err", text: String(e) });
      await load();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="sync-panel">
      <div className="sync-head">
        <GitBranch size={15} />
        <span>同步（Git 文件级）</span>
        <button className="icon-btn" title="刷新状态" onClick={load} disabled={busy}>
          <RefreshCw size={14} />
        </button>
      </div>

      {!st?.initialized ? (
        <div className="sync-row">
          <span className="muted small">工作区还不是 Git 仓库</span>
          <button className="small" disabled={busy} onClick={() => run(api.syncInit, "已初始化仓库并提交")}>
            初始化仓库
          </button>
        </div>
      ) : (
        <>
          <div className="sync-meta">
            <span>分支 <b>{st.branch}</b></span>
            <span>变更 <b>{st.dirty}</b></span>
            <span>
              ↑{st.ahead} ↓{st.behind}
            </span>
            {st.last_commit && (
              <span className="muted">
                最近提交：{st.last_commit}（{st.last_time}）
              </span>
            )}
          </div>

          <div className="sync-row">
            <input
              placeholder="远程仓库 URL（https 或本地路径）"
              value={remote}
              onChange={(e) => setRemote(e.target.value)}
            />
            <button
              className="small"
              disabled={busy || !remote.trim()}
              onClick={() => run(() => api.syncSetRemote(remote.trim()), "远程仓库已设置")}
            >
              设置远程
            </button>
          </div>

          <div className="sync-actions">
            <button
              className="small"
              disabled={busy || st.dirty === 0}
              onClick={() => run(() => api.syncCommit("xin: sync"), `已提交 ${st.dirty} 处变更`)}
            >
              <Check size={13} /> 提交
            </button>
            <button
              className="small"
              disabled={busy || !st.remote}
              onClick={() => run(api.syncPull, "已拉取（fast-forward）")}
            >
              <Download size={13} /> 拉取
            </button>
            <button
              className="small"
              disabled={busy || !st.remote}
              onClick={() => run(api.syncPush, "已推送")}
            >
              <Upload size={13} /> 推送
            </button>
          </div>
        </>
      )}

      {msg && <div className={"sync-msg " + msg.kind}>{msg.text}</div>}
      <div className="sync-hint muted">
        同步 pages/ 与 .app/index.sqlite；搜索索引不入库。冲突时拉取会报错停下，不会自动合并。
      </div>
    </div>
  );
}