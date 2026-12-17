import assert from "node:assert/strict";
import test from "node:test";
import { serializeMarkdown, type MdNode } from "../src/markdownPreview.ts";

const text = (value: string): MdNode => ({ kind: "text", value });
const el = (tag: string, children: MdNode[] = [], attrs: Record<string, string> = {}): MdNode => ({
  kind: "element",
  tag,
  attrs,
  children,
});

test("标题、段落与行内格式 round-trip", () => {
  const md = serializeMarkdown([
    el("h1", [text("标题")]),
    el("p", [text("普通"), el("strong", [text("粗体")]), text("，"), el("em", [text("斜体")]), text("，"), el("code", [text("a`b")])]),
  ]);
  assert.equal(md, "# 标题\n\n普通**粗体**，*斜体*，``a`b``");
});

test("列表、嵌套列表和任务清单保留结构", () => {
  const md = serializeMarkdown([
    el("ul", [
      el("li", [text(" parent "), el("ul", [el("li", [text("child")])])]),
      el("li", [el("input", [], { type: "checkbox", checked: "true" }), text(" 已完成")]),
    ]),
    el("ol", [el("li", [text("第一")]), el("li", [text("第二")])], { start: "3" }),
  ]);
  assert.equal(md, "- parent\n    - child\n- [x] 已完成\n\n3. 第一\n4. 第二");
});

test("引用、代码块、表格、链接和图片保留 Markdown 语义", () => {
  const md = serializeMarkdown([
    el("blockquote", [el("p", [text("引用")])]),
    el("pre", [el("code", [text("const x = 1;\n")], { class: "language-ts" })]),
    el("table", [
      el("thead", [el("tr", [el("th", [text("名称")]), el("th", [text("值")], { align: "center" })])]),
      el("tbody", [el("tr", [el("td", [text("a")]), el("td", [text("1")])])]),
    ]),
    el("p", [el("a", [text("站点")], { href: "https://example.com", title: 'a "title"' }), text(" "), el("img", [], { src: "./a.png", alt: "图" })]),
  ]);
  assert.equal(
    md,
    '> 引用\n\n```ts\nconst x = 1;\n```\n\n| 名称 | 值 |\n| --- | :---: |\n| a | 1 |\n\n[站点](https://example.com "a \\"title\\"") ![图](./a.png)',
  );
});

test("contenteditable 的 div/br 与字面 Markdown 字符能安全写回", () => {
  const md = serializeMarkdown([el("div", [text("第一行"), el("br"), text("第二行")]), el("div", [text("# 不是标题")])]);
  assert.equal(md, "第一行\\\n第二行\n\n\\# 不是标题");
});

test("浏览器在行内元素周围插入的不间断空格写回为普通空格", () => {
  assert.equal(serializeMarkdown([el("p", [text("正文\u00a0"), el("a", [text("链接")], { href: "https://example.com" })])]), "正文 [链接](https://example.com)");
});

test("代码块首尾空行不会被裁掉", () => {
  assert.equal(serializeMarkdown([el("pre", [el("code", [text("\n\nalpha\n\n")])])]), "```\n\n\nalpha\n\n```");
});

test("代码行尾部空格不会被规范化", () => {
  assert.equal(serializeMarkdown([el("pre", [el("code", [text("alpha  \nbeta\t\n")])])]), "```\nalpha  \nbeta\t\n```");
});

test("脚注引用与定义能写回 Markdown", () => {
  const md = serializeMarkdown([
    el("p", [text("正文"), el("sup", [el("a", [text("1")], { href: "#1" })], { class: "footnote-reference" }), text("。")]),
    el("div", [el("sup", [text("1")], { class: "footnote-definition-label" }), el("p", [text("脚注说明。")])], { class: "footnote-definition", id: "1" }),
  ]);
  assert.equal(md, "正文[^1]。\n\n[^1]: 脚注说明。");
});

test("命名脚注用链接目标保留原标识", () => {
  const md = serializeMarkdown([
    el("p", [text("正文"), el("sup", [el("a", [text("1")], { href: "#note" })], { class: "footnote-reference" })]),
    el("div", [el("sup", [text("1")], { class: "footnote-definition-label" }), el("p", [text("说明")])], { class: "footnote-definition", id: "note" }),
  ]);
  assert.equal(md, "正文[^note]\n\n[^note]: 说明");
});

test("表格单元格内的换行保留为 br", () => {
  const md = serializeMarkdown([
    el("table", [el("thead", [el("tr", [el("th", [text("名称")])])]), el("tbody", [el("tr", [el("td", [text("a"), el("br"), text("b")])])])]),
  ]);
  assert.equal(md, "| 名称 |\n| --- |\n| a<br>b |");
});

test("字面分隔线与 setext 标记不会被重新解析成语法", () => {
  assert.equal(serializeMarkdown([el("p", [text("foo\n---\n===")])]), "foo\n\\---\n\\===");
});

test("链接目标里的空格与括号不会破坏 Markdown", () => {
  assert.equal(
    serializeMarkdown([el("p", [el("a", [text("链接")], { href: "https://example.com/a b(c)" })])]),
    "[链接](<https://example.com/a%20b(c)>)",
  );
});
