export type MdNode =
  | { kind: "text"; value: string }
  | { kind: "element"; tag: string; attrs: Record<string, string>; children: MdNode[] };

const BLOCK_TAGS = new Set([
  "ADDRESS",
  "ARTICLE",
  "ASIDE",
  "BLOCKQUOTE",
  "DIV",
  "DL",
  "DT",
  "DD",
  "FIELDSET",
  "FIGCAPTION",
  "FIGURE",
  "FOOTER",
  "FORM",
  "H1",
  "H2",
  "H3",
  "H4",
  "H5",
  "H6",
  "HEADER",
  "HR",
  "LI",
  "MAIN",
  "NAV",
  "OL",
  "P",
  "PRE",
  "SECTION",
  "TABLE",
  "UL",
]);

/** 把浏览器 contenteditable 产生的 DOM 转成与界面无关的树，序列化部分可以单测。 */
export function domToMdNode(node: Node): MdNode | null {
  if (node.nodeType === 3) return { kind: "text", value: node.textContent ?? "" };
  if (node.nodeType !== 1) return null;
  const el = node as HTMLElement;
  const tag = el.tagName.toLowerCase();
  if (tag === "script" || tag === "style") return null;
  const attrs: Record<string, string> = {};
  for (const attr of Array.from(el.attributes)) attrs[attr.name.toLowerCase()] = attr.value;
  if (tag === "input" && (el as HTMLInputElement).type === "checkbox") {
    attrs.checked = (el as HTMLInputElement).checked ? "true" : "false";
  }
  if (tag === "ol" && (el as HTMLOListElement).start !== 1) attrs.start = String((el as HTMLOListElement).start);
  return { kind: "element", tag, attrs, children: Array.from(el.childNodes).map(domToMdNode).filter(Boolean) as MdNode[] };
}

function textContent(node: MdNode): string {
  return node.kind === "text" ? node.value : node.children.map(textContent).join("");
}

function escapeText(value: string): string {
  return value
    .replace(/\u00a0/g, " ")
    .replace(/[\\`*_[\]<>]/g, "\\$&")
    .replace(/^(\s*)(#{1,6}(?=\s)|>|[-+](?=\s)|\d+[.)](?=\s))/gm, "$1\\$2")
    .replace(/^(\s*)([-=]{3,}\s*)$/gm, "$1\\$2");
}

function inline(nodes: MdNode[]): string {
  return nodes.map((node) => inlineNode(node)).join("");
}

function markdownDestination(href: string): string {
  const encoded = href.replace(/[\s<>]/g, (char) => encodeURIComponent(char));
  return /[()]/.test(encoded) ? `<${encoded}>` : encoded;
}

function inlineNode(node: MdNode): string {
  if (node.kind === "text") return escapeText(node.value);
  const body = inline(node.children);
  switch (node.tag) {
    case "br":
      return "\\\n";
    case "strong":
    case "b":
      return body ? `**${body}**` : "";
    case "em":
    case "i":
      return body ? `*${body}*` : "";
    case "del":
    case "s":
    case "strike":
      return body ? `~~${body}~~` : "";
    case "code": {
      const raw = textContent(node);
      if (!raw) return "";
      const longest = Math.max(0, ...Array.from(raw.matchAll(/`+/g), (m) => m[0].length));
      const fence = "`".repeat(longest + 1);
      const padded = raw.startsWith("`") || raw.endsWith("`") || (raw.startsWith(" ") && raw.endsWith(" ") && raw.trim()) ? ` ${raw} ` : raw;
      return `${fence}${padded}${fence}`;
    }
    case "a": {
      const href = node.attrs.href ?? "";
      if (!href) return body;
      const title = node.attrs.title ? ` "${node.attrs.title.replace(/"/g, '\\"')}"` : "";
      return `[${body}](${markdownDestination(href)}${title})`;
    }
    case "img": {
      const alt = (node.attrs.alt ?? "").replace(/[\[\]]/g, "\\$&");
      const title = node.attrs.title ? ` "${node.attrs.title.replace(/"/g, '\\"')}"` : "";
      return `![${alt}](${markdownDestination(node.attrs.src ?? "")}${title})`;
    }
    case "input":
      return "";
    case "sup":
      if (node.attrs.class?.includes("footnote-reference")) {
        const link = node.children.find((child) => child.kind === "element" && child.tag === "a");
        const label = (link?.kind === "element" ? link.attrs.href?.replace(/^#/, "") : "") || textContent(node).trim();
        return `[^${label}]`;
      }
      return body;
    default:
      return body;
  }
}

function hasBlockChild(nodes: MdNode[]): boolean {
  return nodes.some((node) => node.kind === "element" && BLOCK_TAGS.has(node.tag.toUpperCase()));
}

function serializeList(node: Extract<MdNode, { kind: "element" }>): string {
  const ordered = node.tag === "ol";
  const start = Number.parseInt(node.attrs.start ?? "1", 10) || 1;
  const items = node.children.filter((child): child is Extract<MdNode, { kind: "element" }> => child.kind === "element" && child.tag === "li");
  return items
    .map((item, index) => {
      const checkbox = item.children.find(
        (child): child is Extract<MdNode, { kind: "element" }> =>
          child.kind === "element" && child.tag === "input" && (child.attrs.type === "checkbox" || child.attrs.checked !== undefined),
      );
      const nested = item.children.filter(
        (child) => child.kind === "element" && (child.tag === "ul" || child.tag === "ol"),
      );
      const own = item.children.filter(
        (child) => !(child.kind === "element" && (child.tag === "ul" || child.tag === "ol")),
      );
      let body = (hasBlockChild(own) ? serializeBlocks(own) : inline(own)).trim();
      const marker = `${ordered ? `${start + index}.` : "-"}${checkbox ? ` [${checkbox.attrs.checked === "true" ? "x" : " "}]` : ""}`;
      const lines = body ? body.split("\n") : [""];
      const first = body ? `${marker} ${lines[0]}` : marker;
      const rest = lines.slice(1).map((line) => (line ? `${" ".repeat(marker.length + 1)}${line}` : ""));
      const childMd = nested
        .map((child) => (child.kind === "element" ? serializeList(child) : ""))
        .filter(Boolean)
        .join("\n");
      return [first, ...rest, ...(childMd ? childMd.split("\n").map((line) => (line ? `    ${line}` : "")) : [])].join("\n");
    })
    .join("\n");
}

function tableRows(node: Extract<MdNode, { kind: "element" }>): Extract<MdNode, { kind: "element" }>[] {
  const rows: Extract<MdNode, { kind: "element" }>[] = [];
  for (const child of node.children) {
    if (child.kind !== "element") continue;
    if (child.tag === "tr") rows.push(child);
    else if (child.tag === "thead" || child.tag === "tbody" || child.tag === "tfoot") rows.push(...tableRows(child));
  }
  return rows;
}

function tableCells(row: Extract<MdNode, { kind: "element" }>): Extract<MdNode, { kind: "element" }>[] {
  return row.children.filter(
    (child): child is Extract<MdNode, { kind: "element" }> => child.kind === "element" && (child.tag === "th" || child.tag === "td"),
  );
}

function serializeTable(node: Extract<MdNode, { kind: "element" }>): string {
  const rows = tableRows(node);
  if (!rows.length) return "";
  const cellText = (cell: Extract<MdNode, { kind: "element" }>) =>
    inline(cell.children).trim().replace(/\\\n/g, "<br>").replace(/\n/g, "<br>").replace(/\|/g, "\\|");
  const matrix = rows.map(tableCells);
  const width = Math.max(...matrix.map((row) => row.length));
  if (!width) return "";
  const line = (cells: Extract<MdNode, { kind: "element" }>[]) =>
    `| ${Array.from({ length: width }, (_, i) => (cells[i] ? cellText(cells[i]) : "")).join(" | ")} |`;
  const header = matrix[0];
  const separator = `| ${Array.from({ length: width }, (_, i) => {
    const align = header[i]?.attrs.align ?? header[i]?.attrs.style?.match(/text-align:\s*(left|center|right)/i)?.[1];
    return align === "left" ? ":---" : align === "right" ? "---:" : align === "center" ? ":---:" : "---";
  }).join(" | ")} |`;
  return [line(header), separator, ...matrix.slice(1).map(line)].join("\n");
}

function serializeBlock(node: MdNode): string {
  if (node.kind === "text") {
    const value = escapeText(node.value).trim();
    return value;
  }
  switch (node.tag) {
    case "h1":
    case "h2":
    case "h3":
    case "h4":
    case "h5":
    case "h6":
      return `${"#".repeat(Number(node.tag[1]))} ${inline(node.children).trim()}`.trimEnd();
    case "p":
    case "div":
      if (node.attrs.class?.includes("footnote-definition")) {
        const id = node.attrs.id ?? textContent(node).trim();
        const children = node.children.filter(
          (child) => !(child.kind === "element" && child.tag === "sup" && child.attrs.class?.includes("footnote-definition-label")),
        );
        const lines = serializeBlocks(children).split("\n");
        return [`[^${id}]: ${lines[0]}`.trimEnd(), ...lines.slice(1).map((line) => (line ? `    ${line}` : ""))].join("\n");
      }
      return hasBlockChild(node.children) ? serializeBlocks(node.children) : inline(node.children).trim();
    case "section":
    case "article":
    case "header":
    case "footer":
    case "aside":
    case "nav":
    case "main":
    case "figure":
    case "figcaption":
    case "address":
    case "form":
    case "fieldset":
      return hasBlockChild(node.children) ? serializeBlocks(node.children) : inline(node.children).trim();
    case "ul":
    case "ol":
      return serializeList(node);
    case "li":
      return serializeList({ kind: "element", tag: "ul", attrs: {}, children: [node] });
    case "blockquote": {
      const body = serializeBlocks(node.children);
      return body ? body.split("\n").map((line) => (line ? `> ${line}` : ">")).join("\n") : ">";
    }
    case "pre": {
      // HTML 里 code 的文本就是代码内容；只补齐末尾换行，不能裁掉用户刻意保留的空行。
      const raw = textContent(node).replace(/\r\n?/g, "\n");
      const code = node.children.find((child) => child.kind === "element" && child.tag === "code");
      const cls = code?.kind === "element" ? code.attrs.class ?? "" : "";
      const lang = cls.match(/(?:^|\s)language-([\w+-]+)/)?.[1] ?? "";
      const longest = Math.max(3, ...Array.from(raw.matchAll(/`+/g), (m) => m[0].length + 1));
      const fence = "`".repeat(longest);
      return `${fence}${lang}\n${raw}${raw.endsWith("\n") ? "" : "\n"}${fence}`;
    }
    case "hr":
      return "---";
    case "table":
      return serializeTable(node);
    default:
      return hasBlockChild(node.children) ? serializeBlocks(node.children) : inline(node.children).trim();
  }
}

export function serializeBlocks(nodes: MdNode[]): string {
  return nodes.map(serializeBlock).filter((part) => part.length > 0).join("\n\n");
}

/** contenteditable → Markdown；统一空行与文件末尾换行，避免每次保存都产生格式漂移。 */
export function serializeMarkdown(nodes: MdNode[]): string {
  return serializeBlocks(nodes)
    .replace(/\r\n?/g, "\n")
    .trim();
}
