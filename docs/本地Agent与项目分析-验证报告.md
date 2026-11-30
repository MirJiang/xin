# 本地 Agent 发现/对话 + 项目分析工具 · 验证报告

> 2026-11-30。按用户规划实现两块：
> ① 发现本机 agent，并在 Xin 里对话；
> ② 项目分析做成 MCP 工具给外部 agent（也能被 Xin 内嵌 agent 调用）：登记源码目录、扫描候选模块、人工确认、逐模块分析写文档。

## 1. 已实现

### 1.1 本地 Agent

- **发现**：扫 PATH + 常见安装目录（`%LOCALAPPDATA%\pi-node\current`、`%APPDATA%\npm` 等），候选 `claude/opencode/codex/gemini/...`；把 `.cmd/.ps1` 包装器解析到真实 `node_modules/.../*.exe`，跑 `--version`；可手动加路径、设默认。
- 本机实测发现：
  - Claude Code **2.1.327 (Claude Code)**，真实 exe `@anthropic-ai/claude-code/bin/claude.exe`，可对话；
  - OpenCode **1.19.6**，真实 exe `opencode-ai/bin/opencode.exe`，当前标记“仅发现”（第二适配器未做）。
- **对话**：AI 面板新增「本地 Agent」模式；Claude Code 以 headless `-p --output-format stream-json --include-partial-messages` 运行，流式文本、工具动作、停止、180s 硬超时；多轮用 `--resume`。
- **MCP 注入**：每轮临时生成 `xin` MCP 配置，`--allowedTools` 放行 `mcp__xin__*` + Read/Grep/Glob/LS/ToolSearch；只读模式只放行读工具，文档模式加放行项目分析写工具，`--disallowedTools Edit/Write/Bash`；完全模式才 `bypassPermissions`。
- **会话持久化**：`agent_session` / `agent_message`；存 agent、外部 session id、cwd、权限、消息；刷新/重开能接上。
- 设置 → 本地 Agent：列表、默认、重新扫描、手动添加、移除（不卸载）。

### 1.2 项目分析工具（MCP）

新增 MCP 工具：

`list_projects / scan_project / propose_modules / get_module_map / save_module_analysis / write_project_doc / get_analysis_status`

- **项目登记**（GUI）：名称、一个或多个源码根、排除规则、简介；保存时在当前工作区自动建同名文档目录（重名自动 ` 2`），存 `project.folder_id`。
- **扫描**（确定性，Rust）：文件树/语言/入口/候选模块；不调 LLM。
- **提案 + 人工确认**：agent `propose_modules` → `pending_review`；**确认只能由 Xin GUI 的 Tauri command 完成**，MCP 不能自确认；未确认调用 `save_module_analysis` 会被拒绝。
- **逐模块分析**：schema 含 purpose/entry_points/business_rules/data_models/edge_cases/open_questions；证据递归校验 `path` 存在、`line` 越界、`quote` 是否命中；返回 warnings。
- **文档**：模块文档由 Xin 固定模板渲染，写到 `<项目目录>/模块/<模块名>`；总览/业务流/术语用 `write_project_doc`；`doc_key` 幂等；用户改过的页面返回 `DOC_CONFLICT:<rev>`，不覆盖。
- **GUI**：设置 → 项目分析：项目列表/添加、文档目录、pending 模块勾选/改名/确认、模块状态、证据警告数、文档列表点击打开。
- **Skill**：`docs/agent-skills/project-analysis/SKILL.md`，外部 agent 按工具顺序执行并等待人工确认。

## 2. 数据

当前工作区新增表：`project`、`project_root`、`analysis_run`、`analysis_module`、`project_doc`；本地 agent 会话：`agent_session`、`agent_message`。老工作区打开时 `CREATE TABLE IF NOT EXISTS` 自动补，不影响旧数据。

## 3. 实测证据

### 3.1 本地 Agent

- `agent_discover`：Claude Code + OpenCode 均被发现，版本/真实路径正确。
- fake agent（输出 Claude 风格 JSONL）：`agent-started/agent-delta/agent-tool/agent-done` 全部收到；UI 显示用户消息、助手文本、`Read · src/main.rs` 工具条、状态“完成”。
- 真实 Claude Code：
  - 单轮 prompt“只回复两个字：可以。” → `started(session f5920d29…)`、两条 delta、`done`（cost $0.0869）；
  - 第二轮带 `--resume f5920d29…` → 正确回答“可以”，证明多轮；
  - 开启 MCP 注入 + `--allowedTools` 后，agent 实际调用 `mcp__xin__list_projects`，返回“示例项目（id:1）/ 简介 / 根目录 / 最近 run 2”，证明 Xin 工具在对话里可用。
- 会话落库：`agent_sessions` 返回 fake 会话，`external_id=fake-session-1`，消息 2 条；刷新页面后切回 fake agent，消息正确恢复。

### 3.2 项目分析

用 `%TEMP%\xin-project-sample` 小样例（auth/orders/billing）：

- `project_add` → 自动建工作区目录 `示例项目`；`folder_id=1`。
- `scan_project` → 4 个候选模块（auth 2 / orders 2 / billing 1 / root 1），run `pending_review`。
- `propose_modules` → 4 个业务模块，run 仍 pending。
- 未确认直接 `save_module_analysis` → **被拒绝**（“模块范围还没确认”）。
- GUI 确认 → run `running`，3 个 confirmed、1 个 excluded（excluded 走后端 API 验证；浏览器自动化点 checkbox 没稳定触发 React onChange，真实鼠标点击走的是同一 onChange）。
- `save_module_analysis(auth)` → `warnings=[]`，自动写 `示例项目/模块/登录与会话`，页面 rev 0。
- orders/billing 保存后，`get_analysis_status`：`modules_analyzed=3/3`、`docs=3`、run `done`。
- 用户用 `page_save` 改过模块页后再保存分析 → 返回 `DOC_CONFLICT:1`，不覆盖。
- `write_project_doc(overview)` → 创建 `示例项目/项目总览`；`analysis_project_docs` 返回 4 篇文档。
- 设置 → 项目分析 GUI：项目列表、pending 模块（名称/文件数/路径）、确认按钮、确认后状态、文档列表点击打开 `项目总览` 页面均正常。
- “添加项目”GUI：浏览器调试模式下 `vaultPick` 无系统对话框，自动退回手输路径；填路径后创建项目、自动建 `GUI 示例` 文档目录，成功。

### 3.3 MCP stdio

`tools/list` 返回新增 7 个工具；`tools/call list_projects` 和 `get_analysis_status` 通过真实 `xin-mcp.exe` 调用成功。

## 4. 构建 / 测试

- `pnpm exec tsc --noEmit`：通过。
- `pnpm build`：通过（Vite 8.4.0，~1s）。
- `cargo test --lib`：**86 passed / 0 failed / 1 ignored**（新增 `project_scan_confirm_and_write_doc`，覆盖扫描→提案→未确认拒绝→确认→分析/写文档→幂等更新）。
- `cargo build --bin xin --bin xin-mcp`：通过（仅保留 `bridge.rs` 原有 `split_off` 未使用返回值警告）。
- `pnpm tauri build --no-bundle`：通过，release 版在 `src-tauri/target/release/xin.exe`（含最新前端与 `xin-mcp` sidecar，2m14s）。可直接运行验收；没有替换已安装的旧版本。

## 5. 已知边界

- OpenCode 只“发现”，对话适配器第二期；当前只有 Claude Code 可对话。
- 项目根目录/简介登记后暂无编辑 UI（`project_update` 后端已有）；删除项目不删源码/文档。
- 跨模块业务流、增量分析（只重跑变化模块）、文档冲突的 GUI 处理未做；当前由 agent 调 `force` 或用户处理。
- 文档目录被删后没有“一键修复”，需重新登记/改 `folder_id`。
- 外部 agent 必须自己配置 `xin-mcp`；Xin 内嵌 agent 会自动注入。
- 已安装 release 版需要重新打包才生效；本轮验证用 `vite dev + xin.exe --bridge`。

## 6. 主要文件

- `src-tauri/src/local_agent.rs`、`src-tauri/src/analysis.rs`
- `src-tauri/src/commands.rs`、`bridge.rs`、`mcp.rs`、`core.rs`、`lib.rs`
- `src/components/AiPanel.tsx`、`LocalAgents.tsx`、`ProjectPanel.tsx`、`SettingsPage.tsx`、`McpPanel.tsx`
- `src/api.ts`、`src/App.tsx`、`src/app.css`
- `docs/本地Agent发现与对话-设计规划.md`、`docs/项目分析工具-设计规划.md`、`docs/agent-skills/project-analysis/SKILL.md`
