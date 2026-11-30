# 本地 Agent 发现与对话 · 设计规划

> 2026-11-30。用户新增要求：**要能发现本机装好的 agent，并且能在 Xin 里和它对话**。
>
> **落地调整（同日）**：在线模型取消，AI 改为独立页签（不再侧边抽屉），默认 agent 自动使用，不在 AI 页显示 agent 选择/「本地 Agent」标签；页签右键支持关闭所有/当前/左右，涉及 AI 或未保存内容先确认。本规划里的「模式切换 / agent 下拉」不再适用，保留作设计过程记录。
>
> **多 agent 工作台落地（2026-11-30 更晚）**：AI 页签重新加入 agent 切换（这是多 agent 必需的，不再是「本地 Agent 模式」），并加模型选择、权限分段、工具时间线、agent 卡片；Claude Code/OpenCode 已真机验证，Codex/Gemini CLI/Cursor Agent/Qwen Code 走实验适配器。老配置启动时自动按当前能力矩阵刷新 `chat/experimental`。
>
> 定位：Xin 不实现 agent 推理，只做**发现、进程托管、流式事件、对话 UI、MCP 工具注入**。agent 仍是用户本机安装的 Claude Code / OpenCode / 后续其他 CLI。
>
> 与 [项目分析工具-设计规划](项目分析工具-设计规划.md) 的关系：项目分析工具是“给 agent 用的工具”；本设计是“在 Xin 里把 agent 跑起来并和它对话”。同一套 MCP 工具对内嵌对话和外部 agent 都可用。

## 1. 目标与非目标

**目标**

- 自动发现本机可用的 agent CLI：名称、版本、真实可执行文件路径、是否支持对话。
- 在 Xin 的 AI 面板里选择 agent → 新建/继续会话 → 发消息 → 流式显示回答和工具动作 → 可停止。
- 会话可持久化、可恢复；多轮对话用 agent 自己的 session/resume。
- 自动给 agent 注入 Xin 的 MCP 工具（读页/写文档/项目分析），这样对话里可以直接操作 Xin。
- 支持手动指定 agent 路径（自动发现失败/绿色版/非标准安装）。
- 权限档位：只读分析 / 可写文档 / 完全（危险），默认不放开 shell 和文件修改。

**非目标**

- 不做模型推理、不做 agent loop、不内置 LLM SDK。
- 不管理 agent 的登录/API key；用用户自己的 Claude Code/OpenCode 登录态。
- 不解析 TUI 屏幕；只支持有 headless JSON 输出的 agent。
- 不保证所有 CLI 都适配；发现可以列出，但对话只对已适配的开放。

## 2. 本地 agent 发现

### 2.1 发现方式

1. 扫描 `PATH`（`where`/`which` 等价）+ 已知安装目录：
   - `%LOCALAPPDATA%\pi-node\current`（本机 claude/opencode 就在这里）
   - `%APPDATA%\npm`
   - `%LOCALAPPDATA%\Programs`
   - `~/.local/bin`、`/usr/local/bin`、`/opt/homebrew/bin`（跨平台预留）
2. 候选名：`claude`、`opencode`、`codex`、`gemini`、`cursor-agent`、`aider`、`qwen`、`dsh`。
3. 解析包装器：Windows 上 `claude.cmd/.ps1` 往往只是转发到
   `node_modules/@anthropic-ai/claude-code/bin/claude.exe`；
   `opencode.cmd/.ps1` 转发到 `node_modules/opencode-ai/bin/opencode.exe`。
   发现结果优先存**真实 exe**，避免 `cmd /C` 引号和编码问题；拿不到真实 exe 时退回包装器 + `cmd /C`。
4. 执行 `--version`（2~3s 超时）确认可执行并解析版本；不跑交互式命令、不触发登录。
5. 结果写配置 `agents`（机器级，不是工作区级）：路径、版本、kind、上次发现时间、是否支持对话、手动添加标记。

本机当前实测：

| agent | 版本 | 真实路径（示例） | 适配 |
|---|---|---|---|
| Claude Code | 2.1.327 | `...\pi-node\current\node_modules\@anthropic-ai\claude-code\bin\claude.exe` | 首期支持 |
| OpenCode | 1.19.6 | `...\pi-node\current\node_modules\opencode-ai\bin\opencode.exe` | 第二期支持 |

其他 CLI 发现后先标记“仅发现，未适配”，不显示为可选对话。

### 2.2 配置

```json
"agents": {
  "default": "claude",
  "items": [
    {
      "id": "claude",
      "name": "Claude Code",
      "kind": "claude",
      "path": "C:\\...\\claude.exe",
      "version": "2.1.327",
      "chat": true,
      "source": "auto",
      "last_seen": 1764...
    }
  ]
}
```

- `source`: `auto` / `manual`；用户手动添加的路径不因一次发现失败被删。
- `id` 稳定（kind 或手动 id），会话里引用它。
- 不存 API key；登录态在 agent 自己的配置里。

## 3. 对话适配器

统一接口（Rust）：

```rust
trait AgentAdapter {
    fn kind(&self) -> &str;
    fn build_turn(&self, ctx: &TurnCtx) -> Result<CommandSpec, String>;
    fn parse_line(&self, line: &str, ev: &mut Vec<AgentEvent>);
    fn session_id(&self, ev: &[AgentEvent]) -> Option<String>;
}
```

`TurnCtx`：prompt、cwd、permission、mcp_config_path、model、resume_session、system_prompt、预算/超时。
`AgentEvent`：`text` / `tool` / `system` / `result` / `error`。

### 3.1 Claude Code（首期）

- 首轮：
  ```
  claude.exe -p --output-format stream-json --verbose --include-partial-messages
    --session-id <uuid>
    --permission-mode <mode>
    --mcp-config <xin-mcp.json>
    --append-system-prompt <Xin 提示>
    [--model <m>] [--max-budget-usd <n>]
    <prompt>
  ```
- 后续轮：`--resume <session_id>`（session id 取首轮 init 事件或本地 uuid），prompt 换成新用户消息。
- `--include-partial-messages` 用来做逐字输出；没有 partial 时用 assistant message 整段。
- JSONL 事件按行解析：
  - `system/init` → 会话 id、模型、可用工具
  - `assistant` → 文本/工具调用
  - `user` → 工具结果（可折叠）
  - `result` → 结束、用量/费用、错误
- 工具动作只显示名称和关键参数（路径、命令、MCP 工具名），不把整个 JSON 塞到聊天正文。
- 取消：杀进程树（Windows Job Object），先尝试优雅结束，再强制。
- 超时：单轮可配（如 10 分钟）；超时杀进程并显示“已超时”。

### 3.2 OpenCode（第二期）

- 单轮：`opencode run --format json --dir <cwd> --model <provider/model> --agent <agent> [--session <id>] <prompt>`
- 首轮输出里拿 session id；后续用 `--session` 继续。
- 不使用 `--auto`；权限走 OpenCode 自己的配置，默认只读/文档写入。
- JSON 事件结构需要适配层单独解析；解析失败只显示原始文本，不阻塞。

## 4. MCP 注入（让对话能用 Xin 工具）

- 后端临时生成 MCP 配置（`%TEMP%\xin-agent\<id>.json`），内容：
  ```json
  { "mcpServers": { "xin": { "command": "<xin-mcp.exe>", "args": [] } } }
  ```
- Claude Code 通过 `--mcp-config` 加载；是否 `--strict-mcp-config` 做成选项：
  - 默认不 strict：保留用户已有的 MCP server；
  - “只用 Xin 工具”模式才 strict。
- 系统提示追加一段：你在 Xin 内运行；有 `xin` MCP 工具，可读当前页/写文档/做项目分析；需要人确认的步骤会提示用户去 Xin 的「项目分析」页。
- 进程退出/取消后删除临时配置；启动时清理上次残留。
- 如果临时配置里 `xin` 与用户已有同名 server 冲突，优先使用用户配置并提示；不静默覆盖。

## 5. 权限档位

headless 模式没人点“允许”，所以必须显式选：

| 档位 | Claude 参数（建议） | 能做什么 | 默认 |
|---|---|---|---|
| 只读分析 | `--permission-mode plan` + 读类工具 | 读代码、读 Xin 页、扫描/提案 | 项目分析默认 |
| 可写文档 | `--permission-mode dontAsk` + 允许 `mcp__xin__*`，禁止 `Edit/Write/Bash` | 调 Xin 工具写文档，不改源码 | 对话默认 |
| 完全 | `--permission-mode acceptEdits`/`bypassPermissions` + 用户确认 | 改文件、跑命令 | 不默认，红字警告 |

- 具体参数在 Claude Code 实测后定稿；如果 `plan` 下 MCP 写工具不可用，就退到 `dontAsk` + 明确工具白名单。
- OpenCode 用自己的 permission 配置，禁止默认 `--auto`。
- UI 每次新会话选档位；记住上次选择，但不默认切到“完全”。
- 发现阶段不判断登录；首次对话失败时显示 agent 原始错误，并提示“先在终端登录 claude/opencode”。

## 6. 进程与事件模型

- 后端 `agent.rs`：发现、runner、适配器、事件总线。
- 每个对话轮一个 stream id；`HashMap<stream_id, Child>` 管理子进程。
- stdout/stderr 用线程/异步读；stdout 按行解析，stderr 收集为诊断日志（最多 N KB）。
- 事件通过 Tauri `agent-event` 发给前端；bridge 模式通过 SSE 转发（和现有 `ai-delta/ai-done` 同一套机制）。
- 前端事件：
  - `agent-started`：agent/version/session_id
  - `agent-delta`：文本增量
  - `agent-tool`：工具动作（名称/参数摘要/状态）
  - `agent-done`：成功/失败/取消，用量/费用
- 应用退出时杀掉所有子进程；启动时清理孤儿进程（按记录的 pid/job 对象，尽力而为）。
- 会话历史落库（见 §7），工具事件存 `meta`，前端折叠展示。

## 7. 数据模型

在现有 `chat_session` / `chat_message` 上扩展（迁移用 `add_column_if_missing`）：

`chat_session` 新增：

- `kind TEXT NOT NULL DEFAULT 'api'`（`api` / `agent`）
- `agent_id TEXT`（发现项 id）
- `agent_session_id TEXT`（外部 agent 的会话 id，用于 resume）
- `cwd TEXT`（本轮工作目录）
- `permission TEXT`（只读/文档/完全）
- `model TEXT`

`chat_message` 新增：

- `meta TEXT`（工具事件/用量/错误；JSON，可空）

查询：

- `chat_session_open(page_id, kind, agent_id?)`：按当前页 + 模式找最近会话；
- 旧 API 聊天默认 `kind='api'`，历史不受影响；
- 本地 agent 会话按 agent/page 分组，避免和在线模型聊天混在一起。

## 8. UI

### 8.1 设置 → 本地 Agent

- 自动发现结果列表：名称、版本、路径、状态（可用/仅发现/未登录?）、默认单选。
- “重新扫描”“手动添加路径”“测试版本”（只跑 `--version`，不对话）。
- 默认权限档位、默认工作目录（当前项目/工作区）。
- 说明：登录/模型配置在 agent 自己那边，Xin 不代管。

### 8.2 AI 面板

- 顶部模式切换：`本地 Agent` / `在线模型`（在线模型保留，后续可退役）。
- 本地 Agent 模式：
  - agent 选择（名称+版本）
  - 工作目录：当前页所在工作区 / 已登记的项目根 / 手选目录
  - 权限档位：只读分析 / 可写文档 / 完全（带警告）
  - 新会话 / 历史会话；当前会话标题、agent、cwd
- 消息区：
  - 用户/助手文本；工具动作折叠条（读取文件、调用 `scan_project`、写文档）
  - 运行状态（启动/调用工具/生成中/完成/已停止/超时）
  - 最后一条助手消息可“插入当前文档”（复用现有 `insertMd`）
- 输入区：发送/停止；Enter 发送、Shift+Enter 换行；长文本不撑破面板。
- 错误：
  - 未登录：显示 agent 原始错误 + “请先在终端登录”
  - 版本不支持：禁用对话，提示升级
  - 权限被拒：显示哪个工具被拒，给出切换档位入口
- 项目分析入口：面板顶部/消息建议里“分析项目…”→ 选项目 → 发一条带 skill 的起始消息；模块确认仍在「项目分析」页。

## 9. 与项目分析的联动

- 内嵌 agent 调用的 MCP 工具与外部 agent 完全一致。
- 项目分析流程：
  1. 用户在 Xin 里对 agent 说“分析项目 X”；
  2. agent 调 `list_projects` / `scan_project`，读关键文件，`propose_modules`；
  3. 聊天里出现“等待你在项目分析页确认模块”；
  4. 用户在项目页确认；
  5. 用户回到聊天说“继续”，agent 调 `get_module_map` 继续逐模块分析、写文档；
  6. 项目页/聊天里都能看到进度和文档链接。
- 外部 agent（Claude Code/OpenCode 终端）走同一流程，只是没有 Xin 的聊天 UI。

## 10. MVP 与分期

**Phase 0（先让对话可用）**

1. 配置 `agents` + 发现命令 + 设置页列表/手动路径。
2. Claude Code adapter：单轮 `-p --output-format stream-json`，流式文本、工具动作、停止、超时。
3. AI 面板加“本地 Agent”模式：选 agent/cwd/权限，发送/停止。
4. 会话落库，支持刷新/重开。
5. 用 fake agent（一个输出 Claude 风格 JSONL 的小脚本）做无模型测试，再接真实 Claude Code。

**Phase 1（多轮和 Xin 工具）**

6. `--resume` 多轮、会话恢复、失败回退新会话。
7. 自动注入 xin-mcp 配置 + 系统提示；对话里能读写 Xin 页面。
8. 工具动作 UI、用量/费用、错误态。

**Phase 2（第二适配器/项目分析联通）**

9. OpenCode adapter。
10. 与项目分析工具（scan/confirm/analyze/write doc）联通；Skill/prompt 打包。
11. 现有在线模型聊天是否退役，按实际使用决定。

## 11. 验证

- 发现单测：临时目录放 fake `claude.cmd`/`claude.exe`，验证解析、版本超时、手动路径、包装器解析。
- Runner 单测：fake agent 输出固定 JSONL，验证事件映射、取消、超时、stderr 截断、进程清理。
- UI E2E：Vite dev + bridge，选 fake agent 发消息，看到流式文本/工具动作/停止；不花模型钱。
- 真实 pilot：Claude Code 已登录的本机，发一句“读一下当前工作区，列出 3 个页面”，验证流式、工具、MCP 注入、会话恢复；再跑一次项目分析起始流程。
- 不把 API key 写进 Xin；鉴权/安全加固不阻塞（沿用项目验收口径）。

## 12. 风险

- **headless 权限**：Claude 在没人应答时可能卡在权限提示；必须用显式权限模式 + 超时，不能默认 interactive。
- **登录态**：发现只能确认版本，不能确认已登录；首次对话失败要给人话提示。
- **CLI 版本/事件格式**：适配器按版本探测，解析失败降级为纯文本；不要假设字段永远存在。
- **Windows 包装器**：`.cmd` 引号/编码/控制台窗口；优先真实 exe，`CREATE_NO_WINDOW`，UTF-8 读取。
- **进程树**：agent 会 spawn 子进程；取消/退出要杀树，残留进程要清理。
- **成本**：每轮可能调用很多工具；加 `--max-budget-usd`/超时/轮次上限，UI 显示费用。
- **MCP 冲突**：用户已有 `xin` server 时不要覆盖；临时配置要清理。
- **会话恢复**：外部 session 过期/被删时回退新会话，并告知用户上下文已重置。
- **安全**：完全模式能改文件/跑命令；默认不开放，红字警告，cwd 限定项目根。
