# 本地 Agent 目录扩充 · 验证报告

> 2026-12-01。用户指出“只识别两个”的问题：不是只装了两个，而是识别目录太窄、设置页也只展示已装项。本轮把本地 agent 做成完整目录。

## 1. 支持目录（41 个）

| 类别 | Agent |
|---|---|
| 已验证 | Claude Code、OpenCode |
| Claude/Codex/Gemini 系 | Codex CLI、Gemini CLI、Cursor Agent、Qwen Code、iFlow CLI |
| 终端/编码代理 | Aider、Goose、Amp、Factory Droid、Cline、Kilo Code、Continue CLI、Plandex、Mentat、Open Interpreter、ShellGPT |
| 大厂 CLI | GitHub Copilot CLI、Amazon Q Developer、JetBrains Junie、Augment Auggie、Sourcegraph Cody、Tabnine、腾讯 CodeBuddy、字节 Trae Agent、阿里 Qoder、Moonshot Kimi、xAI Grok、Mistral Vibe、智谱 CodeGeeX |
| 自主/研究型 | OpenHands、SWE-agent、GPT Engineer、Smol Developer、Devika、AutoCodeRover |
| 其他 | Charm Crush、Roo Code、DeepSeek Harness、OpenClaw |

- 目录在 `src-tauri/src/local_agent.rs` 的 `AGENT_SPECS`，每项含 key/名称/二进制名/定位/安装命令/文档/family/命令模板。
- 扫描二进制名从目录自动展开；常见目录补了 pip `--user` Scripts、scoop shims、chocolatey、deno、go/bin、pnpm 等。

## 2. 识别与使用

- 设置 → 本地 Agent 现在展示**全部 41 个**：
  - 已安装的在上方，可设默认/移除；
  - 未安装的在「支持列表」，显示定位、安装命令、文档链接；
  - 每个标「可对话 / 实验可对话 / 仅识别」。
- 当前机器实测：目录 41 个，已发现 2 个（Claude Code 2.1.327、OpenCode 1.19.6），其余 39 个显示安装命令。
- **32 个有对话模板**：
  - 2 个已验证：Claude Code、OpenCode；
  - 30 个标「实验」：Codex、Gemini、Cursor、Qwen、Aider、Goose、Amp、Droid、Copilot、Q、Junie、Auggie、Cody、CodeBuddy、Trae、Qoder、Kimi、Grok、Vibe、CodeGeeX、Cline、Kilo、Continue、Plandex、Mentat、Interpreter、GPT Engineer、Smol、ShellGPT 等。
  - 文本型 CLI 走 stdout 文本流；特殊协议走 Claude/Codex/Gemini/OpenCode 适配器。
- **9 个仅识别**（没有稳定 headless 协议）：Crush、Tabnine、Roo、OpenHands、SWE-agent、Devika、AutoCodeRover、DeepSeek Harness、OpenClaw。

## 3. 验证

- `agent_catalog` 返回 **41** 项；`chat=true` 32 项，`experimental=true` 30 项，`chat=false` 9 项。
- `agent_discover` 仍正确返回 Claude Code/OpenCode，未把其他同名文件误认成 agent。
- 设置页实测：上方 2 个已装，下面「支持列表 39 个未安装」，显示安装命令和文档图标。
- `cargo test --lib local_agent::tests`：8 个测试通过，新增“目录至少 30 项、可对话至少 20 项、短二进制 q/cursor-agent/gpt-engineer 映射正确”。
- `pnpm exec tsc --noEmit` 通过。

## 4. 已知边界

- 30 个“实验可对话”只按各 CLI 常见 headless 参数写了模板，**没在真机逐个验证**；不同版本参数/输出可能变，失败会显示在对话里。优先使用已验证的 Claude Code/OpenCode。
- 9 个仅识别项只进入支持列表，不冒充可对话。
- 安装命令是参考命令（npm/pip/brew/curl），以各自官方文档为准。
- 自由文本 CLI 的输出可能包含进度/日志；Xin 按行显示，不做结构化解析。
- 只罗列 CLI/可执行入口；纯 GUI IDE（如 Windsurf/Zed 面板）不在目录里。

## 5. 文件

- `src-tauri/src/local_agent.rs`（41 项目录、发现、family、文本适配器）
- `src-tauri/src/commands.rs`、`bridge.rs`（`agent_catalog`）
- `src/api.ts`、`src/components/LocalAgents.tsx`、`src/agentMeta.ts`、`src/app.css`
- `README.md`
