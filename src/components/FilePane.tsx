import { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, ExternalLink, FolderOpen, Locate, RefreshCw, Save } from "lucide-react";
import { api } from "../api";
import type { BigFileInfo, ExtFile, OfficePreview } from "../api";
import { confirmDialog, promptDialog } from "../confirm";
import { extAssetUrl, useApp } from "../store";
import BigFileView from "./BigFileView";
import CodeEditor from "./CodeEditor";
import MarkdownPreviewEditor from "./MarkdownPreviewEditor";
import { ReadonlyBox } from "./ReadonlyBox";

/**
 * 外部文件视图：显示 / 编辑"接进来的文件"，文件本身留在原路径。
 *
 * 保存协议与页面一致——带 `expect_mtime` + `expect_hash`，
 * 磁盘被别人改过就返回 `EXT_CONFLICT:<mtime>`，这里给「重新载入 / 覆盖」两个选择，
 * 覆盖时后端会先备份。
 *
 * 没有编辑器语法高亮依赖（本机离线），用原生 textarea + 行号槽；
 * Markdown 有预览、CSV 有表格视图（都在 Rust 侧解析，纯函数、可单测）。
 */
const SAVE_DEBOUNCE = 800;
const POLL_MS = 4000;

type Snap = { mtime: number; hash: string };
type State = "loading" | "ready" | "saving" | "saved" | "error" | "gone";
/** 源码 / 预览（Markdown 渲染、CSV 表格） */
type Mode = "source" | "preview";

const TEXT_KINDS = new Set(["text", "md", "table"]);

function fmtBytes(n: number) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function shortPath(p: string, max = 64) {
  if (p.length <= max) return p;
  return p.slice(0, 20) + "…" + p.slice(-(max - 21));
}

export default function FilePane({ id }: { id: number }) {
  const set = useApp((s) => s.set);
  const extHighlight = useApp((s) => s.extHighlight);
  const setExtDirty = useApp((s) => s.setExtDirty);
  const [file, setFile] = useState<ExtFile | null>(null);
  const [big, setBig] = useState<BigFileInfo | null>(null);
  const [text, setText] = useState("");
  const [snap, setSnap] = useState<Snap | null>(null);
  const [enc, setEnc] = useState("utf-8");
  const [eol, setEol] = useState<"lf" | "crlf">("lf");
  const [dirty, setDirty] = useState(false);
  const [state, setState] = useState<State>("loading");
  /** 读取/建索引失败：此时 text 不可信，绝不能把空编辑器挂出来让用户误写回 */
  const [loadFailed, setLoadFailed] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [conflict, setConflict] = useState<number | null>(null);
  const [mode, setMode] = useState<Mode>("source");
  const [html, setHtml] = useState("");
  const [rows, setRows] = useState<string[][] | null>(null);
  const [office, setOffice] = useState<OfficePreview | null>(null);
  const [officeErr, setOfficeErr] = useState<string | null>(null);
  const [sheetIdx, setSheetIdx] = useState(0);
  const saveRef = useRef<() => void>(() => {});
  const [previewReset, setPreviewReset] = useState(0);
  const [mdSyncing, setMdSyncing] = useState(false);
  const dirtyRef = useRef(false);

  const isText = file ? TEXT_KINDS.has(file.kind) : false;
  const bigMode = big != null;
  const canWrite = !!file && isText && file.writable && !bigMode;
  const canEditBig = !!file && isText && file.writable && bigMode;
  /** 有没有第二种显示方式（md 渲染 / csv 表格 / 代码只读高亮）；大文件只走只读行视图 */
  const canPreview = !!file?.preview && !bigMode;
  const previewLabel = file?.preview === "table" ? "表格" : file?.preview === "code" ? "高亮" : "预览";

  const load = useCallback(
    async (silent = false) => {
      if (!silent) {
        setState("loading");
        setErr(null);
        setConflict(null);
        setDirty(false);
        dirtyRef.current = false;
        setNote(null);
        setLoadFailed(false);
      }
      try {
        const f = await api.extMeta(id);
        let nextBig: BigFileInfo | null = null;
        let nextText = "";
        let nextSnap: Snap | null = null;
        let nextEnc = "utf-8";
        let nextEol: "lf" | "crlf" = "lf";
        let wentBig = false;
        if (TEXT_KINDS.has(f.kind)) {
          try {
            const t = await api.extRead(id);
            nextText = t.text;
            nextSnap = { mtime: t.mtime, hash: t.hash };
            nextEnc = t.enc;
            nextEol = t.eol === "crlf" ? "crlf" : "lf";
          } catch (e) {
            const msg = String(e).replace(/^Error:\s*/, "");
            if (!msg.startsWith("EXT_TOO_LARGE")) throw e;
            // 超过 max_text_mb：整篇读进来会拖垮编辑器，改走只读分块视图
            const info = await api.extBigOpen(id);
            nextBig = info;
            nextEnc = info.enc;
            nextEol = info.eol === "crlf" ? "crlf" : "lf";
            wentBig = true;
          }
        }
        // 静默重载不能覆盖用户刚开始的输入；HTML 渲染期间也先锁住编辑入口。
        if (silent && dirtyRef.current) {
          setNote("本地有未保存修改，未自动重载磁盘版本");
          return false;
        }
        let nextHtml: string | null = null;
        if (!wentBig && f.preview === "md") {
          if (silent) setMdSyncing(true);
          nextHtml = await api.mdToHtml(nextText);
          if (silent && dirtyRef.current) {
            setMdSyncing(false);
            setNote("本地有未保存修改，未自动重载磁盘版本");
            return false;
          }
        }
        // text/snap/html 与重置令牌同批提交：预览不会出现“新 snap + 旧正文”的半同步状态。
        setFile(f);
        setBig(nextBig);
        setText(nextText);
        setSnap(nextSnap);
        setEnc(nextEnc);
        setEol(nextEol);
        if (nextHtml !== null) {
          setHtml(nextHtml);
          setPreviewReset((value) => value + 1);
        }
        // Markdown 默认预览，CSV/TSV 默认表格，大文件使用只读行视图。
        const opensInPreview = !wentBig && (f.preview === "md" || f.kind === "table");
        setMode(opensInPreview ? "preview" : "source");
        setMdSyncing(false);
        setLoadFailed(false);
        setState("ready");
        return true;
      } catch (e) {
        setMdSyncing(false);
        // bridge 模式会把错误包成 Error("...")；Tauri 模式直接是字符串。统一掉前缀再判错误码。
        const msg = String(e).replace(/^Error:\s*/, "");
        setLoadFailed(true);
        if (msg.startsWith("EXT_GONE")) {
          setState("gone");
          setErr(msg.split(":").slice(1).join(":"));
        } else {
          setState("error");
          setErr(msg);
        }
        return false;
      }
    },
    [id],
  );

  useEffect(() => {
    void load();
  }, [load]);

  // 脏标记同步给页签条
  useEffect(() => {
    dirtyRef.current = dirty;
  }, [dirty]);
  useEffect(() => {
    setExtDirty(id, dirty);
  }, [dirty, id, setExtDirty]);
  useEffect(() => () => setExtDirty(id, false), [id, setExtDirty]);

  const save = useCallback(async () => {
    if (!file || !snap || !canWrite) return;
    setState("saving");
    try {
      const out = await api.extWrite(id, text, enc, eol, snap.mtime, snap.hash);
      setFile(out.file);
      setSnap({ mtime: out.file.mtime, hash: out.file.hash ?? "" });
      setDirty(false);
      dirtyRef.current = false;
      setConflict(null);
      setState("saved");
      setNote(out.backup ? "已保存，覆盖前备份到 .app/ext-backup" : "已保存");
    } catch (e) {
      const msg = String(e).replace(/^Error:\s*/, "");
      if (msg.startsWith("EXT_CONFLICT:")) {
        setConflict(Number(msg.split(":")[1]) || 0);
        setState("ready");
      } else if (msg.startsWith("EXT_READONLY")) {
        setState("ready");
        setErr("这个文件是只读的，改不了");
      } else {
        setState("error");
        setErr(msg);
      }
    }
  }, [canWrite, enc, eol, file, id, snap, text]);

  saveRef.current = () => void save();

  // 停止输入 800ms 后自动保存（有冲突时先停手，等用户决定）
  useEffect(() => {
    if (!dirty || conflict != null || !canWrite) return;
    const t = window.setTimeout(() => saveRef.current(), SAVE_DEBOUNCE);
    return () => window.clearTimeout(t);
  }, [text, dirty, conflict, canWrite]);

  // 外部改动：没有本地未保存内容时静默重载，否则留给保存时的冲突拦截。
  // 大文件只读视图不跟随自动重载（正在看的行会被行号变化打断），需要时点「重新载入」。
  useEffect(() => {
    if (!file || !isText || dirty || conflict != null || bigMode) return;
    const timer = window.setInterval(async () => {
      try {
        const f = await api.extMeta(id);
        if (f.missing) return;
        if (snap && f.mtime !== snap.mtime) {
          if (await load(true)) setNote("磁盘上的文件被外部改过，已自动重新载入");
        }
      } catch {
        /* 轮询失败不影响编辑 */
      }
    }, POLL_MS);
    return () => window.clearInterval(timer);
  }, [bigMode, conflict, dirty, file, id, isText, load, snap]);

  // Office 只读预览：内核解包 ZIP+XML，版式不保证，UI 上会写明"近似预览"
  useEffect(() => {
    if (file?.kind !== "office") return;
    let alive = true;
    setOffice(null);
    setOfficeErr(null);
    setSheetIdx(0);
    api
      .extOfficePreview(id)
      .then((p) => {
        if (alive) setOffice(p);
      })
      .catch((e) => {
        const msg = String(e);
        if (alive) {
          setOfficeErr(
            msg.includes("EXT_UNSUPPORTED")
              ? "旧版 Office 格式（.doc / .xls / .ppt）不支持在应用内预览，请用系统程序打开。"
              : msg.replace(/^Error:\s*/, ""),
          );
        }
      });
    return () => {
      alive = false;
    };
  }, [file?.kind, id]);

  // 预览：Markdown → 安全 HTML；CSV → 行列表（都在 Rust 侧，纯函数）
  useEffect(() => {
    if (mode !== "preview" || !file || bigMode) return;
    let alive = true;
    (async () => {
      try {
        if (file.preview === "md") {
          const h = await api.mdToHtml(text);
          if (alive) setHtml(h);
        } else if (file.preview === "table") {
          const r = await api.csvParse(text);
          if (alive) setRows(r);
        } else if (file.preview === "code") {
          const h = await api.extHighlight(text, file.fmt);
          if (alive) setHtml(h);
        }
      } catch (e) {
        if (alive) setErr(String(e));
      }
    })();
    return () => {
      alive = false;
    };
  }, [bigMode, mode, text, file]);

  const overwrite = async () => {
    // 拿磁盘上的最新版本作为新的"期望值"，再写一次（后端会先备份）
    try {
      const fresh = await api.extMeta(id);
      const out = await api.extWrite(id, text, enc, eol, fresh.mtime, fresh.hash);
      setFile(out.file);
      setSnap({ mtime: out.file.mtime, hash: out.file.hash ?? "" });
      setConflict(null);
      setDirty(false);
      dirtyRef.current = false;
      setState("saved");
      setNote("已覆盖磁盘上的版本（旧版已备份）");
    } catch (e) {
      setState("error");
      setErr(String(e));
    }
  };

  /** 文件被移走/改名后重新指向（id 不变，页签不用重开） */
  const relocate = async () => {
    let path = "";
    try {
      const list = await api.extOpenDialog();
      path = list[0] ?? "";
    } catch {
      const typed = await promptDialog("这个文件现在在哪儿？粘贴完整路径", "");
      path = (typed ?? "").trim();
    }
    if (!path) return;
    try {
      const f = await api.extRelocate(id, path);
      setFile(f);
      set({ extFiles: useApp.getState().extFiles.map((x) => (x.id === f.id ? f : x)) });
      await load();
    } catch (e) {
      setErr(String(e));
    }
  };

  const onChange = (v: string) => {
    setText(v);
    setDirty(true);
    dirtyRef.current = true;
    setState("ready");
    setNote(null);
  };

  const status =
    conflict != null
      ? "有冲突"
      : dirty
        ? "未保存"
        : mdSyncing
          ? "正在同步…"
          : state === "saving"
          ? "保存中…"
          : canWrite
            ? "已保存"
            : "";

  return (
    <div className="ext-pane">
      <div className="ext-head">
        <span className="ext-name" title={file?.path ?? ""}>
          {file?.name ?? "…"}
        </span>
        <span className="ext-path" title={file?.path ?? ""}>
          {file?.path ? shortPath(file.path) : ""}
        </span>
        {canPreview && state !== "gone" && (
          <div className="ext-seg" role="group" aria-label="显示方式">
            {(file?.preview === "md" ? (["preview", "source"] as const) : (["source", "preview"] as const)).map((option) => (
              <button key={option} className={mode === option ? "on" : ""} onClick={() => setMode(option)}>
                {option === "source" ? "源码" : previewLabel}
              </button>
            ))}
          </div>
        )}
        <div className="ext-actions">
          <button title="在资源管理器中显示" aria-label="在资源管理器中显示" onClick={() => void api.extReveal(id)}>
            <FolderOpen size={14} />
          </button>
          <button title="用系统默认程序打开" aria-label="用系统默认程序打开" onClick={() => void api.extOpenDefault(id)}>
            <ExternalLink size={14} />
          </button>
          <button
            title="重新载入"
            aria-label="重新载入"
            onClick={() => {
              void (async () => {
                if (dirty && !(await confirmDialog("放弃本地修改并重新载入？"))) return;
                void load();
              })();
            }}
          >
            <RefreshCw size={14} />
          </button>
          {canWrite && (
            <button
              className={dirty ? "on" : ""}
              title="保存（Ctrl+S）"
              aria-label="保存"
              disabled={!dirty}
              onClick={() => void save()}
            >
              <Save size={14} />
            </button>
          )}
        </div>
      </div>

      {conflict != null && (
        <div className="ext-banner">
          <AlertTriangle size={14} />
          <span>磁盘上的文件在这次打开之后被改过了，自动保存已暂停。</span>
          <button onClick={() => void load()}>重新载入</button>
          <button onClick={() => void overwrite()}>覆盖（先备份）</button>
        </div>
      )}

      {state === "error" && (
        <div className="ext-banner danger">
          <AlertTriangle size={14} />
          <span>{err}</span>
          <button onClick={() => void load()}>重试</button>
        </div>
      )}

      {state === "gone" && (
        <div className="ext-empty">
          <p>文件不在了：</p>
          <code>{err}</code>
          <p className="muted small">它被移走、改名或删除后，就只剩这条记录了。</p>
          <div className="ext-empty-row">
            <button className="btn-ghost" onClick={() => void relocate()}>
              <Locate size={13} /> 重新定位…
            </button>
            <button className="btn-ghost" onClick={() => void load()}>
              重试
            </button>
          </div>
        </div>
      )}

      {state === "loading" && <div className="ext-empty">正在读取…</div>}

      {file && state !== "loading" && state !== "gone" && !loadFailed && (
        <>
          {big && (
            <BigFileView
              key={big.id + ":" + big.mtime + ":" + big.lines}
              id={id}
              info={big}
              onOpenDefault={() => void api.extOpenDefault(id)}
              onSaved={() => void load(true)}
              onDirty={(value) => setExtDirty(id, value)}
              highlight={extHighlight?.fileId === id ? extHighlight : null}
            />
          )}

          {!bigMode && isText && mode === "source" && (
            <CodeEditor
              key={file.id + ":" + file.fmt}
              value={text}
              fmt={file.fmt}
              readOnly={!canWrite || mdSyncing}
              onChange={onChange}
              onSave={() => void save()}
              highlight={extHighlight?.fileId === id ? extHighlight : null}
            />
          )}

          {!bigMode && file.preview === "md" && mode === "preview" && (
            <MarkdownPreviewEditor
              html={html}
              editable={canWrite && !mdSyncing}
              resetKey={previewReset}
              onChange={onChange}
              onSave={() => void save()}
            />
          )}

          {!bigMode && file.preview === "code" && mode === "preview" && (
            <ReadonlyBox className="ext-preview">
              <pre className="ext-code">
                <code dangerouslySetInnerHTML={{ __html: html }} />
              </pre>
            </ReadonlyBox>
          )}

          {!bigMode && file.preview === "table" && mode === "preview" && (
            <ReadonlyBox className="ext-preview">
              {rows && rows.length > 0 ? (
                <table className="ext-table">
                  <thead>
                    <tr>
                      {rows[0].map((c, i) => (
                        <th key={i}>{c}</th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {rows.slice(1).map((r, ri) => (
                      <tr key={ri}>
                        {rows[0].map((_, ci) => (
                          <td key={ci}>{r[ci] ?? ""}</td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              ) : (
                <div className="ext-empty">没有可显示的数据</div>
              )}
            </ReadonlyBox>
          )}

          {file.kind === "image" && (
            <div className="ext-media">
              <img src={extAssetUrl(id, file.mtime)} alt={file.name} />
            </div>
          )}
          {file.kind === "audio" && (
            <div className="ext-media col">
              <audio controls src={extAssetUrl(id, file.mtime)} />
            </div>
          )}
          {file.kind === "video" && (
            <div className="ext-media">
              <video controls src={extAssetUrl(id, file.mtime)} />
            </div>
          )}
          {file.kind === "pdf" && (
            <div className="ext-pdf-wrap">
              <iframe className="ext-pdf" title={file.name} src={extAssetUrl(id, file.mtime)} />
            </div>
          )}

          {file.kind === "office" && (
            <>
              {officeErr && (
                <div className="ext-empty">
                  <p>{officeErr}</p>
                  <p className="muted small">
                    {fmtBytes(file.bytes)} · {file.fmt || "无扩展名"}
                  </p>
                  <button className="btn-ghost" onClick={() => void api.extOpenDefault(id)}>
                    用系统默认程序打开
                  </button>
                </div>
              )}
              {!officeErr && !office && <div className="ext-empty">正在解析…</div>}
              {office?.kind === "docx" && (
                <div className="ext-preview">
                  <div className="ext-doc">
                    {office.blocks.map((b, i) =>
                      b.type === "heading" ? (
                        <div key={i} className={"ext-doc-h lv" + Math.min(b.level, 6)}>
                          {b.text}
                        </div>
                      ) : b.type === "table" ? (
                        <table key={i} className="ext-table">
                          <tbody>
                            {b.rows.map((r, ri) => (
                              <tr key={ri}>
                                {r.map((c, ci) => (
                                  <td key={ci}>{c}</td>
                                ))}
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      ) : (
                        <p key={i}>{b.text}</p>
                      ),
                    )}
                    {office.blocks.length === 0 && <p className="muted">这个文档里没解析出文字。</p>}
                  </div>
                  <div className="ext-doc-note">
                    近似预览：只提取文字与表格，字体/颜色/图片/版式不还原
                    {office.truncated ? "；内容较多，已截断" : ""}
                  </div>
                </div>
              )}
              {office?.kind === "xlsx" && (
                <div className="ext-sheet">
                  {office.sheets.length > 1 && (
                    <div className="ext-sheet-tabs">
                      {office.sheets.map((s, i) => (
                        <button
                          key={s.name + i}
                          className={i === sheetIdx ? "on" : ""}
                          onClick={() => setSheetIdx(i)}
                        >
                          {s.name}
                        </button>
                      ))}
                    </div>
                  )}
                  <div className="ext-preview">
                    {office.sheets[sheetIdx]?.rows.length ? (
                      <table className="ext-table">
                        <tbody>
                          {office.sheets[sheetIdx].rows.map((r, ri) => (
                            <tr key={ri}>
                              {r.map((c, ci) => (
                                <td key={ci}>{c}</td>
                              ))}
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    ) : (
                      <div className="ext-empty">这张表没有内容</div>
                    )}
                    <div className="ext-doc-note">
                      近似预览：只显示单元格文字{office.truncated ? "；内容较多，已截断" : ""}
                    </div>
                  </div>
                </div>
              )}
              {office?.kind === "pptx" && (
                <div className="ext-preview">
                  {office.slides.map((lines, i) => (
                    <div key={i} className="ext-slide">
                      <div className="ext-slide-no">第 {i + 1} 页</div>
                      {lines.length ? (
                        lines.map((t, li) => (
                          <p key={li} className={li === 0 ? "lead" : ""}>
                            {t}
                          </p>
                        ))
                      ) : (
                        <p className="muted">（这页只有图形/图片）</p>
                      )}
                    </div>
                  ))}
                  <div className="ext-doc-note">近似预览：只显示每页文字，图片与版式不还原</div>
                </div>
              )}
            </>
          )}

          {file.kind === "unknown" && (
            <div className="ext-empty">
              <p>这种格式暂不支持在应用内显示。</p>
              <p className="muted small">
                {fmtBytes(file.bytes)} · {file.fmt || "无扩展名"}
              </p>
              <button className="btn-ghost" onClick={() => void api.extOpenDefault(id)}>
                用系统默认程序打开
              </button>
            </div>
          )}

          <div className="ext-status">
            {isText && (
              <>
                <select
                  className="ext-stat-sel"
                  aria-label="编码"
                  title="写回时使用的编码"
                  value={enc}
                  disabled={!canWrite || mdSyncing}
                  onChange={(e) => {
                    setEnc(e.target.value);
                    setDirty(true);
                    dirtyRef.current = true;
                    setNote(`将以 ${e.target.value.toUpperCase()} 写回`);
                  }}
                >
                  {Array.from(new Set([enc, "utf-8", "utf-8-bom", "gb18030", "utf-16le", "utf-16be"])).map(
                    (x) => (
                      <option key={x} value={x}>
                        {x.toUpperCase()}
                      </option>
                    ),
                  )}
                </select>
                <select
                  className="ext-stat-sel"
                  aria-label="换行符"
                  title="写回时使用的换行符"
                  value={eol}
                  disabled={!canWrite || mdSyncing}
                  onChange={(e) => {
                    setEol(e.target.value === "crlf" ? "crlf" : "lf");
                    setDirty(true);
                    dirtyRef.current = true;
                    setNote(`将使用 ${e.target.value === "crlf" ? "CRLF" : "LF"} 写回`);
                  }}
                >
                  <option value="lf">LF</option>
                  <option value="crlf">CRLF</option>
                </select>
                {file.kind === "table" && rows && <span>{Math.max(rows.length - 1, 0)} 行</span>}
              </>
            )}
            <span>{fmtBytes(file.bytes)}</span>
            {isText && status && <span className={dirty || conflict != null ? "ext-dirty" : ""}>{status}</span>}
            {!canWrite && !canEditBig && isText && <span className="ext-ro">只读</span>}
            {file.preview === "md" && mode === "preview" && !bigMode && !canWrite && (
              <span className="ext-hint" title="链接不会在应用里跳转；按住 Ctrl 再点击，用系统浏览器打开">
                Ctrl+点击链接用浏览器打开
              </span>
            )}
            {note && <span className="ext-note">{note}</span>}
          </div>
        </>
      )}
    </div>
  );
}
