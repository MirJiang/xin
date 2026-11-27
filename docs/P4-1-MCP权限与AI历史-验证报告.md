# P4-1 MCP 权限/审批 + AI 聊天历史 · 验证报告

> 2026-11-27 · 结论：**①MCP 权限管理（只读/读写/全部 + 逐工具开关）②MCP 写操作审批 ③AI 聊天历史持久化** 全部实测通过
> 本批属用户「A3/A4/B + 设置里管 MCP 权限」的落地（A3 提醒通知、C 系列另批）。

## 1. MCP 权限管理（含设置面板）

| 项 | 实现 |
|---|---|
| 配置模型 | `Config.mcp = { enabled, policy: "read"\|"rw"\|"all", tools: {name: bool}, approval: bool }`，随 config.json 持久化 |
| 能力分级 | 工具分三类：只读（list_pages/read_page/search/db_list/list_tasks/list_pending…）、写入（create_page/update_page/create_task/update_task）、危险（trash_purge/page_purge/row_delete/db_delete/field_delete） |
| 校验点 | `Core::check_mcp_permission` 在**每次 MCP 工具调用**前执行；未通过直接返回中文原因（含当前级别与如何放宽） |
| 逐工具优先 | 显式 `tools[name]` 开关**覆盖**级别：`true` 放行、`false` 拒绝；未配置才看级别 |
| 总开关 | `enabled=false` 时连只读工具也拒绝 |
| 设置 UI | 设置 → **MCP 权限**：启用开关、能力级别下拉、9 个工具逐项勾选（标 读/写），底部显示当前生效口径 |

实测（`scripts/p4-mcp-perm-test.cjs`，真实 MCP stdio + bridge）：
```
ok - read policy blocks create_page: 当前 MCP 权限为「只读」，不允许 写入 类工具 create_page…
ok - read policy allows list_pages
ok - per-tool override lets create_page through
ok - disabled MCP denies even reads
```

## 2. MCP 写操作审批（含 payload 预览）

| 项 | 实现 |
|---|---|
| 开关 | `mcp.approval = true` |
| 行为 | 写/危险类工具**不落盘**，改为入 `mcp_pending` 队列，返回 `{queued:true, pending_id, message}` 给 agent |
| 队列存储 | SQLite `mcp_pending(id, tool, args, created, status, result)` |
| UI | 设置 → MCP 权限 → 待审批列表：显示 `#id`、工具名、**完整 args JSON（payload 预览）**、状态；批准/拒绝按钮 |
| 批准语义 | 批准后按原参数执行同一工具（走 `run_tool_approved`），结果写回 `result`；重复批准报「该操作已处理」 |

实测：
```
ok - write is queued, not applied
ok - page not created before approval
ok - no file on disk before approval
ok - queue shows pending write
ok - approve executes the queued tool
ok - approved write lands on disk
ok - queue entry marked approved
ok - approving twice is refused
ok - rejected entry marked rejected
ok - rejected write never lands on disk
```

## 3. AI 聊天历史持久化（规格 §5 chat_session / chat_message）

| 项 | 实现 |
|---|---|
| 表 | `chat_session(id, page_id, title, created, mtime)`、`chat_message(id, session_id, role, content, created)` |
| 会话归属 | 按当前页面取最近会话；没有则自动建（页面会话/新会话） |
| 标题 | 首条用户消息前 24 字自动作标题（AppFlowy 风格） |
| 落库时机 | 发送时立刻写 user；流式结束写 assistant（失败/出错不写，避免污染历史） |
| UI | AI 面板新增 历史/新会话/清空 三个按钮；历史列表可切换会话（含日期） |

实测（CDP + bridge + mock provider）：发一条 → `chat_sessions` 出现 `{id:1, page_id:4, title:"历史持久化测试"}`；刷新页面重开该页 → 面板恢复该条；再发一条 → `chat_session_get(1)` 里 user×2 + assistant×1 完整有序。

## 4. 顺手修掉的问题

1. **测试脚本把坏配置传下去**：上轮一个测试挂住，留下 `config.workspace` 指向已删的临时目录；后续测试把这份坏配置当"原值"保存恢复。现在所有脚本经 `scripts/cfg-guard.cjs` 校验——保存值里的 workspace 不存在就丢弃（回落到默认工作区）。
2. **侧栏建页失败被静默吞**（无工作区时）：`commitDraft` 现在 catch 并在侧栏顶部显示红色原因，不再"点了没反应"。

## 5. 测试基线

- `cargo test` 19 项绿；`tsc` 无错。
- 四套真实数据回归全绿：`mcp-test.cjs`（页面/中文搜索）、`p2-task-test.cjs`（任务工具）、`p3-sync-test.cjs`（Git 同步）、`p4-mcp-perm-test.cjs`（权限/审批）。

## 6. 复现

```pwsh
pnpm dev
.\src-tauri\target\debug\xin.exe --bridge 8788
node scripts\p4-mcp-perm-test.cjs
```

## 7. 本批未做（后续批次）

- 提醒/通知（今日/逾期 → 系统通知）——下一批。
- C 系列（表格列宽/冻结/批量、视图 filter 持久化与改名删视图、字段类型转换、日历跨天/重复/周起始、页面树拖拽与多选、封面图/目录/评论、图片上传、搜索定位与历史、AI 上下文裁剪/中断/模型列表）。
- 权限只作用于 MCP；GUI 侧不设权限（本地单用户）。
