# AI 输出 Markdown 渲染 · 验证报告

> 2026-12-01。用户反馈 AI 输出内容渲染有问题；本轮把普通文本气泡改成安全 Markdown 渲染，覆盖常见格式。

## 1. 实现

- 新增 `AiMarkdown` 组件，复用 Rust 侧 `preview::md_to_html`（原本 FilePane 预览在用）：
  - 过滤原始 HTML；
  - 过滤 `javascript:` / `data:` 等危险链接；
  - 支持标题、粗斜体、删除线、行内代码、代码块、有序/无序列表、嵌套列表、任务列表、表格、引用、分割线、链接、图片、脚注。
- 代码块用现有 `ext_highlight` 着色（Rust 侧自己转义，安全），支持 JSON/JS/TS/Rust/Python/SQL/Shell/HTML/CSS 等常见语言。
- 流式过程中仍显示纯文本（避免每来一个 token 都请求一次后端）；回答完成后格式化。
- 外部 http/https/mailto 链接改为 `window.open` 新开，避免点击后把整个 Xin 窗口导航走；锚点保持页内跳转。
- 表格横向过长时可滚动；任务列表去掉多余圆点，checkbox 对齐。
- 空内容/后端渲染失败时退回纯文本 `<pre>`，不丢内容。

## 2. 实测

用 fake agent 输出一段包含以下内容的回答：

```md
# 测试标题
**粗体**、`inline code`、[链接](https://example.com)
- 列表
- [x] 已完成
- [ ] 未完成
| 名称 | 数量 |
| --- | ---: |
| 苹果 | 2 |
```json
{"ok": true, "n": 1}
```

浏览器实测 DOM：

- `h1=1`、`h2=3`、`table=1`、`pre=1`、`input[type=checkbox]=2`、`a=2`
- 代码块出现 `hl-s` / `hl-k` / `hl-n` 高亮 span；
- 任务列表 `list-style: none`，无多余圆点；
- 截图见对话页：标题层级、表格边框、代码块 JSON 着色、引用、任务列表、链接均正常。

后端补充测试：`markdown_tables_tasks_and_footnotes` 验证表格、任务列表、脚注输出。

## 3. 验证

- `cargo test --lib`：**94 passed / 0 failed / 1 ignored**（新增 Markdown 格式测试）。
- `pnpm exec tsc --noEmit`、`pnpm build` 通过。
- `pnpm tauri build --no-bundle` 通过。

## 4. 已知边界

- 不支持 Mermaid、LaTeX/KaTeX、原始 HTML（安全考虑会剥离）。
- CSV/TSV 代码块按代码显示，不会自动转表格；Markdown 表格正常渲染。
- 代码高亮是轻量规则着色，不是语言服务器级精确高亮。
- 超宽表格横向滚动，不自动折行。
- 链接用 `window.open`，实际由系统/WebView 决定外部打开方式。

## 5. 文件

- `src/components/AiMarkdown.tsx`（新增）
- `src/components/AiPanel.tsx`（完成后使用 Markdown）
- `src/app.css`（`.ai-md` 样式）
- `src-tauri/src/preview.rs`（格式测试）
- `README.md`
