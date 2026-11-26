# Xin · 轻量本地优先笔记与任务（clean-room AppFlowy 替代）

Tauri 2（Rust + 系统 WebView2）+ React/TypeScript/Vite + BlockNote 块编辑器。
本地优先、单用户、离线可用；不做实时协同/CRDT/云账号。自有代码 MIT。

- 规格书：[轻量AppFlowy替代_Tauri_构建规格书.md](轻量AppFlowy替代_Tauri_构建规格书.md)
- 验证报告：[P0](docs/P0-spike-验证报告.md) · [P1](docs/P1-MVP-验证报告.md) · [P2](docs/P2-数据库域-验证报告.md)

## 开发

```pwsh
pnpm install
pnpm tauri dev        # 桌面开发窗口
pnpm build            # 前端产物 dist/
cd src-tauri; cargo build --release --features tauri/custom-protocol   # 单文件 exe（内嵌 dist）
```

## Web 模式 / MCP / 测试

```pwsh
pnpm dev                                       # web 前端（5173）
.\src-tauri\target\debug\xin.exe --bridge 8788  # web 后端桥（同 Core，CORS+SSE）
.\src-tauri\target\debug\xin.exe --mcp          # agent 用 MCP stdio server
node scripts\mcp-test.cjs                       # 页面/搜索 MCP 回归
node scripts\p2-task-test.cjs                   # 数据域任务工具回归
node scripts\mock-ai.cjs                        # 本地 mock AI provider（8787）
```

## 功能

- **文档**：文件夹树、块编辑（BlockNote）、`.md` 镜像 + `.json` sidecar 落盘、自动保存、Markdown 导出。
- **搜索**：tantivy 全文（中文 bigram），增量更新。
- **AI**：OpenAI 兼容 / DeepSeek / Ollama；聊天流式 + 总结/整理/续写（可插入文档）。
- **数据库域**：表格（TanStack Table）+ 看板（dnd-kit 拖拽改状态），字段类型 text/number/select/multi_select/date/checkbox/url。
- **MCP**：`list_pages/read_page/create_page/update_page/search` + `db_list/list_tasks/create_task/update_task`。

## 结构

```
src/            React 前端（编辑器 / 数据域 / 搜索 / AI / 设置）
src-tauri/      Rust 壳：core(存储) db(数据域) search md ai bridge mcp
docs/           正式文档与验证证据
scripts/        回归与测量脚本
```

## 里程碑

P0 spike ✅ → P1 MVP ✅ → P2 数据库域（表格+看板+任务+MCP 任务工具）✅ → P3 按需（日历/同步）。
