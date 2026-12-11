//! 喂给 BlockNote 之前把 blocks 规整成「schema 合法」的形态。
//!
//! BlockNote/ProseMirror 对 text 节点的 marks 要求很严：必须按 schema 的 mark 顺序排，
//! 而且互相排斥的 mark 不能同时出现（`code` 的 excludes 就是「除 annotation 以外全部」）。
//! markdown 里 `**`x`**`（加粗的行内代码）正好会产出 bold+code，BlockNote 校验时抛
//! `RangeError: Invalid collection of marks for node text: bold,code`，React 整棵树卸载
//! ——表现就是「点开项目文档白屏」。MCP 写进来的 blocks、旧数据也可能带着同样的组合，
//! 所以统一在进编辑器前过一遍，任何来源都不会再把界面打白。
import type { Block } from "@blocknote/core";

/** BlockNote 默认 schema 里 mark 的排列顺序（rank 就是数组下标） */
const MARK_ORDER = ["bold", "italic", "underline", "strike", "code", "textColor", "backgroundColor"];
/** `code` 是互斥样式：一起带上只留 code，否则 ProseMirror 直接抛错 */
const CODE_EXCLUSIVE = ["bold", "italic", "underline", "strike", "textColor", "backgroundColor"];

type Styles = Record<string, unknown>;

function cleanStyles(styles: Styles): Styles {
  const on = Object.entries(styles).filter(([k, v]) => v && MARK_ORDER.includes(k));
  if (!on.length) return {};
  const hasCode = on.some(([k]) => k === "code");
  const kept = hasCode ? on.filter(([k]) => !CODE_EXCLUSIVE.includes(k)) : on;
  kept.sort((a, b) => MARK_ORDER.indexOf(a[0]) - MARK_ORDER.indexOf(b[0]));
  return Object.fromEntries(kept);
}

function cleanInline(items: unknown): unknown {
  if (!Array.isArray(items)) return items;
  return items.map((item) => {
    if (!item || typeof item !== "object") return item;
    const it = item as Record<string, unknown>;
    if (it.type === "text" && it.styles && typeof it.styles === "object") {
      return { ...it, styles: cleanStyles(it.styles as Styles) };
    }
    // link / image 的内容里还是 inline content，一起递归
    if ("content" in it) return { ...it, content: cleanInline(it.content) };
    return it;
  });
}

function cleanBlock(block: unknown): unknown {
  if (!block || typeof block !== "object") return block;
  const b = block as Record<string, unknown>;
  const out: Record<string, unknown> = { ...b };
  if (Array.isArray(b.content)) {
    out.content = cleanInline(b.content);
  } else if (b.content && typeof b.content === "object") {
    const c = b.content as Record<string, unknown>;
    // 表格：tableContent.rows[].cells[] 里各自是 inline content
    if (c.type === "tableContent" && Array.isArray(c.rows)) {
      out.content = {
        ...c,
        rows: (c.rows as unknown[]).map((row) => {
          if (!row || typeof row !== "object") return row;
          const r = row as Record<string, unknown>;
          if (!Array.isArray(r.cells)) return row;
          return {
            ...r,
            cells: (r.cells as unknown[]).map((cell) => {
              if (!cell || typeof cell !== "object") return cell;
              const c2 = cell as Record<string, unknown>;
              return "content" in c2 ? { ...c2, content: cleanInline(c2.content) } : cell;
            }),
          };
        }),
      };
    }
  }
  if (Array.isArray(b.children)) out.children = b.children.map(cleanBlock);
  return out;
}

/** 把一份 blocks 规整成 BlockNote 能安全渲染的形态（不改动入参） */
export function normalizeBlocks(blocks: unknown): Block[] {
  if (!Array.isArray(blocks)) return [];
  return blocks.map(cleanBlock) as Block[];
}

