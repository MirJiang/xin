import { useCallback, useEffect, useRef, useState } from "react";
import { CheckCircle2, FolderOpen, FolderPlus, Plus, RefreshCw, Trash2, X } from "lucide-react";
import { api } from "../api";
import type { AnalysisRun, Project } from "../api";
import { confirmDialog } from "../confirm";

const STATUS_LABEL: Record<string, string> = {
  pending_review: "待确认",
  running: "分析中",
  done: "已完成",
};

const baseName = (p: string) => {
  const s = p.replace(/[\\/]+$/, "");
  return s.split(/[\\/]/).pop() || s;
};

/** 设置 → 项目：只列项目；添加项目用弹窗，一个项目可加多个目录；待确认模块也在弹窗里确认。 */export default function ProjectPanel() {
  const [projects, setProjects] = useState<Project[]>([]);
  const [runs, setRuns] = useState<Record<number, AnalysisRun | null>>({});
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  const [adding, setAdding] = useState(false);
  const [name, setName] = useState("");
  const [roots, setRoots] = useState<string[]>([]);
  const [addErr, setAddErr] = useState("");

  const [confirmProject, setConfirmProject] = useState<Project | null>(null);
  const [confirmRun, setConfirmRun] = useState<AnalysisRun | null>(null);
  const [edits, setEdits] = useState<Record<string, { include: boolean; name: string }>>({});
  const [confirmErr, setConfirmErr] = useState("");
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
    if (!adding && !confirmRun) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      if (adding) setAdding(false);
      else {
        setConfirmRun(null);
        setConfirmProject(null);
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [adding, confirmRun]);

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

  const openConfirm = async (p: Project) => {
    setConfirmProject(p);
    setConfirmRun(null);
    setConfirmErr("");
    try {
      const r = await api.analysisLatestRun(p.id);
      if (!r || r.status !== "pending_review") {
        setConfirmErr("这个项目当前没有待确认的模块");
        return;
      }
      const e: Record<string, { include: boolean; name: string }> = {};
      for (const m of r.modules) e[m.key] = { include: m.status !== "excluded", name: m.name };
      setEdits(e);
      setConfirmRun(r);
    } catch (e) {
      setConfirmErr(String(e));
    }
  };

  const confirmModules = async () => {
    if (!confirmRun || confirmRun.status !== "pending_review") return;
    const list = confirmRun.modules.map((m) => ({
      key: m.key,
      name: edits[m.key]?.name ?? m.name,
      include: edits[m.key]?.include ?? true,
    }));
    if (!list.some((m) => m.include)) {
      setConfirmErr("至少保留一个模块");
      return;
    }
    setBusy(true);
    setConfirmErr("");
    try {
      await api.analysisConfirmModules(confirmRun.id, list);
      setConfirmRun(null);
      setConfirmProject(null);
      await refresh();
      setMsg("模块范围已确认，可以回到 agent 让它继续");
    } catch (e) {
      setConfirmErr(String(e));
    } finally {
      setBusy(false);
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
            const pending = r?.status === "pending_review";
            const pendingCount = r
              ? r.modules.filter((m) => m.status !== "excluded").length
              : 0;
            return (
              <div className="project-row" key={p.id}>
                <span className="project-name">{p.name}</span>
                <span className="agent-chip">{p.roots.length} 个目录</span>
                <span className="project-path" title={p.roots.join("\n")}>
                  {p.roots.length ? p.roots.map(baseName).join(" · ") : "无源码目录"}
                </span>
                {r && (
                  <span className={"agent-chip" + (pending ? " warn" : "")}>
                    {STATUS_LABEL[r.status] ?? r.status}
                  </span>
                )}
                {pending && (
                  <button
                    className="btn-ghost small"
                    onClick={() => void openConfirm(p)}
                  >
                    <CheckCircle2 size={13} /> 确认 {pendingCount}
                  </button>
                )}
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

      {(confirmProject || confirmRun) && (
        <div
          className="confirm-mask"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              setConfirmRun(null);
              setConfirmProject(null);
            }
          }}
        >
          <div className="confirm-card project-modal">
            <div className="project-modal-head">
              <h3>确认「{confirmProject?.name}」的模块</h3>
              <button
                className="icon-btn"
                title="关闭"
                onClick={() => {
                  setConfirmRun(null);
                  setConfirmProject(null);
                }}
              >
                <X size={15} />
              </button>
            </div>

            {!confirmRun && <div className="muted small">正在读取待确认模块…</div>}
            {confirmErr && <div className="project-modal-err">{confirmErr}</div>}

            {confirmRun && (
              <>
                <div className="project-confirm-head">
                  <span className="muted small">勾选要分析的模块，可改名；确认后 agent 才能继续。</span>
                  <button
                    className="btn-ghost small"
                    onClick={() => {
                      const all = confirmRun.modules.every(
                        (m) => edits[m.key]?.include ?? m.status !== "excluded",
                      );
                      setEdits(
                        Object.fromEntries(
                          confirmRun.modules.map((m) => [
                            m.key,
                            { include: !all, name: edits[m.key]?.name ?? m.name },
                          ]),
                        ),
                      );
                    }}
                  >
                    全选 / 反选
                  </button>
                </div>
                <div className="project-modules">
                  {confirmRun.modules.map((m) => {
                    const e = edits[m.key] ?? { include: true, name: m.name };
                    return (
                      <div className={"project-module" + (e.include ? "" : " off")} key={m.key}>
                        <input
                          type="checkbox"
                          checked={e.include}
                          onChange={(ev) =>
                            setEdits({ ...edits, [m.key]: { ...e, include: ev.target.checked } })
                          }
                        />
                        <input
                          className="project-module-name"
                          value={e.name}
                          onChange={(ev) =>
                            setEdits({ ...edits, [m.key]: { ...e, name: ev.target.value } })
                          }
                        />
                        <span className="agent-chip">{m.file_count} 文件</span>
                        <span className="muted small project-module-path" title={m.paths.join("\n")}>
                          {m.paths.join(", ")}
                        </span>
                      </div>
                    );
                  })}
                </div>
                <div className="confirm-actions">
                  <button
                    className="btn-ghost"
                    onClick={() => {
                      setConfirmRun(null);
                      setConfirmProject(null);
                    }}
                  >
                    取消
                  </button>
                  <button className="btn-primary" onClick={() => void confirmModules()} disabled={busy}>
                    <CheckCircle2 size={14} /> 确认范围
                  </button>
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </>
  );
}
