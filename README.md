# Xin · 轻量本地优先笔记与任务（clean-room AppFlowy 替代）

Tauri 2（Rust + 系统 WebView2）+ React/TypeScript/Vite + BlockNote 块编辑器。
本地优先、单用户、离线可用；不做实时协同/CRDT/云账号。自有代码 MIT。

- 规格书：[轻量AppFlowy替代_Tauri_构建规格书.md](轻量AppFlowy替代_Tauri_构建规格书.md)
- P0 验证报告：[docs/P0-spike-验证报告.md](docs/P0-spike-验证报告.md)（IME/拖拽/RAM 实测，结论 PASS）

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
node scripts\mcp-test.cjs                       # MCP 真实数据回归
node scripts\mock-ai.cjs                        # 本地 mock AI provider（8787）
```

- P0 验证报告：[docs/P0-spike-验证报告.md](docs/P0-spike-验证报告.md)
- P1 验证报告：[docs/P1-MVP-验证报告.md](docs/P1-MVP-验证报告.md)

## 结构

```
src/            React 前端（P0：BlockNote 单编辑器）
src-tauri/      Rust 壳（Tauri 2；P1 起加存储/搜索/AI/MCP）
docs/           正式文档与验证证据
scripts/        开发/测量脚本
```

## 里程碑

P0 spike ✅ → P1 MVP（文件夹树/落盘/搜索/AI/MCP）→ P2 数据库域（表格+看板+任务）→ P3 按需。