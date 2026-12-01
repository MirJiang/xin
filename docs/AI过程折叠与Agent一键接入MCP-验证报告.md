# AI 过程折叠与 Agent 一键接入 MCP · 验证报告

> 2026-12-01。用户两个反馈：
> 1. AI 助手「本轮工具」在对话结束后还平铺展示、而且在最底部；应该跟「思考」一起放到回复最上面折叠，工具行也要压成一行，别一张卡占那么多空间。
> 2. 扫描到的 agent 要支持一键接入 MCP，并且能校验是否安装成功。

## 1. 改动

### 1.1 回复顶部的「思考与工具」折叠组

**原来**：工具是页面级的一个数组，所有轮次堆在消息列表末尾（`本轮工具 N` + 每工具一张带边框卡片），刷新/结束后还留在最底部；工具与它所属的那条回复没有关系。

**现在**：

- 工具和思考都挂在**当前这条 assistant 消息**上（`Msg.tools` / `Msg.think`），渲染在这条回复的最上面、`msg-meta` 下面。
- 默认折叠：**生成中自动展开**（能实时看到在调什么工具），**本轮结束后自动收起**；点标题可手动展开/收起，手动状态只对该条消息生效。
- 工具行压成单行：`图标 + 名称 + 参数摘要`，高度固定 21px，摘要超长省略（`title` 里看全文）；不再有卡片边框和两行结构。
- 思考内容放在同一折叠组里（左侧细线 + 小字，最高 132px 内部滚动），和工具共用一个标题栏；标题栏一行显示 `思考与工具` + `思考 · N 个工具`。
- 新增 `agent-thinking` 事件，三个适配器都接：
  - Claude Code：`stream_event/content_block_delta/thinking_delta` 流式增量，或 assistant 整段的 `thinking` 块（有流式增量时不重复）；
  - OpenCode：`reasoning` part（有则显示，没有不影响）；
  - Codex：`item.completed` 里的 `reasoning/thinking` item。
- 历史会话仍然只落文本（工具/思考不写库）：重开历史时没有过程组，符合「本轮工具」的定位。

### 1.2 本地 Agent 一键接入 Xin MCP + 校验

新增 `src-tauri/src/agent_mcp.rs`，四个命令（Tauri + bridge 同款）：

| 命令 | 作用 |
|---|---|
| `agent_mcp_status` | 只读配置：这个 agent 支不支持、接没接、配置文件在哪（不起进程，设置页行内直接显示） |
| `agent_mcp_install` | 备份 → 写配置 → **立刻校验**（返回 `checks` + `summary`） |
| `agent_mcp_verify` | 不改配置，只重新校验 |
| `agent_mcp_remove` | 从 agent 配置里删掉 `xin`（不卸载 agent） |

支持范围：

- **Claude Code：自动注入，不写配置**。Xin 对话本来就用 `--mcp-config` 临时注入；再往 `~/.claude.json` 写一份会和它重名，所以状态只显示「MCP 自动注入」，不提供开关。
- **OpenCode**：写 `~/.config/opencode/opencode.jsonc`（已有 `opencode.json` 则改那个）的 `mcp.xin = { type: "local", command: [exe], enabled: true }`。
- **Codex**：`~/.codex/config.toml` 追加 `[mcp_servers.xin]`（重复安装只保留一段）。
- **Gemini CLI / Qwen Code**：`~/.gemini/settings.json` / `~/.qwen/settings.json` 的 `mcpServers.xin`。
- **Cursor Agent**：`~/.cursor/mcp.json` 的 `mcpServers.xin`。
- 其余 agent（Aider/Goose/…）显示「MCP 暂无」，并指引到「MCP 权限」页复制配置手动加。

写盘安全：写前把原文件备份到 `%LOCALAPPDATA%\xin\agent-mcp\<kind>-<时间戳>-<文件名>.bak`；JSONC 用「字符串感知」的注释/尾逗号清理后再合并（不会把 URL 里的 `//` 当注释），写回为合法 JSON。

**校验分三层，失败能指出是哪一步**：

1. **配置文件**：回读确认 `xin` 条目存在，且命令指向当前这份 `xin-mcp.exe`（路径不一致会提示重新接入）；
2. **MCP 握手**：直接拉起 `xin-mcp`，发 `initialize` + `tools/list`，确认服务真能启动、返回工具数（本次 22 个）；
3. **agent 自检**：对已知有非交互命令的 CLI 跑 `opencode mcp list`，看它自己是否认到 `xin connected`（Claude 走自动注入，不需要；其余 CLI 暂无可靠的一次性检查，只做前两层）。

UI：

- 设置 → 本地 Agent：每行 name 区显示 MCP 胶囊（`MCP 自动注入` / `MCP 已接入` / `MCP 未接入` / `MCP 暂无`），行尾按钮 `一键接入 MCP` / `校验` + `移除 MCP`；校验结果（✓/✗ 三项 + 结论 + 配置文件路径）展开在该行下面。
- AI 面板底部 agent 弹层：当前 agent 的 MCP 状态 + `一键接入 MCP` / `重新校验`，接完直接在弹层里显示结论，不用跳设置。

## 2. 实测证据

### 2.1 构建/测试

- `cargo test --lib`：**101 passed / 0 failed / 1 ignored**（新增 7 个：JSONC 清理、OpenCode/Codex/Gemini 配置往返、配置路径、thinking 事件）；
- `cargo check --all-targets`：通过；
- `pnpm exec tsc --noEmit`：通过；
- `pnpm build`：通过（`dist/`，1.6s）。

### 2.2 AI 面板（fake agent，固定 JSONL 流）

用 `%TEMP%\xin-fake-agent\claude.cmd`（输出 Claude stream-json：3 段 thinking_delta → 3 个 tool_use → result）接入后实测：

- 生成中：`思考与工具 | 正在 read`，`aria-expanded=true`、有呼吸点、工具行随事件增长；
- 结束后：自动变为 `思考与工具 | 思考 · 3 个工具` 且 `aria-expanded=false`，位置在这条回复最上面（不再是页面底部）；
- 点开：3 行工具，实测高度都是 **21px**、单行（`read D:\demo\README.md`、`Bash Get-ChildItem …`、`mcp__xin__list_pages {"limit":20}`），思考块独立小字区。

截图：[v13-ai-process-tools.png](assets/v13-ai-process-tools.png)（真实 OpenCode 调用 xin 工具后收起的形态）。

### 2.3 真实 OpenCode：一键接入 → agent 认可 → 对话里真正调到 Xin 工具

1. AI 面板弹层点「一键接入 MCP」，返回：`接入成功，校验通过：opencode 识别到 xin（connected），xin-mcp 握手正常（22 个工具）`；
2. 系统侧复核：`~/.config/opencode/opencode.jsonc` 出现 `mcp.xin`；`opencode mcp list` → `✓ xin connected`；
3. 在 Xin 里用 OpenCode（`opencode/deepseek-v4.1-flash-free`）问「用 xin 的 list_pages 工具列出前 3 个页面标题」，回答是工作区真实页面标题（未命名 2 / 未命名 / 235），工具组里显示 `xin_list_pages` —— 证明不只是配置写进去了，对话里确实用上了 Xin MCP；
4. 设置页点「移除 MCP」→ `opencode mcp list` 变回 `No MCP servers configured`、行内变回「MCP 未接入」；再点「一键接入 MCP」又通过校验（移除/重装往返正常）；
5. 备份目录生成了 3 份（安装/重装/移除前的 `opencode.jsonc`）。

截图：[v13-agent-mcp.png](assets/v13-agent-mcp.png)（设置行 + 三项校验 + 结论）。

## 3. 已知边界

- Claude Code 只做「自动注入」展示，不写用户级配置（避免和 `--mcp-config` 重名）；想让它终端里也有 xin，仍用「MCP 权限」页一键复制。
- Codex / Gemini / Qwen / Cursor 的配置写入有单测，但本机没装这些 CLI，**未做真机端到端**；它们的「agent 自检」暂未实现（只做配置回读 + MCP 握手），装好后可以先看握手和配置两项，必要时补 `mcp list` 检查。
- OpenCode 的 `.jsonc` 是解析后重写的，**注释和键顺序不保留**（写前有 `.bak`）；纯 JSON 文件同理。
- 工具/思考不进会话历史（符合「本轮」语义）；Claude 的思考只在 CLI 真的吐 `thinking_delta` 时出现（是否开扩展思考由 agent 侧决定）。
- 一键接入只改 agent 自己的用户级配置，不碰项目级配置；同一个 agent 多处配置时以它自己的优先级为准。

## 4. 文件

- `src-tauri/src/agent_mcp.rs`（新增：配置位置/写入/备份/三层校验/移除）
- `src-tauri/src/local_agent.rs`（thinking 解析 + `command_for`/`quiet` 供复用）
- `src-tauri/src/lib.rs`、`src-tauri/src/commands.rs`、`src-tauri/src/bridge.rs`（模块注册、4 个命令、`agent-thinking` 事件）
- `src/api.ts`（`Msg.tools/think`、`agent-thinking`、`agent_mcp_*` + 类型）
- `src/components/AiPanel.tsx`（过程折叠组、紧凑工具行、弹层 MCP 快捷接入）
- `src/components/LocalAgents.tsx`（MCP 状态胶囊、一键接入/校验/移除 + 结果面板）
- `src/app.css`（折叠组与 MCP 面板样式，浅/深色都用变量）
- `README.md`（功能描述、验证报告索引）