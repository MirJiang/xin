# AI 对话内确认模块 · 验证报告

> 2026-12-01。模块范围的确认从「设置 → 项目」搬到 AI 对话里，中间走了三个版本：
> 1. **表格确认卡片**：对话里弹一张勾选/改名的表 —— 用户否掉（「模块归并不满意要调整呢？不确认就不能对话了吗？用正常问答确认就行」）；
> 2. **纯问答**：agent 把清单发对话里、用户随便说改哪块、同意后 agent 调 `confirm_modules` —— 用户接着问「如果搞之前的确认卡片，还能做到现在这样吗」；
> 3. **最终版**：**问答为主 + 可选卡片为辅**。卡片默认收成一行，不点完全不影响聊天和调整；点开才看表、点「确认」等价于对话里同意。

## 1. 现在的流程

**主路径（正常问答）**

1. `scan_project` / `propose_modules` 后 run 是 `pending_review`；
2. agent 把模块清单（key、业务名、路径、文件数）直接发在对话正文里，问「这样分可以吗？要合并/拆开/改名/去掉哪个？」；
3. 用户正常聊天回复：要调整 → agent 改 `modules` 再 `propose_modules` 覆盖；满意 → 说「可以 / 开始吧」；
4. 用户明确同意后 agent 调 `confirm_modules`（只传改过的项，没提到的默认保留），接着 `get_module_map` → 逐模块分析写文档。

**可选快捷卡片**

- **只属于发起它的会话**：提案按 `chat_session_id` 归属；agent 一轮结束（调过 scan/propose 后）自动把这一轮新产生的 pending 提案认领到当前会话。**新建会话/切到别的会话看不到旧卡片**，切回原会话还能看到；
- **同一个项目只保留一份待确认**：重新 `scan_project`（含 `force`）或重新 `propose_modules` 会把自己项目旧的 pending 提案标成 `superseded`；卡片查询同样按项目只取最新一份，不会出现重复卡片；
- 有 pending 提案时，对话底部出现一行：`› 待确认模块 ·「项目名」 3/3 —— 也可以在对话里直接说哪里要改`；
- 默认**收起**，只占 30px；点开才显示模块表（勾选 / 改名 / 文件数 / 路径）+「全选/反选」+「确认 N 个模块」；
- 点「确认」和 agent 调 `confirm_modules` 是**同一个后端动作**；确认后卡片自动消失（3s 轮询 `analysis_pending_runs`）；
- **不点卡片也能聊**：聊天输入、发送、agent 多轮完全不受影响；卡片只是跟着提案刷新，不遮正文、不拦发送；
- 点卡片确认后，只有当这张卡片是**当前对话刚提的提案**（最后一条 assistant 消息用过 scan_project/propose_modules、项目匹配）才会自动补一条「我已在 Xin 的确认卡片上确认…请直接用 get_module_map 继续」，否则只确认并提示「在对话里说继续即可」。

## 2. 代码改动

- 后端：`analysis::pending_runs(core, chat_session_id)` 按会话过滤；新增 `analysis::claim_runs(sessionId, since)`（把本轮开始后更新的 pending 提案认领到会话，`analysis_run` 加 `chat_session_id` 列）→ Tauri 命令 `analysis_pending_runs` / `analysis_claim_runs` + bridge 端点 + `api.analysisPendingRuns()` / `api.analysisClaimRuns()`；
- AI 面板：3s 轮询**当前会话**的待确认提案；每轮结束（`agent-done` / `agent-error`）用本轮开始时间认领新提案；新增**默认收起**的可选卡片（展开后勾选/改名/确认），确认走 `analysis_confirm_modules`；不 disable 输入框、不阻塞对话；
- **重复提案去重**：`scan_project` 新建 run 前把同项目旧的 `pending_review` 标成 `superseded`；`propose_modules` 成功后也把同项目其它 pending 提案标成 `superseded`；`pending_runs` 再按项目取最新一份兜底（老数据重复也不会多张卡片）；`get_analysis_status` 对 `superseded` 给「已被新提案取代」的提示；
- 提示词/工具描述继续以问答为准，并补充「如果 run 已经是 running（用户点过卡片），不要重复确认」：MCP `instructions`、`confirm_modules` 工具描述、本机 agent `SYSTEM_PROMPT`、外部 agent `SKILL.md`；
- **模块名中文化**：`scan_project` 自动生成的候选模块名按常见目录字典翻成中文（`auth`→登录鉴权、`billing`→计费、`user-center`→用户中心…；翻不出来保留英文，不硬造）；`propose_modules` 的 schema/提示词要求 agent 给**中文业务名**；
- 项目页保持「只显示分析中/已完成」：不展示待确认数据、不提供确认入口；
- `McpPanel` 保留「确认模块范围」逐工具开关。

## 3. 实测证据

### 3.1 构建/测试

- `cargo test --lib`：**102 passed / 0 failed / 1 ignored**（新增模块名中文化的单测）；`project_scan_confirm_and_write_doc` 覆盖 `confirm_from_overrides`（只传 `orders include=false`，断言其余默认保留）。
- `cargo check --all-targets`：通过。
- `pnpm exec tsc --noEmit`、`pnpm build`：通过。

### 3.2 卡片 UI（隔离数据目录 + 假 agent）

1. 造一个 `pending_review` 提案（4 个模块）后打开 AI 页签：卡片是**收起的一行**（`待确认模块 ·「项目」 4/4`），高度 30px；展开后的模块名是中文：`登录鉴权 / 计费 / 订单 / 用户中心`（`src/auth`、`src/billing`、`src/orders`、`src/user-center` 自动翻名）；
2. 在 pending 状态下直接发消息「先看看候选模块」：agent 正常回答，**卡片不动、对话没有被卡住**；
3. 点开卡片：3 个模块行（高 24px，勾选 + 可改名 + 文件数 + 路径），按钮「全选 / 反选」「确认 3 个模块」；
4. 点「确认 3 个模块」→ 服务端 `analysis_get_run` 变 `status=running`、3 个模块 `confirmed`、`analysis_pending_runs` 为空；卡片消失，对话里自动出现「我已在 Xin 的确认卡片上确认…请直接用 get_module_map 继续…」，agent 自动进入下一轮；
5. **会话归属**：一轮对话里由 bridge 更新 pending 提案（模拟 agent 调 scan/propose）→ 轮末自动认领到当前会话（`analysis_claim_runs` 返回 1，卡片出现）；点「新会话」后卡片消失（新会话 `analysis_pending_runs` = 0）；从历史切回原会话，卡片重新出现。
6. **重复提案去重**：同一个项目连续 `scan_project(force)` 三次（run 1/2/3）→ `get_analysis_run`：run1/run2 变 `superseded`、run3 是 `pending_review`；`analysis_claim_runs` 后 `analysis_pending_runs` 只返回 1 条（id=3），不会出现 3 张重复卡片。

### 3.3 对话路径（agent 自己确认）

同一份最终二进制，直接拉起 `xin-mcp.exe` 走 stdio JSON-RPC：`confirm_modules` 只传 `[{key:"orders", include:false}]`（模拟「把 orders 去掉，其他可以」）→ `status=running`，`auth: confirmed / orders: excluded`，`analysis_pending_runs` 为空。证明不点卡片、纯对话确认一样生效。

截图：[v16-chat-optional-card.png](assets/v16-chat-optional-card.png)（上方是对话确认，下方是可选卡片展开的样子）。

## 4. 已知边界

- 卡片只是**镜像/快捷方式**，不承担「必须点」的角色，并且**只属于发起它的 Xin 会话**：新建/切换会话看不到，切回原会话恢复；关掉 AI 页签时也不显示（提案还在库里），agent 在对话里确认的路径不受影响。外部终端 agent 发起的提案没有 Xin 会话，不会出现在卡片里（在它自己的终端里用问答 + `confirm_modules` 确认）。
- 点卡片后的自动续跑要求「这张卡片来自当前对话」；不满足时只确认、提示用户说「继续」。
- 重复提案的处理是「旧的标 `superseded`」而不是物理删除：历史 run 还在库里（`get_analysis_status` 会提示已被取代），项目页不展示；如果确实碰到老数据里同一个项目有多条 pending，卡片查询也只显示最新一份。
- 「用户同意」靠提示词约束（MCP 无法真实验证）；agent 若无视指令提前 `confirm_modules`，服务端会放行。按「功能可用即可、安全加固非必需」的口径接受。
- 提案仍以 `analysis_run`（`pending_review`）+ `analysis_module` 存库（后续 `save_module_analysis` 需要 run_id 和确认状态），只是项目页不展示。
- 确认后要再改模块范围不能改同一个 run，需要 `scan_project(force: true)` 开新 run 重走流程（文档按 doc_key 幂等更新）。

## 5. 文件

- `src-tauri/src/analysis.rs`（`pending_runs` 按会话 / `claim_runs` / 重复提案 `superseded` / `confirm_from_overrides` / 自动模块名中文化 / `status().next`）
- `src-tauri/src/mcp.rs`（`confirm_modules` 工具 + 流程说明/工具描述）
- `src-tauri/src/local_agent.rs`（SYSTEM_PROMPT）
- `src-tauri/src/core.rs`（`analysis_run.chat_session_id` 迁移 + 测试）
- `src-tauri/src/commands.rs`、`src-tauri/src/bridge.rs`（`analysis_pending_runs` / `analysis_claim_runs`）
- `src/api.ts`（`analysisPendingRuns` / `analysisClaimRuns`）
- `src/components/AiPanel.tsx`（按会话的可选确认卡片 + 轮末认领 + 对话确认自动续跑）
- `src/components/ProjectPanel.tsx`（项目页只显示分析中/已完成）
- `src/components/McpPanel.tsx`（确认模块范围工具开关）
- `src/app.css`（可选卡片样式，浅/深色都用变量）
- `docs/agent-skills/project-analysis/SKILL.md`、`docs/项目分析工具-设计规划.md`、`README.md`