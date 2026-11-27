# Xin · 轻量本地优先笔记与任务（clean-room AppFlowy 替代）

Tauri 2（Rust + 系统 WebView2）+ React/TypeScript/Vite + BlockNote 块编辑器。
本地优先、单用户、离线可用；不做实时协同/CRDT/云账号。自有代码 MIT。

- 规格书：[轻量AppFlowy替代_Tauri_构建规格书.md](轻量AppFlowy替代_Tauri_构建规格书.md)
- 验证报告：[P0](docs/P0-spike-验证报告.md) · [P1](docs/P1-MVP-验证报告.md) · [P2](docs/P2-数据库域-验证报告.md) · [P2.5 界面/菜单对齐 AppFlowy](docs/P2.5-界面菜单对齐AppFlowy-验证报告.md) · [P3 日历+Git 同步](docs/P3-日历与Git同步-验证报告.md) · [P3.5 交互与性能补强](docs/P3.5-交互与性能补强-验证报告.md) · P4：[MCP 权限与 AI 历史](docs/P4-1-MCP权限与AI历史-验证报告.md) · [提醒通知](docs/P4-2-提醒通知-验证报告.md) · [视图与表格可调](docs/P4-3-视图与表格可调-验证报告.md) · [表格批量与转换](docs/P4-4-表格批量与转换-验证报告.md) · [日历增强](docs/P4-5-日历增强-验证报告.md) · [页面树拖拽与多选](docs/P4-6-页面树拖拽与多选-验证报告.md) · [封面目录评论](docs/P4-7-页面级封面目录评论-验证报告.md) · [AI 增强](docs/P4-10-AI增强-验证报告.md) · [细节打磨（配色/搜索框/设置页）](docs/P4-12-细节打磨-验证报告.md)

## 开发

```pwsh
pnpm install
pnpm tauri dev        # 桌面开发窗口
pnpm build            # 前端产物 dist/
cd src-tauri; cargo build --release --features tauri/custom-protocol   # 单文件 exe（内嵌 dist）
```

> 5173 被占用时 `tauri dev` 会直接失败（vite `strictPort`，报 `Port 5173 is already in use` /
> `beforeDevCommand terminated with a non-zero status code`）：多半是上一次 `pnpm dev` 或崩掉的
> `tauri dev` 把 vite 留在了后台。先关掉它再启动：
>
> ```pwsh
> Get-NetTCPConnection -LocalPort 5173 -State Listen | ForEach-Object { Stop-Process -Id $_.OwningProcess -Force }
> ```

## Web 模式 / MCP / 测试

```pwsh
pnpm dev                                       # web 前端（5173）
.\src-tauri\target\debug\xin.exe --bridge 8788  # web 后端桥（同 Core，CORS+SSE）
.\src-tauri\target\debug\xin.exe --mcp          # agent 用 MCP stdio server
node scripts\mcp-test.cjs                       # 页面/搜索 MCP 回归
node scripts\p2-task-test.cjs                   # 数据域任务工具回归
node scripts\p3-sync-test.cjs                   # Git 同步全链路回归
node scripts\mock-ai.cjs                        # 本地 mock AI provider（8787）
```

## 功能

- **界面/菜单**：对齐 AppFlowy 结构（工作区卡 ⋯菜单 → 搜索 Ctrl+P → 新建页 → 收藏 → 「个人」分组树 → 底部 回收站｜设置）；顶栏面包屑 + 页面图标(emoji) + 收藏 / ⋯ 菜单；**中性配色**（浅色：浅灰窗口底 + 白面板；深色：中性灰；无色强调、无边框，**浅色 / 深色 / 跟随系统** 三档，对齐 AppFlowy 的外观设置）、**搜索框**（短 placeholder + kbd 提示芯片 + 可见光标 + 清除/Esc）、**设置页**（常规 / AI / MCP / 关于 左右分栏，MCP 能力级别用页签）。
- **文档**：文件夹树（**拖拽移动/多选批量**）、块编辑（BlockNote）、`.md` 镜像 + `.json` sidecar 落盘、自动保存、Markdown 导出、回收站（软删/还原/彻底删）、**封面图、页内目录、评论、页面图标**、**图片上传（本地 attachments）**。
- **搜索**：tantivy 全文（中文 bigram）增量更新；**搜索历史、限定文件夹、打开后定位高亮**。
- **AI**：OpenAI 兼容 / DeepSeek / Ollama；流式聊天（**可中断**）、**多轮上下文裁剪**、**模型列表拉取**、总结/整理/续写可插入文档；**聊天历史持久化**（按页会话）。
- **数据库域**：表格（虚拟滚动、**列宽拖拽/列冻结/行高三档/多选批量**）+ 看板（跨列与**列内排序**）+ 日历（月/周、**跨天事件、周期重复、周起始日**、拖拽改期、逾期标红）；工具栏 **筛选（持久化）**/排序（持久化）/分组/字段显隐重排/**类型转换**；字段类型 text/number/select/multi_select/date/checkbox/url。
- **提醒**：今日/逾期横幅 + 每日一次系统通知。
- **MCP**：`list_pages/read_page/create_page/update_page/search` + `db_list/list_tasks/create_task/update_task`；**权限分级（只读/读写/全部）+ 逐工具开关 + 写入审批队列**。

## 结构

```
src/            React 前端（侧栏/顶栏/编辑器/数据域/回收站/搜索/AI/设置）
src-tauri/      Rust 壳：core(存储) db(数据域) search md ai bridge mcp
docs/           正式文档与验证证据
scripts/        回归与测量脚本
```

## 里程碑

P0 spike ✅ → P1 MVP ✅ → P2 数据库域 ✅ → P2.5 界面/菜单对齐 AppFlowy（结构）✅ → P3 日历 + Git 同步 ✅ → P3.5 交互与性能补强 ✅ → P4 收尾（MCP 权限/审批、AI 历史与增强、提醒、视图筛选、表格批量/冻结/类型转换、日历跨天重复、页面树拖拽、封面目录评论、图片上传、搜索增强）✅ → P4-12 细节打磨（纸墨配色、搜索框、设置页分栏、深浅主题）✅ → 外观收敛（去强调色 / 无边框 / 去 Git 同步入口 / MCP 改页签）✅ → 底色改中性浅色（对齐 AppFlowy 三档主题）✅。
