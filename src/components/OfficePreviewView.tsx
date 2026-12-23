import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle } from "lucide-react";
import type { OfficePreview } from "../api";
import { openExternal } from "../api";

/** 内核生成 HTML；前端再收紧一次，确保文档内容不能执行脚本或加载远程资源。 */
function sanitizeOfficeHtml(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("script,iframe,object,embed,link,meta,form,base").forEach((node) => node.remove());
  doc.querySelectorAll<HTMLElement>("*").forEach((node) => {
    for (const attr of Array.from(node.attributes)) {
      const name = attr.name.toLowerCase();
      if (name.startsWith("on") || name === "srcdoc" || name === "srcset") node.removeAttribute(attr.name);
      if (name === "style") {
        const value = attr.value.replace(/url\s*\(\s*(['"]?)(.*?)\1\s*\)/gi, (match, _quote, url) =>
          /^data:image\/(png|jpeg|gif|webp|bmp);base64,/i.test(url) ? match : "none",
        );
        if (/expression\s*\(|@import/i.test(value)) node.removeAttribute("style");
        else node.setAttribute("style", value);
      }
    }
  });
  doc.querySelectorAll<HTMLImageElement>("img").forEach((img) => {
    if (!/^data:image\/(png|jpeg|gif|webp|bmp);base64,/i.test(img.getAttribute("src") ?? "")) img.remove();
  });
  doc.querySelectorAll<HTMLAnchorElement>("a").forEach((a) => {
    const href = a.getAttribute("href") ?? "";
    if (!/^(https?:|mailto:|#)/i.test(href)) a.removeAttribute("href");
    else if (!href.startsWith("#")) {
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      a.title = "Ctrl+点击用系统浏览器打开";
    }
  });
  return doc.body.innerHTML;
}

function RichHtml({ html, className }: { html: string; className: string }) {
  const safe = useMemo(() => sanitizeOfficeHtml(html), [html]);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const onClick = (event: MouseEvent) => {
      const anchor = (event.target as HTMLElement).closest("a");
      if (!anchor || !(event.ctrlKey || event.metaKey)) return;
      const href = anchor.getAttribute("href");
      if (!href || href.startsWith("#")) return;
      event.preventDefault();
      void openExternal(href);
    };
    el.addEventListener("click", onClick);
    return () => el.removeEventListener("click", onClick);
  }, []);
  return <div ref={root} className={className} dangerouslySetInnerHTML={{ __html: safe }} />;
}

export default function OfficePreviewView({ office }: { office: OfficePreview }) {
  const [index, setIndex] = useState(0);
  useEffect(() => setIndex(0), [office]);
  const isTabbed = office.kind !== "docx";
  const sheet = office.sheets[Math.min(index, Math.max(office.sheets.length - 1, 0))];
  return (
    <div className={`office-preview office-${office.kind}`}>
      {isTabbed && office.sheets.length > 1 && (
        <div className="office-tabs" role="tablist" aria-label={office.kind === "xlsx" ? "工作表" : "幻灯片"}>
          {office.sheets.map((item, i) => (
            <button
              key={item.name + i}
              role="tab"
              aria-selected={i === index}
              className={i === index ? "on" : ""}
              onClick={() => setIndex(i)}
            >
              {item.name}
            </button>
          ))}
        </div>
      )}
      <div className="office-canvas">
        {office.kind === "docx" ? (
          <RichHtml html={office.html} className="office-rich office-document" />
        ) : sheet ? (
          <RichHtml key={index} html={sheet.html} className="office-rich office-page" />
        ) : (
          <div className="ext-empty">这个文件里没有可预览的内容。</div>
        )}
      </div>
      <div className="office-preview-note">
        <span>富内容只读预览 · 保留链接、图片、表格与常用格式，不保证分页和字体度量完全一致</span>
        <span>Ctrl+点击链接用系统浏览器打开</span>
      </div>
      {office.truncated && <div className="office-warning"><AlertTriangle size={14} />内容较多，部分超出预览上限；完整内容请用系统程序打开。</div>}
      {office.warnings.length > 0 && (
        <details className="office-warnings">
          <summary><AlertTriangle size={14} /> {office.warnings.length} 项预览提示</summary>
          <ul>{Array.from(new Set(office.warnings)).map((warning, i) => <li key={i}>{warning}</li>)}</ul>
        </details>
      )}
    </div>
  );
}
