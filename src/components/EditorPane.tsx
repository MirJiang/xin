import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { BlockNoteView } from "@blocknote/mantine";
import { useCreateBlockNote } from "@blocknote/react";
import { zh } from "@blocknote/core/locales";
import { Check, Copy, Star } from "lucide-react";
import { api } from "../api";
import { useThemeState } from "../theme";
import { useApp } from "../store";
import PageExtras from "./PageExtras";

export default function EditorPane({ id }: { id: number }) {
  const { set, saveState, highlight } = useApp();
  const { theme } = useThemeState();
  const qc = useQueryClient();
  const { data } = useQuery({ queryKey: ["page", id], queryFn: () => api.pageLoad(id) });
  const editor = useCreateBlockNote({
    // 块编辑器的提示文案跟着界面走中文，别让 "type '/' for commands" 这种英文露出来
    dictionary: zh,
    // pasted / dragged images go into <ws>/attachments and render through the bridge or asset://
    uploadFile: async (file: File) => {
      const { uploadAttachment, attachmentUrl } = await import("../attach");
      const rel = await uploadAttachment(file);
      return attachmentUrl(rel);
    },
  });
  const loaded = useRef(false);
  const suppress = useRef(false);
  const timer = useRef<number | undefined>(undefined);
  const revRef = useRef<number | null>(null);
  const [copied, setCopied] = useState(false);
  /** 磁盘上的 rev 已变（MCP 或另一个窗口写入），本编辑器不能盲存 */
  const [conflict, setConflict] = useState<{ current: number } | null>(null);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  useEffect(() => {
    if (!data || loaded.current) return;
    loaded.current = true;
    revRef.current = data.page.rev;
    suppress.current = true;
    editor.replaceBlocks(editor.document, data.blocks as never[]);
    window.setTimeout(() => (suppress.current = false), 50);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [data]);

  // MCP or another window may write this page while it is open. The save path also
  // guards with expected_rev, but polling lets the banner appear before the user types.
  useEffect(() => {
    const tick = async () => {
      if (document.visibilityState !== "visible" || conflict) return;
      try {
        const r = await api.pageRev(id);
        if (revRef.current !== null && r.rev !== revRef.current) {
          setConflict({ current: r.rev });
        }
      } catch {
        /* page may have been deleted; the sidebar refresh handles that */
      }
    };
    const timer = window.setInterval(tick, 4000);
    return () => window.clearInterval(timer);
  }, [id, conflict]);

  useEffect(() => {
    const insertMd = async (md: string, mode: "append" | "replace") => {
      const blocks = await editor.tryParseMarkdownToBlocks(md);
      suppress.current = true;
      if (mode === "replace") {
        editor.replaceBlocks(editor.document, blocks);
      } else {
        const last = editor.document[editor.document.length - 1];
        editor.insertBlocks(blocks, last, "after");
      }
      window.setTimeout(() => (suppress.current = false), 50);
      scheduleSave();
    };
    set({ insertMd });
    return () => set({ insertMd: null });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editor]);

  const [flashId, setFlashId] = useState<string | null>(null);

  useEffect(() => {
    if (!highlight || highlight.pageId !== id || !data) return;
    const term = highlight.term.toLowerCase();
    const hit = (data.blocks as { id?: string; content?: unknown }[]).find((b) => {
      const text = Array.isArray(b.content)
        ? b.content.map((c) => (c as { text?: string }).text ?? "").join("")
        : "";
      return text.toLowerCase().includes(term);
    });
    if (!hit?.id) return;
    const blockId = hit.id;

    // 1) caret into the matched block (BlockNote keeps this and scrolls there)
    const t0 = window.setTimeout(() => {
      try {
        editor.setTextCursorPosition(blockId, "start");
        editor.focus();
      } catch {
        /* block may be re-created by the load effect */
      }
    }, 240);

    // 2) highlight via an injected id-scoped rule: the editor replaces block nodes while
    //    loading, so a classList.add on one node would be lost — a CSS rule is not.
    setFlashId(blockId);
    let tries = 0;
    const timer = window.setInterval(() => {
      tries += 1;
      const el = document.querySelector(`[data-id="${blockId}"]`);
      el?.scrollIntoView({ behavior: "smooth", block: "center" });
      if (tries >= 5) {
        window.clearInterval(timer);
        setFlashId(null);
        set({ highlight: null });
      }
    }, 260);
    return () => {
      window.clearTimeout(t0);
      window.clearInterval(timer);
      setFlashId(null);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [highlight?.pageId, highlight?.term, data, id]);

  const scheduleSave = () => {
    window.clearTimeout(timer.current);
    if (conflict) return;
    set({ saveState: "saving" });
    timer.current = window.setTimeout(async () => {
      try {
        const saved = await api.pageSave(id, editor.document, revRef.current);
        revRef.current = saved.rev;
        setConflict(null);
        set({ saveState: "saved" });
      } catch (e) {
        const m = String(e).match(/REV_CONFLICT:(\d+)/);
        if (m) {
          setConflict({ current: Number(m[1]) });
          set({ saveState: "idle" });
        } else {
          console.error("page save failed", e);
          set({ saveState: "idle" });
        }
      }
    }, 800);
  };

  /** 放弃本地编辑，重新载入磁盘版本 */
  const reloadFromDisk = async () => {
    const fresh = await api.pageLoad(id);
    suppress.current = true;
    editor.replaceBlocks(editor.document, fresh.blocks as never[]);
    revRef.current = fresh.page.rev;
    qc.setQueryData(["page", id], fresh);
    setConflict(null);
    window.setTimeout(() => (suppress.current = false), 50);
  };

  /** 明确用编辑器内容覆盖磁盘（用户确认后才会走到这里） */
  const overwriteDisk = async () => {
    const saved = await api.pageSave(id, editor.document, null);
    revRef.current = saved.rev;
    setConflict(null);
    set({ saveState: "saved" });
  };

  const exportMd = async () => {
    const md = await api.pageExportMd(id);
    await navigator.clipboard.writeText(md);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  };

  const refreshPage = async () => {
    qc.invalidateQueries({ queryKey: ["page", id] });
  };

  /** 收藏放在内容页（和导出按钮同一行），顶栏不再放页面级操作 */
  const toggleFav = async () => {
    const p = data?.page;
    if (!p) return;
    await api.pageSetFavorite(p.id, !p.favorite);
    qc.invalidateQueries({ queryKey: ["page", id] });
  };

  if (!data) return <div className="pane-empty">加载中…</div>;

  return (
    <div className="editor-wrap">
      <div className="editor-statusbar">
        <span className={"pill " + (saveState === "saving" ? "pill-warn" : "")}>
          {saveState === "saving" ? "保存中…" : saveState === "saved" ? "已保存" : "自动保存"}
        </span>
        <button
          className={"icon-btn" + (data.page.favorite ? " on" : "")}
          title={data.page.favorite ? "取消收藏" : "收藏"}
          onClick={() => void toggleFav()}
        >
          <Star size={15} fill={data.page.favorite ? "currentColor" : "none"} />
        </button>
        <button className="icon-btn" title="复制 Markdown 导出" onClick={exportMd}>
          {copied ? <Check size={15} /> : <Copy size={15} />}
        </button>
      </div>
      {conflict && (
        <div className="editor-conflict" role="alert">
          <span>磁盘上的内容已更新（rev {conflict.current}），自动保存已暂停。</span>
          <button className="btn-ghost" onClick={() => void reloadFromDisk()}>
            重新加载
          </button>
          <button className="btn-ghost" onClick={() => void overwriteDisk()}>
            用当前内容覆盖
          </button>
        </div>
      )}
      <PageExtras page={data.page} blocks={data.blocks} onRefresh={refreshPage} />
      {flashId && (
        <style>{`[data-id="${flashId}"]{background:var(--hl) !important;transition:background .3s}`}</style>
      )}
      <div className="editor-scroll">
        <BlockNoteView
          editor={editor}
          theme={theme}
          onChange={() => {
            if (!suppress.current && loaded.current) scheduleSave();
          }}
        />
      </div>
    </div>
  );
}