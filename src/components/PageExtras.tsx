import { useEffect, useMemo, useState } from "react";
import { Bot, ImagePlus, ListTree, MessageSquare, Send, Trash2, X } from "lucide-react";
import { api } from "../api";
import type { Page, PageComment } from "../api";
import { useApp } from "../store";
import { promptDialog } from "../confirm";

interface Heading {
  id: string;
  level: number;
  text: string;
}

/** Page-level chrome: cover image, table of contents, comments (AppFlowy parity). */
export default function PageExtras({
  page,
  blocks,
  onRefresh,
}: {
  page: Page;
  blocks: unknown[];
  onRefresh: () => void;
}) {
  const { set } = useApp();
  const [tab, setTab] = useState<"toc" | "comments" | null>(null);
  const [comments, setComments] = useState<PageComment[]>([]);
  const [draft, setDraft] = useState("");

  const headings = useMemo<Heading[]>(() => {
    const out: Heading[] = [];
    const walk = (arr: unknown[]) => {
      for (const raw of arr) {
        const b = raw as { id?: string; type?: string; props?: { level?: number }; content?: unknown; children?: unknown[] };
        if (b?.type === "heading") {
          const text = Array.isArray(b.content)
            ? b.content
                .map((c) => (c as { text?: string }).text ?? "")
                .join("")
            : typeof b.content === "string"
              ? b.content
              : "";
          out.push({ id: b.id ?? "", level: b.props?.level ?? 1, text: text || "（空标题）" });
        }
        if (Array.isArray(b?.children)) walk(b.children);
      }
    };
    walk(blocks ?? []);
    return out;
  }, [blocks]);

  useEffect(() => {
    if (tab !== "comments") return;
    api.commentsList(page.id).then(setComments).catch(() => setComments([]));
  }, [tab, page.id]);

  const addComment = async () => {
    const text = draft.trim();
    if (!text) return;
    const c = await api.commentAdd(page.id, text);
    setComments((cs) => [c, ...cs]);
    setDraft("");
  };

  const setCover = async () => {
    const url = await promptDialog("封面图地址（https://… 或 data:，留空移除）", page.cover ?? "");
    if (url === null) return;
    await api.pageSetCover(page.id, url.trim() || null);
    onRefresh();
  };

  const uploadCover = async () => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/*";
    input.onchange = async () => {
      const file = input.files?.[0];
      if (!file) return;
      const { uploadAttachment } = await import("../attach");
      const rel = await uploadAttachment(file);
      await api.pageSetCover(page.id, rel);
      onRefresh();
    };
    input.click();
  };

  const jumpTo = (id: string) => {
    const el = document.querySelector(`[data-id="${id}"]`) as HTMLElement | null;
    if (el) {
      el.scrollIntoView({ behavior: "smooth", block: "center" });
      el.classList.add("toc-flash");
      window.setTimeout(() => el.classList.remove("toc-flash"), 900);
    }
  };

  const [coverSrc, setCoverSrc] = useState<string>("");
  useEffect(() => {
    let alive = true;
    if (!page.cover) {
      setCoverSrc("");
      return;
    }
    import("../attach").then(async ({ attachmentUrl }) => {
      const u = await attachmentUrl(page.cover!);
      if (alive) setCoverSrc(u);
    });
    return () => {
      alive = false;
    };
  }, [page.cover]);

  const unresolved = comments.filter((c) => !c.resolved).length;

  return (
    <div className="page-extras">
      {page.cover && (
        <div className="page-cover" style={{ backgroundImage: `url("${coverSrc || page.cover}")` }}>
          <button className="cover-btn" title="更换封面（URL）" onClick={setCover}>
            <ImagePlus size={13} />
          </button>
          <button className="cover-btn" title="上传本地图片作为封面" onClick={uploadCover}>
            ⬆
          </button>
          <button
            className="cover-btn"
            title="移除封面"
            onClick={async () => {
              await api.pageSetCover(page.id, null);
              onRefresh();
            }}
          >
            <X size={13} />
          </button>
        </div>
      )}

      <div className="page-tools">
        {!page.cover && (
          <>
            <button className="tool-btn" onClick={setCover}>
              <ImagePlus size={13} /> 封面
            </button>
            <button className="tool-btn" onClick={uploadCover} title="上传本地图片作封面">
              ⬆ 上传封面
            </button>
          </>
        )}
        <button
          className={"tool-btn" + (tab === "toc" ? " on" : "")}
          onClick={() => setTab(tab === "toc" ? null : "toc")}
        >
          <ListTree size={13} /> 目录 {headings.length > 0 && <span className="tb-count">{headings.length}</span>}
        </button>
        <button
          className={"tool-btn" + (tab === "comments" ? " on" : "")}
          onClick={() => setTab(tab === "comments" ? null : "comments")}
        >
          <MessageSquare size={13} /> 评论{" "}
          {unresolved > 0 && <span className="tb-count">{unresolved}</span>}
        </button>
        <button className="tool-btn" onClick={() => set({ aiOpen: true })} title="对当前文档用 AI">
          <Bot size={13} /> AI
        </button>
      </div>

      {tab === "toc" && (
        <div className="toc-panel">
          {headings.length === 0 && <div className="muted small">还没有标题块，插入「标题」后这里会出现目录。</div>}
          {headings.map((h, i) => (
            <button
              key={h.id + i}
              className="toc-item"
              style={{ paddingLeft: 8 + (h.level - 1) * 14 }}
              onClick={() => jumpTo(h.id)}
            >
              {h.text}
            </button>
          ))}
        </div>
      )}

      {tab === "comments" && (
        <div className="comments-panel">
          <div className="comment-add">
            <input
              placeholder="写一条评论，Enter 发送"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && addComment()}
            />
            <button className="send" disabled={!draft.trim()} onClick={addComment}>
              <Send size={14} />
            </button>
          </div>
          {comments.length === 0 && <div className="muted small">还没有评论。</div>}
          {comments.map((c) => (
            <div key={c.id} className={"comment" + (c.resolved ? " resolved" : "")}>
              <div className="comment-head">
                <b>{c.author}</b>
                <span className="muted small">{new Date(c.created * 1000).toLocaleString("zh-CN")}</span>
                <button
                  className="comment-act"
                  title={c.resolved ? "重新打开" : "标记已解决"}
                  onClick={async () => {
                    await api.commentResolve(c.id, !c.resolved);
                    setComments((cs) => cs.map((x) => (x.id === c.id ? { ...x, resolved: !c.resolved } : x)));
                  }}
                >
                  {c.resolved ? "↺" : "✓"}
                </button>
                <button
                  className="comment-act"
                  title="删除评论"
                  onClick={async () => {
                    await api.commentDelete(c.id);
                    setComments((cs) => cs.filter((x) => x.id !== c.id));
                  }}
                >
                  <Trash2 size={12} />
                </button>
              </div>
              <div className="comment-body">{c.content}</div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}