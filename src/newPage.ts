import { api } from "./api";
import type { Page } from "./api";
import { useApp } from "./store";

/** 新建页面的占位标题；用户在第一行输入后会被真实名字替换 */
export const UNTITLED_PREFIX = "未命名";
const UNTITLED_RE = /^未命名(?:\s*\d+)?$/;

/** 页面标题最多保留多少个字符（文件名由后端 slugify 再截到 40） */
export const AUTO_TITLE_MAX = 80;

/** 还没有名字：空标题或「未命名 / 未命名 2 / …」这类占位标题。 */
export const looksUntitled = (title: string | null | undefined) => {
  const t = (title ?? "").trim();
  return !t || UNTITLED_RE.test(t);
};

/**
 * 本次运行里由「新建页面」创建、标题要跟着第一行走的页面。
 * 用户手动改名后会移出（见 forgetAutoNamed），避免正文再把它改回去。
 */
const autoNamed = new Set<number>();

export const markAutoNamed = (id: number) => {
  autoNamed.add(id);
};

export const isAutoNamed = (id: number) => autoNamed.has(id);

export const forgetAutoNamed = (id: number) => {
  autoNamed.delete(id);
};

/** 默认名字：未命名 / 未命名 2 / …，避免侧栏一排同名（文件重名后端会再补 -2）。 */
export const nextUntitledTitle = () => {
  const used = new Set(useApp.getState().pages.map((p) => (p.title || "").trim()));
  let n = 1;
  let name = UNTITLED_PREFIX;
  while (used.has(name)) {
    n += 1;
    name = `${UNTITLED_PREFIX} ${n}`;
  }
  return name;
};

/** 新建页面：先给默认名字，随后直接打开内容页（标题不再先问）。 */
export const createUntitledPage = async (folderId: number | null): Promise<Page> => {
  const page = await api.pageCreate(folderId, nextUntitledTitle());
  markAutoNamed(page.id);
  return page;
};

/** BlockNote 行内内容 / 纯字符串 → 纯文本（链接取内嵌文字）。 */
export const inlinePlainText = (content: unknown): string => {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) return content.map(inlinePlainText).join("");
  if (content && typeof content === "object") {
    const o = content as { text?: unknown; content?: unknown };
    if (typeof o.text === "string") return o.text;
    if (o.content != null) return inlinePlainText(o.content);
  }
  return "";
};

/**
 * 用户输入 → 页面标题：只取第一行、压掉多余空白，再截到 AUTO_TITLE_MAX。
 * 后端用它生成文件名时会再 slugify 并截到 40 个字符（中文原样保留）。
 */
export const titleFromInput = (raw: string): string => {
  const firstLine = (raw.split(/\r?\n/)[0] ?? "").replace(/[\u0000-\u001f]+/g, " ");
  const flat = firstLine.replace(/\s+/g, " ").trim();
  const chars = Array.from(flat);
  return (chars.length > AUTO_TITLE_MAX ? chars.slice(0, AUTO_TITLE_MAX).join("") : flat).trim();
};
