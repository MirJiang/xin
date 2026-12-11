import assert from "node:assert/strict";
import test from "node:test";
import { normalizeBlocks } from "../src/blocks.ts";

test("code 与 bold 同时出现时只保留 code，避免 BlockNote 白屏", () => {
  const input = [
    {
      type: "paragraph",
      content: [{ type: "text", text: "views/inquiry", styles: { bold: true, code: true } }],
    },
  ];
  const out = normalizeBlocks(input) as any[];
  assert.deepEqual(out[0].content[0].styles, { code: true });
});

test("非互斥样式按 BlockNote schema 的 mark 顺序排列", () => {
  const input = [
    {
      type: "paragraph",
      content: [
        {
          type: "text",
          text: "x",
          styles: { underline: true, italic: true, bold: true },
        },
      ],
    },
  ];
  const out = normalizeBlocks(input) as any[];
  assert.deepEqual(Object.keys(out[0].content[0].styles), ["bold", "italic", "underline"]);
});

test("嵌套列表和表格单元格里的非法样式也会被规整", () => {
  const input = [
    {
      type: "bulletListItem",
      content: [{ type: "text", text: "parent", styles: {} }],
      children: [
        {
          type: "paragraph",
          content: [{ type: "text", text: "child", styles: { bold: true, code: true } }],
        },
      ],
    },
    {
      type: "table",
      content: {
        type: "tableContent",
        rows: [
          {
            cells: [
              {
                type: "tableCell",
                content: [{ type: "text", text: "cell", styles: { italic: true, code: true } }],
              },
            ],
          },
        ],
      },
    },
  ];
  const out = normalizeBlocks(input) as any[];
  assert.deepEqual(out[0].children[0].content[0].styles, { code: true });
  assert.deepEqual(out[1].content.rows[0].cells[0].content[0].styles, { code: true });
});

test("规整不会修改调用方传入的 blocks", () => {
  const input = [
    {
      type: "paragraph",
      content: [{ type: "text", text: "x", styles: { bold: true, code: true } }],
    },
  ];
  const before = structuredClone(input);
  normalizeBlocks(input);
  assert.deepEqual(input, before);
});

test("非数组输入返回空 blocks，不把错误抛给编辑器", () => {
  assert.deepEqual(normalizeBlocks(null), []);
  assert.deepEqual(normalizeBlocks(undefined), []);
  assert.deepEqual(normalizeBlocks({}), []);
});
