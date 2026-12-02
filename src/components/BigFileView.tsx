import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent, ReactNode } from "react";
import { ExternalLink } from "lucide-react";
import { api } from "../api";
import type { BigFileInfo } from "../api";
import { guardReadonlyHtml } from "./ReadonlyBox";

/**
 * 大文件只读查看器。
 *
 * 背景：`ext_read` 会把整篇文件做成一个字符串经 IPC 交给 CodeMirror，几十 MB 的文件
 * 会同时占住 Rust / JSON / webview / 编辑器四份内存，所以超过 `max_text_mb` 的文件走这里：
 * - 后端只建稀疏行索引，按 0 基行号分批取行；
 * - 前端只渲染视口里的行（虚拟滚动），滚动到哪取到哪；
 * - 只读：不提供编辑/保存，需要改文件就「用系统程序打开」。
 */
const LINE_H = 20;
const CHUNK_LINES = 400;
const OVERSCAN = 40;
/** 最多缓存多少个分块（约 2.4 万行）；再往上滑丢远处的，避免把整份文件又攒进内存 */
const MAX_CACHED_CHUNKS = 60;
/** Chromium 元素高度上限约 33.5M px，这里留一半余量；超过时滚动条按比例映射行号。 */
const MAX_CANVAS_H = 16_000_000;

function fmtBytes(n: number) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function clamp(n: number, lo: number, hi: number) {
  return Math.min(Math.max(n, lo), hi);
}

export default function BigFileView({
  id,
  info,
  onOpenDefault,
}: {
  id: number;
  info: BigFileInfo;
  onOpenDefault: () => void;
}) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const cache = useRef<Map<number, string[]>>(new Map());
  const pending = useRef<Set<number>>(new Set());
  const alive = useRef(true);
  const raf = useRef(0);
  const [total, setTotal] = useState(info.lines);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewH, setViewH] = useState(0);
  const [tick, setTick] = useState(0);
  const [truncated, setTruncated] = useState(0);
  const [err, setErr] = useState<string | null>(null);
  const [jump, setJump] = useState("");

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (raf.current) cancelAnimationFrame(raf.current);
    };
  }, []);

  // 视口高度（窗口/侧栏变化都要重新算可见行数）
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setViewH(el.clientHeight));
    ro.observe(el);
    setViewH(el.clientHeight);
    return () => ro.disconnect();
  }, []);

  // 行内容只读：禁止拖出、Ctrl+点击才打开链接（大文件里的 URL 同样不跳转）、按下时清旧选区
  const hasRows = total > 0;
  useEffect(() => {
    const el = scrollRef.current;
    return el ? guardReadonlyHtml(el) : undefined;
  }, [hasRows]);

  const contentH = Math.min(total * LINE_H, MAX_CANVAS_H);
  const compressed = total * LINE_H > MAX_CANVAS_H;
  const viewCount = Math.max(1, Math.ceil((viewH || LINE_H) / LINE_H));
  const maxFirst = Math.max(0, total - viewCount);
  const first = useMemo(() => {
    if (!viewH || contentH <= viewH) return 0;
    if (!compressed) return clamp(Math.floor(scrollTop / LINE_H), 0, maxFirst);
    return clamp(
      Math.round((scrollTop / (contentH - viewH)) * maxFirst),
      0,
      maxFirst,
    );
  }, [scrollTop, viewH, contentH, compressed, maxFirst]);
  const start = Math.max(0, first - OVERSCAN);
  const end = Math.min(total, first + viewCount + OVERSCAN);

  // 按可视区要行；一帧最多发 3 个分块，快速拖动时不至于堆一长串请求
  useEffect(() => {
    if (total <= 0) return;
    const from = Math.floor(start / CHUNK_LINES) * CHUNK_LINES;
    const to = Math.floor(Math.max(start, end - 1) / CHUNK_LINES) * CHUNK_LINES;
    const need: number[] = [];
    for (let c = from; c <= to; c += CHUNK_LINES) {
      if (!cache.current.has(c) && !pending.current.has(c)) need.push(c);
    }
    for (const chunk of need.slice(0, 3)) {
      pending.current.add(chunk);
      api
        .extBigLines(id, chunk, CHUNK_LINES)
        .then((res) => {
          cache.current.set(chunk, res.lines);
          if (cache.current.size > MAX_CACHED_CHUNKS) {
            // 只丢当前可视区之外的最老分块，避免来回滑时把正在看的行也丢掉
            for (const key of cache.current.keys()) {
              if (cache.current.size <= MAX_CACHED_CHUNKS) break;
              if (key < from || key > to) cache.current.delete(key);
            }
          }
          if (!alive.current) return;
          if (res.total !== total) {
            setTotal(res.total);
            // 文件在磁盘上变了，行号对不上旧缓存：清掉重来
            cache.current.clear();
            cache.current.set(chunk, res.lines);
          }
          if (res.truncated) setTruncated((n) => n + res.truncated);
          setTick((n) => n + 1);
        })
        .catch((e) => {
          if (alive.current) setErr(String(e));
        })
        .finally(() => pending.current.delete(chunk));
    }
  }, [id, start, end, total, tick]);

  const onScroll = useCallback(() => {
    if (raf.current) return;
    raf.current = requestAnimationFrame(() => {
      raf.current = 0;
      setScrollTop(scrollRef.current?.scrollTop ?? 0);
    });
  }, []);

  const jumpTo = (e: FormEvent) => {
    e.preventDefault();
    const n = Number.parseInt(jump.replace(/[,\s]/g, ""), 10);
    if (!Number.isFinite(n)) return;
    const line = clamp(n - 1, 0, Math.max(total - 1, 0));
    const el = scrollRef.current;
    if (!el) return;
    const top =
      compressed && contentH > viewH
        ? (line / Math.max(1, maxFirst)) * (contentH - viewH)
        : line * LINE_H;
    const next = clamp(top, 0, Math.max(0, contentH - viewH));
    el.scrollTop = next;
    setScrollTop(next);
  };

  const lineAt = (n: number) => {
    const chunk = Math.floor(n / CHUNK_LINES) * CHUNK_LINES;
    return cache.current.get(chunk)?.[n - chunk];
  };

  const gutterW = Math.max(46, String(Math.max(total, 1)).length * 7 + 18);
  const rows: ReactNode[] = [];
  for (let n = start; n < end; n++) {
    const text = lineAt(n);
    // 超高文件把滚动条按比例压缩，行的落点跟着滚动位置走
    const top = compressed ? scrollTop + (n - first) * LINE_H : n * LINE_H;
    rows.push(
      <div className="big-row" key={n} style={{ top }}>
        <span className="big-no" style={{ width: gutterW }}>
          {n + 1}
        </span>
        <span className="big-text">{text ?? ""}</span>
      </div>,
    );
  }

  const loading = total > 0 && cache.current.size === 0;

  return (
    <div className="big-view">
      <div className="big-bar">
        <span className="big-tag">只读</span>
        <span className="big-meta">
          {fmtBytes(info.bytes)} · {total.toLocaleString()} 行 · {info.enc.toUpperCase()} ·{" "}
          {info.eol.toUpperCase()}
        </span>
        <span className="big-note">按需加载，不整篇读入</span>
        <form className="big-jump" onSubmit={jumpTo}>
          <input
            value={jump}
            onChange={(e) => setJump(e.target.value)}
            placeholder="跳到行"
            aria-label="跳到指定行"
            inputMode="numeric"
            spellCheck={false}
          />
          <button type="submit">跳转</button>
        </form>
        <button className="big-open" onClick={onOpenDefault} title="用系统默认程序打开">
          <ExternalLink size={13} /> 系统打开
        </button>
      </div>

      {err && (
        <div className="big-err" role="alert">
          读取失败：{err}
        </div>
      )}

      {total === 0 ? (
        <div className="ext-empty">这个文件是空的。</div>
      ) : (
        <div className="big-scroll" ref={scrollRef} onScroll={onScroll} tabIndex={0}>
          <div className="big-canvas" style={{ height: contentH }}>
            {rows}
            {loading && <div className="big-loading">正在建立行索引…</div>}
          </div>
        </div>
      )}

      <div className="big-foot">
        <span>
          {total === 0 ? "0 行" : `第 ${first + 1}–${Math.min(first + viewCount, total)} 行 / 共 ${total.toLocaleString()} 行`}
        </span>
        {compressed && <span className="big-foot-warn">超大文件：滚动条按比例定位，可用「跳到行」精确跳转</span>}
        {truncated > 0 && <span className="big-foot-warn">有 {truncated} 行过长，已截断显示</span>}
        <span className="big-foot-end">大文件只读 · 编辑请用系统程序</span>
      </div>
    </div>
  );
}
