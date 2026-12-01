import { useEffect, useRef, useState } from "react";
import { api } from "../api";

/**
 * AI 输出渲染：复用 Rust 侧 md_to_html（已过滤原始 HTML / 危险链接），
 * 支持标题、列表、表格、代码块、引用、任务列表、脚注等。
 * 流式过程中仍显示纯文本，结束后再格式化，避免每来一个 token 都请求一次后端。
 */
export default function AiMarkdown({ text }: { text: string }) {
  const [html, setHtml] = useState("");
  const [failed, setFailed] = useState(false);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!text) {
      setHtml("");
      setFailed(false);
      return;
    }
    let alive = true;
    setFailed(false);
    void api
      .mdToHtml(text)
      .then((h) => {
        if (alive) setHtml(h);
      })
      .catch(() => {
        if (alive) setFailed(true);
      });
    return () => {
      alive = false;
    };
  }, [text]);

  useEffect(() => {
    const root = box.current;
    if (!root || !html) return;
    const onClick = (e: MouseEvent) => {
      const a = (e.target as HTMLElement | null)?.closest("a");
      const href = a?.getAttribute("href") ?? "";
      if (!href) return;
      if (href.startsWith("#")) return;
      if (/^https?:/i.test(href) || href.startsWith("mailto:")) {
        e.preventDefault();
        window.open(href, "_blank", "noopener,noreferrer");
      }
    };
    root.addEventListener("click", onClick);
    return () => root.removeEventListener("click", onClick);
  }, [html]);

  // 代码块用现有的高亮器着色（转义在 Rust 侧做，安全）
  useEffect(() => {
    const root = box.current;
    if (!root || !html) return;
    let alive = true;
    const codes = Array.from(root.querySelectorAll<HTMLElement>("pre code"));
    for (const code of codes) {
      const lang = Array.from(code.classList)
        .find((c) => c.startsWith("language-"))
        ?.slice("language-".length);
      const source = code.textContent ?? "";
      if (!lang || !source.trim()) continue;
      void api
        .extHighlight(source, lang)
        .then((h) => {
          if (alive && h) code.innerHTML = h;
        })
        .catch(() => {});
    }
    return () => {
      alive = false;
    };
  }, [html]);

  if (failed) {
    return <pre className="ai-md ai-md-plain">{text}</pre>;
  }
  if (!html && text) {
    return <div className="msg-body">{text}</div>;
  }
  return <div ref={box} className="ai-md" dangerouslySetInnerHTML={{ __html: html }} />;
}
