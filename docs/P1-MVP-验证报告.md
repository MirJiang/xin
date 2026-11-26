# P1 MVP 验证报告 · 轻量 AppFlowy 替代（Tauri）

> 2026-11-26 · 结论：**P1 五项功能全部实测可用**（真实数据核对，非仅编译绿）
> 依据规格书 §3/§6/§9。UI 实测按用户指定路线：**web 前端 + `xin.exe --bridge` + 代理浏览器 CDP**，不占用用户桌面。

## 1. 功能与实测证据

| 功能 | 实现 | 实测证据 |
|---|---|---|
| 工作区+文件夹树 | rusqlite `folder/page` 表；左栏树（展开/新建/改名/移动/删除） | CDP：建根文件夹「项目文件夹」→夹内建页→改名「改名验证」→递归删文件夹；bridge `page_list` 与磁盘目录/文件同步核对（删后目录与 .md/.json 均消失） |
| 文档落盘 | `.md` 可读镜像 + 同名 `.json` sidecar（BlockNote blocks 权威）；`<ws>/.app/index.sqlite` 元数据 | 编辑器键入 `bridge-save` → 800ms 防抖自动保存 → bridge `page_load` 的 markdown/blocks/mtime 均含新内容；MCP 测试核对磁盘 md 内容与 sidecar 结构 |
| 全文搜索 | tantivy 0.24，CJK bigram tokenizer（conjunction + positions + stored），增量 upsert/delete | CDP 搜索「紫金山」→1 条命中+snippet→点开编辑；MCP：更新后旧词消失新词命中；删除页后索引清空（`search_query 改名验证` = []） |
| AI | reqwest 双协议：OpenAI 兼容/DeepSeek SSE 流式 + Ollama NDJSON；总结/整理/续写；设置页 provider/model/baseUrl/key/ollama | wire 单测（本地 TcpListener 真 HTTP：SSE/NDJSON/非流式 3 例）；CDP：流式聊天逐字上屏（SSE 桥）、「续写」→「插入续写」→ bridge `page_load` 见续写段落进 blocks+md |
| MCP server | `xin.exe --mcp` stdio JSON-RPC：list_pages/read_page/create_page/update_page/search | `scripts/mcp-test.cjs` 全绿：handshake、5 tools、建页磁盘双文件、读回 blocks、中文搜索、增量更新、旧词清除、sqlite/tantivy 落盘 |

## 2. 并发设计（GUI 与 MCP 同工作区）

规格定位「AI 经 MCP 操作、人看 GUI」⇒ 两进程必须共存：
- tantivy writer 锁独占 → **每次操作临时取锁 + LockBusy 重试（100ms×60）**，不长期持有；
- sqlite `busy_timeout(5s)`；
- 修复前 MCP 打开被锁工作区失败会**静默回退默认工作区并覆写 config**（已删该回退：仅 config 无 workspace 时才建默认）。
- 实测：release GUI 运行中 MCP 同库 read/list 成功。

## 3. Web/CDP 测试路线（用户指定）

- `xin.exe --bridge [port=8788]`：HTTP `POST /cmd/<name>` 复用同一 Core；`GET /events` SSE 推 ai-delta/ai-done；带 CORS。
- 前端 `src/api.ts`：检测 `__TAURI_INTERNALS__`，无则走 bridge（纯 web 开发模式同一套 UI）。
- `pnpm dev`（5173）+ bridge + 代理浏览器 bcdp_* 全 CDP 操控完成上表 UI 项。
- 自动化注意：原生 `window.confirm` 会阻塞 renderer 且 CDP dialog 事件不可靠 → 测试前 `window.confirm = () => true` shim；真实用户仍见原生确认框。

## 4. 构建与运行

```pwsh
pnpm install
pnpm tauri dev                                    # 桌面开发
cd src-tauri; cargo build --release --features tauri/custom-protocol   # 桌面包（内嵌 dist）
cargo build                                       # debug exe（--mcp / --bridge 用）
pnpm dev                                          # web 模式前端
.\src-tauri\target\debug\xin.exe --bridge 8788     # web 模式后端
node scripts\mcp-test.cjs <exe路径>                # MCP 真实数据回归
node scripts\mock-ai.cjs                          # 本地 mock provider（8787，AI 实测用）
```

agent 接入 MCP 示例：`{ "mcpServers": { "xin": { "command": "<path>\\xin.exe", "args": ["--mcp"] } } }`

## 5. 已知边界（MVP 故意简化）

- md→blocks 解析为扁平 MVP（不重建嵌套/内联样式）；sidecar 为权威，UI 编辑不丢真。
- 搜索 snippet 为 substring 窗口（非 tantivy snippet 生成器）。
- 日历/看板/任务（P2）、同步（P3）未做；Ollama 本机未安装，路径由 wire 单测覆盖。
- 文件夹移动/改名会同步磁盘与 rel_path（已实现）；拖拽排序树未做（P2 候选）。