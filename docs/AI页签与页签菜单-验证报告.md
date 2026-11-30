# AI 页签化 + 页签关闭菜单 · 验证报告

> 2026-11-30。用户要求：取消在线模型、只保留本地 agent；不再显示「本地 Agent」选择；机器人图标把 AI 从侧边栏改为**像文件一样的页签**；页签右键菜单支持关闭所有/当前/右侧/左侧，涉及未保存或 AI 页签时先确认。

## 1. 改动

### 1.1 取消在线模型

- AI 面板移除「在线模型 / 本地 Agent」模式切换、provider/模型下拉、总结/整理/续写按钮和在线聊天路径。
- AI 页签只走本机 agent（默认 agent，不再显示 agent 选择器/版本/"本地 Agent"标签）。
- 设置左侧导航移除「模型」入口；只保留 常规 / 本地 Agent / 项目分析 / 快捷键 / MCP / 关于。
- 后端旧的 AI HTTP 通道代码暂未删除（已不在任何 UI 暴露）；避免动配置/AI 历史数据。

### 1.2 AI 变成页签

- `Tab` 增加 `kind: "ai"`；AI 单例页签（id 0），`openAiTab()` 复用/追加。
- 顶栏机器人图标不再切换右侧抽屉，改为打开/聚焦 AI 页签。
- `App` 内容区按页签渲染 `<AiPanel />` 整页；侧边 `.ai-panel` 抽屉、拖动宽度、关闭按钮移除。
- AI 页签参与页签记忆（`tabs_save/tabs_list`）和恢复，刷新/重启能回到 AI 页签。
- AI 页签关闭/切走时取消正在跑的 agent 子进程。

### 1.3 页签右键菜单

- 页签 `onContextMenu`：**关闭所有 / 关闭当前 / 关闭右侧 / 关闭左侧**；无目标时置灰。
- 涉及 AI 页签、未保存页面（`dirtyTabs`）或未保存外部文件（`extDirty`）时，先弹应用内确认；无风险直接关闭。
- 关闭当前页签后优先切右邻，其次左邻；关闭所有后回到空态。
- 中键关闭和页签 × 也走同一套确认逻辑。

### 1.4 未保存与切页

- 编辑器 `onChange` 标记 `dirtyTabs["page:<id>"]`，保存成功清除；页签 dirty 点可显示。
- 编辑器卸载（切/关页签）时若还有 dirty，立即 `page_save` 落盘，避免 800ms 防抖定时器被清掉导致丢内容。
- `openPage` 改为移除页面 query 缓存，切回页签重新加载，避免 EditorPane 用旧 blocks 定格（实测切走再切回 H1 会停留在旧文本）。

## 2. 实测

代理浏览器 + Vite dev + `xin.exe --bridge`：

- 点机器人：出现「AI 助手」页签，内容区整页显示 AI；右侧无 `.ai-panel`，无模式切换/agent 下拉/在线模型字样；AI 文本里不再出现「本地 Agent」。
- 设置左侧：常规 / 本地 Agent / 项目分析 / 快捷键 / MCP 权限 / 关于；**无「模型」**。
- AI 页签右键：关闭所有 / 关闭当前 / 关闭右侧（置灰）/ 关闭左侧；点「关闭当前」出现确认「其中包含：AI 页签」；确认后 AI 页签消失，回到页面页签。
- 多页签（页面1、页面2、AI）右键页面1「关闭右侧」：确认包含 AI 页签；确认后只剩页面1。
- 页面编辑后 <800ms 关闭页签：出现确认「其中包含：1 个未保存的页面」；取消后页面仍在，切走/切回内容保存正确。
- 刷新后页签恢复：页面 + AI 页签都回来；AI 页签再打开时历史消息仍在（fake agent 会话）。
- fake agent 在 AI 页签里流式回答正常，状态「完成」；页签切换/关闭后无残留进程。

## 3. 构建 / 测试

- `pnpm exec tsc --noEmit`：通过。
- `pnpm build`：通过（Vite 8.4.0）。
- `cargo test --lib`：**86 passed / 0 failed / 1 ignored**（本批未改后端分析逻辑；tabs kind 仍按字符串存）。
- `pnpm tauri build --no-bundle`：通过，release 在 `src-tauri/target/release/xin.exe`。

## 4. 已知边界

- 后端旧在线模型代码（`ai.rs`、`ai_*` commands、SettingsPage 里不可达的 `modelsSec`）留着未删；UI 不再暴露，后续需要可做一次纯删除清理。
- OpenCode 仍只发现，对话适配器未接。
- 未保存页面的关闭确认文案是保守提示「会丢失」，但实际卸载会先尝试保存；外部文件未保存仍按原逻辑提示。
- AI 页签是工作区级会话，不绑定具体页面；项目分析仍走 Settings → 项目分析确认。

## 5. 文件

- `src/store.ts`（Tab ai / dirtyTabs / openAiTab / keepTabs）
- `src/App.tsx`（AI 页签渲染、关闭菜单、确认、缓存）
- `src/components/TopBar.tsx`（机器人打开 AI 页签）
- `src/components/TabStrip.tsx`（AI 图标/标题、dirty、右键菜单）
- `src/components/AiPanel.tsx`（重写为本地 agent 页签）
- `src/components/SettingsPage.tsx`（移除模型入口）
- `src/components/EditorPane.tsx`（dirty 标记 + 卸载保存）
- `src/app.css`（AI 页签页样式）
- `README.md`
