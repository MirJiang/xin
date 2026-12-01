import { useCallback, useEffect, useRef, useState } from "react";
import { FolderOpen, FolderPlus, Plus, RefreshCw, Trash2, X } from "lucide-react";
import { api } from "../api";
import type { AnalysisRun, Project } from "../api";
import { confirmDialog } from "../confirm";

const STATUS_LABEL: Record<string, string> = {
  running: "分析中",
  done: "已完成",
};

const baseName = (p: string) => {
  const s = p.replace(/[\\/]+$/, "");
  return s.split(/[\\/]/).pop() || s;
};

/**
 * 设置 → 项目：只列项目和它们的分析进度。
 * 模块范围的确认在 AI 对话里用正常问答做，这里不再显示待确认数据。
 */
export default function ProjectPanel() {
  const [projects, setProjects] = useState<Project[]>([]);
  const [runs, setRuns] = useState<Record<number, AnalysisRun | null>>({});
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  const [adding, setAdding] = useState(false);
  const [name, setName] = useState("");
  const [roots, setRoots] = useState<string[]>([]);
  const [addErr, setAddErr] = useState("");
  const busyRef = useRef(false);

  const refresh = useCallback(async () => {
    if (busyRef.current) return;
    busyRef.current = true;
    try {
      const ps = await api.projectList();
      const pairs = await Promise.all(
        ps.map(async (p) => {
          const r = await api.analysisLatestRun(p.id).catch(() => null);
          return [p.id, r] as const;
        }),
      );
      setProjects(ps);
      setRuns(Object.fromEntries(pairs));
    } catch (e) {
      setMsg(String(e));
    } finally {
      busyRef.current = false;
    }
  }, []);

  useEffect(() => {
    void refresh();
    const t = window.setInterval(() => {
      if (document.visibilityState === "visible") void refresh();
    }, 5000);
    return () => window.clearInterval(t);
  }, [refresh]);

  // 弹窗里的 Esc 不要冒泡到设置页的 Esc（否则整个设置会关掉）
  useEffect(() => {
    if (!adding) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      setAdding(false);
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [adding]);

  const openAdd = () => {
    setName("");
    setRoots([]);
    setAddErr("");
    setAdding(true);
  };

  const addRoot = async () => {
    try {
      const p = await api.vaultPick();
      if (p && !roots.includes(p)) setRoots([...roots, p]);
    } catch (e) {
      setAddErr(`无法打开系统目录选择：${e}`);
    }
  };

  const create = async () => {
    if (!name.trim() || roots.length === 0 || busy) return;
    setBusy(true);
    setAddErr("");
    try {
      await api.projectAdd(name.trim(), roots, "", "");
      setAdding(false);
      setName("");
      setRoots([]);
      await refresh();
      setMsg("项目已添加");
    } catch (e) {
      setAddErr(String(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (p: Project) => {
    if (!(await confirmDialog(`从 Xin 移除项目「${p.name}」？工作区文档和源码目录都不会删除。`))) return;
    try {
      await api.projectRemove(p.id);
      await refresh();
    } catch (e) {
      setMsg(String(e));
    }
  };

  return (
    <>
      <section className="set-card">
        <div className="set-card-head">
          <h3>项目列表</h3>
          <div className="agent-actions">
            <button className="btn-ghost" onClick={() => void refresh()} title="刷新项目状态">
              <RefreshCw size={14} /> 刷新
            </button>
            <button className="btn-ghost" onClick={openAdd}>
              <Plus size={14} /> 添加项目
            </button>
          </div>
        </div>

        <div className="project-list">
          {projects.length === 0 && (
            <div className="agent-empty">
              <FolderOpen size={17} />
              <span>还没有项目。点「添加项目」，一个项目可以加多个源码目录。</span>
            </div>
          )}
          {projects.map((p) => {
            const r = runs[p.id];
            // 待确认的提案只出现在 AI 对话里，这里不显示，也不提供确认入口
            const label = r && r.status !== "pending_review" ? STATUS_LABEL[r.status] ?? r.status : null;
            return (
              <div className="project-row" key={p.id}>
                <span className="project-name">{p.name}</span>
                <span className="agent-chip">{p.roots.length} 个目录</span>
                <span className="project-path" title={p.roots.join("\n")}>
                  {p.roots.length ? p.roots.map(baseName).join(" · ") : "无源码目录"}
                </span>
                {label && <span className="agent-chip">{label}</span>}
                <button
                  className="icon-btn project-del"
                  title="移除项目"
                  aria-label={`移除 ${p.name}`}
                  onClick={() => void remove(p)}
                >
                  <Trash2 size={13} />
                </button>
              </div>
            );
          })}
        </div>
        {projects.length > 0 && (
          <p className="set-note">
            模块范围在 AI 对话里用正常问答确认（agent 发提案后，直接说哪里要合并/拆开/改名/去掉，agent 重新提案；同意后它自己继续），
            这里只显示「分析中 / 已完成」。
          </p>
        )}
        {msg && <div className="set-card-hint agent-msg">{msg}</div>}
      </section>

      {adding && (
        <div
          className="confirm-mask"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setAdding(false);
          }}
        >
          <div className="confirm-card project-modal">
            <div className="project-modal-head">
              <h3>添加项目</h3>
              <button className="icon-btn" title="关闭" onClick={() => setAdding(false)}>
                <X size={15} />
              </button>
            </div>

            <label className="set-field">
              <span>项目名</span>
              <input
                autoFocus
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="例如：Xin"
                spellCheck={false}
              />
            </label>

            <div className="project-modal-roots">
              <div className="project-modal-label">
                <span>源码目录</span>
                <span className="muted small">可以加多个目录，算同一个项目</span>
              </div>
              {roots.map((r) => (
                <div className="project-root" key={r} title={r}>
                  <code>{r}</code>
                  <button
                    className="icon-btn"
                    title="移除目录"
                    onClick={() => setRoots(roots.filter((x) => x !== r))}
                  >
                    <X size={12} />
                  </button>
                </div>
              ))}
              <button className="btn-ghost" onClick={() => void addRoot()}>
                <FolderPlus size={14} /> 添加目录
              </button>
            </div>

            {addErr && <div className="project-modal-err">{addErr}</div>}

            <div className="confirm-actions">
              <button className="btn-ghost" onClick={() => setAdding(false)}>
                取消
              </button>
              <button
                className="btn-primary"
                onClick={() => void create()}
                disabled={busy || !name.trim() || roots.length === 0}
              >
                {busy ? "创建中…" : "创建项目"}
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}