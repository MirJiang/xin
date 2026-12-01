# 本地 Agent 工作台 · 验证报告

> 2026-11-30。目标：把本地 agent 识别/使用做得更接近 Orca / T3 Code 那种“选 agent → 选模型 → 带权限/目录对话 → 看工具和会话”的工作台，同时保持 Xin 的浅中性面板、Lucide 图标和现有页签结构。

## 1. 支持的 Agent

| Agent | 发现 | 对话 | 状态 |
|---|---|---|---|
| Claude Code | ✅ | ✅ | 真机验证（2.1.327） |
| OpenCode | ✅ | ✅ | 真机验证（1.19.6） |
| Codex | ✅ | ✅（实验） | 命令/事件按 codex exec --json 适配，未装真机 |
| Gemini CLI | ✅ | ✅（实验） | stream-json 适配，未装真机 |
| Cursor Agent | ✅ | ✅（实验） | Claude 风格 stream-json 适配，未装真机 |
| Qwen Code | ✅ | ✅（实验） | Gemini 风格适配，未装真机 |
| Aider / DSH | ✅ | 仅发现 | 无稳定 headless JSON 协议 |

- 发现范围：PATH、`%LOCALAPPDATA%\pi-node\current`、Programs、pnpm、npm、`~/.local/bin`、`~/.cargo/bin`、`~/.bun/bin`、`~/.volta/bin` 等。
- `.cmd/.ps1` 包装器尽量解析到真实 exe；版本用 `--version`，4s 超时。
- 老配置启动时自动刷新 `chat/experimental`（以前 OpenCode 被记成“仅发现”的配置会自动变成可对话）。
- 实验 agent 在 UI 标「实验」，不冒充已验证。

## 2. 使用

### 2.1 AI 页签

- 页头：`AI 助手` 后面直接跟模式切换 **对话 / 项目分析**。
  - **对话**：不显示目录，默认用当前工作区根目录。
  - **项目分析**：显示项目选择条（项目名 + 管理项目），用登记项目的源码目录；没有项目时给登记入口。
- Agent 选择移到底部输入框左侧：彩色字母块 + agent 名 + 下拉箭头，点开向上弹列表（版本、定位、默认、实验、管理入口）。
- 模型选择：输入框左侧；Claude 给 `sonnet/opus/haiku`；OpenCode 读 `opencode models`；其他常用名；默认「自动模型」。
- 不再显示目录输入框，也不再显示只读/写文档/完全权限行；**agent 固定完全权限**（用户要求）。
- 工具时间线：每个工具一张卡片（Read/Edit/Bash/MCP 图标 + 详情），显示本轮工具数。
- 会话：历史列表、新会话、清空；切 agent / 模式 / 项目自动恢复对应工作目录的最近会话；cwd 不一致会新建会话；切走/关闭页签会取消还在跑的进程。
- 输入框：Enter 发送、Shift+Enter 换行；空态按模式给 3 个建议 prompt。

### 2.2 普通对话的上下文包

- 不再把某个目录硬当唯一工作区：**对话模式**会把当前打开的页面、外部文件，以及接入的外部目录（vault）一起带给 agent。
- 页面路径由 `workspace + rel_path` 拼出；外部文件用它自己的绝对路径；目录取 vault 根。
- 上限 20 项；页面/外部文件优先，vault 补足；去重（Windows 路径不区分大小写）。
- 后端把它们拼成一段 `[用户当前在 Xin 里打开的内容]` 前缀放进 prompt；Claude 额外对文件父目录/目录加 `--add-dir`，这样 external 文件/目录也能读。
- AI 页只显示一枚 `上下文 N` 小胶囊（tooltip 是文件名），不显示路径；项目分析模式不启用这个上下文包，改用项目源码目录。
- 打开很多 tab 时不会把整库都塞进去，只带当前打开的这些。

### 2.3 设置 → 本地 Agent

- 每个 agent 一张横向卡片：字母块、名称、版本、可对话/仅发现/实验、定位、真实路径、默认 radio、移除。
- 顶部说明支持矩阵；重新扫描；手动加可执行文件路径。
- 第一次打开且没有配置时自动扫描。

## 3. 实测证据

- **OpenCode 真机**：`opencode run --format json --dir <ws> "只回复两个字：可以"` → `text` 事件「可以」、`step_finish` tokens；Xin 桥接 `agent_chat` 收到 `agent-delta`「可以」、`agent-done` session `ses_dd4a62c55ffe...`，error 为空。
- **OpenCode 多轮**：用上面 session `--session` 再问“我上一条说了什么”，回答「可以」，证明 resume 生效。
- **OpenCode 工具**：问“读 README.md 第一行”，收到 `tool_use read`，UI 工具卡片显示 `read` + 路径；回答 `# Demo`。
- **OpenCode 权限**：`OPENCODE_PERMISSION={"edit":"deny","bash":"deny"}` 下让它创建 `test.txt`，文件未创建，agent 回复“没有文件写入工具”，证明限制生效。
- **Claude Code 回归**：模型选 `haiku` 对话正常；MCP 注入后实际调用 `mcp__xin__list_projects`，返回项目列表（当前临时工作区无项目，返回 `[]`），证明重构后 claude_cmd 的 `--mcp-config/--allowedTools` 仍有效。
- **老配置刷新**：手动把 temp config 的 OpenCode `chat` 改回 `false`，重启 bridge 后 `settings_get` 返回 `chat: true`；`agent_models` 返回 Claude 的 sonnet/opus/haiku。
- **UI**：AI 页签页头 `AI 助手` 后显示 `对话 / 项目分析`；对话模式无目录、无权限行；项目分析模式只显示项目选择条（不显示路径）；底部输入框左侧是 agent 下拉（Claude Code / OpenCode），点开向上弹；模型下拉 4/57 项；agent 标记、消息 meta、工具卡片、设置页 agent 卡片正常。
- **模式实测**：切项目分析后项目条显示 `演示项目`，无目录字符串；用 OpenCode 在项目模式发“只回复 ok”，回答 `ok`，证明 cwd 走项目源码目录；切回对话后项目条消失。
- **普通对话上下文**：打开一个页面 + 一个外部文件，并接入一个 vault；AI 页显示 `上下文 3`（tooltip：上下文页面 / outside.txt / vault）；发送后 fake agent 的 argv 里出现 `--add-dir` 页面目录、外部文件父目录、vault 目录，prompt 以 `[用户当前在 Xin 里打开的内容]` 开头。AI 页本身不显示路径。
- **真实 Claude 读外部文件**：在同一上下文下问“读一下 outside.txt 第一行，只回答内容”，Claude 工具卡片显示 `Read .../outside.txt`，回答「外部文件内容」，证明 external 文件不是只在 prompt 里提一下，`--add-dir` 真放行了。

## 4. 构建/测试

- `pnpm exec tsc --noEmit`：通过。
- `pnpm build`：通过。
- `cargo check --lib` / `--all-targets`：通过。
- `cargo test --lib`：**93 passed / 0 failed / 1 ignored**（新增 8 个 agent 适配器/能力矩阵/刷新/上下文包测试）。
- `pnpm tauri build --no-bundle`：本轮重新构建 release。

## 5. 已知边界

- Codex/Gemini/Cursor/Qwen 只做了协议适配，未在本机真机跑过；标「实验」，异常先切 Claude/OpenCode。它们的 CLI 参数/JSON 事件随版本可能变化。
- Xin MCP 自动注入目前只给 Claude Code；OpenCode 需要在它自己的配置里加 `xin-mcp`，Codex/Gemini/Cursor/Qwen 同理。
- OpenCode 的权限限制能力还在后端，但当前 UI 按用户要求固定「完全」，不再暴露只读/写文档开关；OpenCode 会以 `--auto` 跑。
- Aider/DSH 只发现不对话。
- 模型列表里 OpenCode 可能有几十项，UI 用原生 select；后续可做搜索/分组。
- 普通对话上下文只覆盖「打开着的页面/外部文件 + 已接入的 vault 目录」，没接入的目录不会自动带；最多 20 项，超出按页面/外部文件优先。
- 项目分析模式不启用打开文件上下文，固定用选中项目的源码目录。
- 历史会话按 agent + 页面维度；项目模式会按 cwd 建新会话，但历史列表没有按项目过滤；切回同一项目可能看到别的项目的会话。

## 6. 文件

- `src-tauri/src/local_agent.rs`（多适配器/解析器/模型列表/权限命令）
- `src-tauri/src/commands.rs`、`bridge.rs`、`core.rs`（agent_models、refresh_flags）
- `src/components/AiPanel.tsx`（工作台 UI）
- `src/components/LocalAgents.tsx`（agent 卡片）
- `src/agentMeta.ts`（字母块/配色/定位）
- `src/api.ts`、`src/app.css`
- `README.md`
