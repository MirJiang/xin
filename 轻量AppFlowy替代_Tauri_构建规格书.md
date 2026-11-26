# 轻量开源 AppFlowy 替代（Tauri）· 分析结论与构建规格书

> 版本 1.0 · 2026-11-26 · 自包含交付文档
> 用途：拿着本文档到任意目录即可据此构建，无需回看原对话。所有方向性决策已定（见 §0），UI 细节由实现者后续按页面自行调整，本文档不锁死视觉。
> 依据：对 AppFlowy（AGPL-3.0，79k⭐）实跑专业勘察（浅克隆+deepen 7211 提交、repomix 计量、离线 Cargo 解析、FFI 契约计量、code-maat 方法行为热点）。结论与数据见 §1、附录。

---

## 0. 已定决策（不再追问，直接执行）
| 项 | 决策 | 理由 |
|---|---|---|
| 目标 | 更轻、更可控的**开源** AppFlowy 替代，Windows 桌面优先，跨平台后续 | 用户目标 (a) |
| 路线 | **clean-room Tauri 子集**（不复用 AppFlowy 代码，自有简化模型） | 复用其 Rust 核会背上 CRDT+云+~245 事件生成桥，与"更轻"矛盾；行为热点证明其 database/document 复杂度集中，应故意做简单 |
| 许可 | **MIT**（自有代码）；第三方库许可逐个核对 | clean-room 可选宽松许可，利于吸引贡献者；若复用 AppFlowy 代码则必须 AGPL，本路线不依赖 |
| 形态 | 本地优先、单用户、离线可用；**砍掉实时协同/CRDT、AppFlowy 云** | "更轻"的真正来源是砍常驻+简化模型，不是换壳 |
| 壳 | Tauri 2（Rust，Windows 走系统 WebView2） | 比 Electron 轻，Rust 核可控 |
| 前端 | React + TypeScript + Vite + **BlockNote** 块编辑器 | Web 生态有现成 Notion 式块编辑器（GPUI 没有），这是选 Tauri 的决定性原因 |
| AI | OpenAI 兼容 / DeepSeek / **Ollama 本地**；MCP server 供 agent 读写 | 对标 AppFlowy 的 ollama-rs 本地+云双模；契合"给 AI 用、给人看" |
| 项目管理 | 数据库域：表格 + 看板（日历后续），轻量任务 | 对标 AppFlowy database 但简化 |
| 与 xin 关系 | **本项目独立**（Tauri/Rust 栈）；xin 仍 Go+Viva。若日后只想"轻笔记+看板"可考虑并入 xin，但本规格按独立产品定 | 避免两套栈互相牵扯 |
| UI 视觉 | 默认 Modern Toolbench（浅中性底/白圆角16/单软阴影/单 indigo accent/Lucide 线框图标/64px 纯图标左栏）；**实现者可按页面自行调整** | 用户明确后续自己调页面 |

---

## 1. AppFlowy 勘察结论（参考依据，已实测）
### 1.1 体量
- repomix 全仓打包：**4331 文件 / 6,669,860 tokens / 22.38M 字符 / 21.9MB**。远超单次 LLM 上下文 → 分析须分块/知识图谱。
- 源码质量：**Dart 1976 文件 / 9.34MB**（Flutter UI），**Rust 745 文件 / 3.08MB**（核心），合计 ~12.4MB / ~2700 代码文件。

### 1.2 架构
- Flutter UI + Rust 核（`frontend/rust-lib`，几十个 flowy-* crate），经 `dart-ffi` 通信。
- **CRDT 基座**：`yrs 0.21`（Yjs 的 Rust 版）+ `collab 0.2` 家族（git=AppFlowy-Collab，rev 钉死）。document/database/folder 数据模型全建在 collab CRDT 上。
- **云耦合**：`client-api`/`client-api-entity`/`workspace-template`（git=AppFlowy-Cloud）。
- **契约是代码生成**：`flowy-codegen/derive/ast` 从 Rust 事件定义生成 protobuf+dart；仓内 `.proto=0`（构建期生成）。
- **块编辑器/看板是独立包**：`appflowy_editor`（pub 包，AppFlowy-IO/appflowy-editor）、`appflowy_board`（git 独立仓）。

### 1.3 Rust 外部依赖目录（[workspace.dependencies] 66 项）
tokio 1.38 / futures / async-trait；**diesel 2.1（SQLite, r2d2）**；**tantivy 0.24**（搜索）；**yrs 0.21 + collab 0.2**；protobuf 2.28 + serde；**ollama-rs 0.3**（本地 AI）+ flowy-sqlite-vec（向量）；client-api（AppFlowy-Cloud）；rocksdb(git) + zip；uuid/chrono/dashmap/validator/derive_builder/tracing/anyhow。

### 1.4 FFI 契约面（换壳的真实接口工作量）
- **8 个 event_map.rs，约 245 个事件**：database2 ~76 / user ~56 / folder ~51 / document ~33 / ai ~25 / storage 2 / date 1 / search 1。
- Dart 侧 `appflowy_backend` 仅 8 个 .dart（dispatch 薄包装），真正桥是生成代码。

### 1.5 Dart 功能面（产品表面）
plugins：**document 347** + **database 312** + ai_chat 50 + inline_actions 11 + trash 9；workspace 304；mobile 184；user 68；features 64；ai 32；startup 33。状态管理 bloc 9。

### 1.6 行为热点 / 耦合（code-maat 方法，4967 个触源码非合并提交）
- 最高 churn 文件：grid/database 编辑器（grid_editor.rs 211 次）、文档编辑器（editor_page.dart 181）、folder/manager.rs（155）、database_editor.rs（147）、flowy-core/lib.rs（130）。
- 模块 churn：dart:workspace 139k、plugins/document 138k、rust:flowy-grid 104k、flowy-database2 96k、plugins/database 66k、mobile 65k、flowy-user 40k、flowy-document 38k、ai_chat 38k。
- 变更耦合：document↔workspace 290、**grid/database↔collab(CRDT) 215**、core↔user 108。
- **实证结论**：① database/grid + document 编辑器 + folder/core 是最高复杂度/风险区；② grid/database 与 CRDT 强耦合 → 砍 CRDT 必须重写数据库模型；③ 文档编辑器与工作区壳深度缠绕。

### 1.7 许可
AppFlowy = **AGPL-3.0**。复用其代码 ⇒ 你的项目须 AGPL。本规格走 clean-room，自有代码 MIT。

---

## 2. 为什么是 clean-room 子集（决策依据）
1. "更轻"来自砍 CRDT/云常驻 + 简化数据模型 + 编辑器按需加载；换 Tauri 只是把壳做轻，不自动轻。
2. 复用 AppFlowy 核 = 背上 yrs/collab + AppFlowy-Cloud + ~245 事件生成桥 + AGPL，与"更轻更可控"矛盾。
3. 行为热点证明 database/document 是复杂度泥潭 → 本项目**故意把这两块做简单**，避开老路。
4. 宽松件可直接用：tantivy（搜索）、ollama-rs（本地 AI）、rusqlite/sqlx、BlockNote（web 块编辑）——不背 AppFlowy 的 CRDT/云。

---

## 3. 产品范围
### MVP（P1）必须有
- 工作区 + 文件夹树（左栏导航）。
- **块编辑文档**（Notion 式：标题/段落/列表/todo/引用/代码/分隔/图片/斜杠菜单/拖拽排序）。
- 本地存储 + **全文搜索**。
- **AI**：聊天/总结/整理/续写；OpenAI 兼容 / DeepSeek / Ollama 本地；可选嵌入检索（RAG）。
- **MCP server**：agent 可建/读/改文档、管理任务（"给 AI 用、给人看"）。
### P2 加
- **数据库域**：表格视图 + 看板视图 + 轻量任务/项目管理（字段/行/视图）。
### P3 按需
- 日历视图、文件级同步（Git/WebDAV/S3）、多端、日历/提醒。
### 明确砍掉（不做）
- 实时协同 / CRDT（yrs/collab）、AppFlowy 云账号体系、移动端（MVP）、复杂权限/团队管理。

---

## 4. 技术栈（具体到库）
### 壳 / 后端（Rust）
- **Tauri 2**（Windows WebView2；macOS WKWebView；Linux WebKitGTK）。
- SQLite：**rusqlite**（同步、简单）或 **sqlx**（异步）；MVP 推荐 rusqlite + 连接池。
- 搜索：**tantivy 0.24**。
- AI：**reqwest**（OpenAI 兼容/DeepSeek HTTP）+ **ollama-rs 0.3**（本地）；向量 **sqlite-vec**。
- MCP：**rmcp**（Rust MCP SDK）或自写 stdio JSON-RPC server。
- 异步：tokio（Tauri 已带）。
### 前端（Web）
- **React 18 + TypeScript + Vite**。
- 块编辑：**BlockNote**（@blocknote/react，基于 ProseMirror/TipTap；⚠️许可 GitHub 标 NOASSERTION，商用/分发前核对其 LICENSE）。
- 表格：**TanStack Table**；看板拖拽：**dnd-kit**；日历（P3）：FullCalendar 或自绘。
- 样式：**Tailwind CSS** + **Lucide** 图标；状态 **Zustand** + **TanStack Query**。
- 视觉默认 Modern Toolbench（见 §0），实现者可调。
### 许可核对清单
BlockNote（NOASSERTION，需核对）、TipTap（MIT，部分 Pro 扩展商业）、TanStack（MIT）、dnd-kit（MIT）、tantivy（MIT）、rusqlite（MIT）、sqlx（MIT/Apache）、ollama-rs（MIT）、rmcp（MIT）、Tauri（MIT/Apache）。**自有代码 MIT。**

---

## 5. 数据模型（简化，避开 CRDT）
> 默认决策：**文档以 .md 文件为主（便携/Git 友好）+ 同名 .json sidecar 保真 + SQLite 存索引/元数据/数据库域**。
- 目录布局：`<workspace>/pages/<folder-path>/<slug>.md`（+ `.json` sidecar 存 BlockNote 块 JSON，避免 markdown 往返丢真）；`<workspace>/.app/index.sqlite`（元数据/搜索索引/数据库域/AI）。
- 文档：BlockNote 块 JSON 为权威（sidecar），.md 为可读/可导出镜像；BlockNote markdown 往返对部分块有损 → 以 JSON 为准，md 仅导出/阅读。
- 文件夹树：SQLite `folder(id,parent_id,name,sort)` + `page(id,folder_id,title,slug,mtime,...)`。
- 数据库域（P2）：SQLite `database(id,name)` / `field(id,database_id,type,name,config)` / `row(id,database_id,data_json)` / `view(id,database_id,type=grid|board|calendar,config)`。
- 搜索：tantivy 索引 page 文本/块；增量更新。
- AI：`chat_session` / `chat_message`（SQLite）；`embedding(page_id,chunk,vector)`（sqlite-vec）。
- 同步（P3）：文件级（md+json+sqlite 导出）走 Git/WebDAV/S3；**不上实时 CRDT 协同**；若日后要协同再按需引入 yrs/automerge。
- 备选：若不想 md+sidecar 双写，可纯 SQLite 块树（更简单但牺牲便携）；本规格默认 md+sidecar，因契合"读 .md、便携、Git"诉求。

---

## 6. 接口面（Tauri commands + MCP，精简自 AppFlowy ~245 事件）
> AppFlowy 有 ~245 事件；本项目 MVP 大幅精简到 ~30–40 个 command。下列为 MVP 建议集（实现者可增删）。
### Tauri commands（前端↔Rust）
- 工作区/文件夹：`workspace_open/create`、`folder_list/create/rename/move/delete`、`page_list/create/rename/move/delete`。
- 文档：`page_load(json/md)`、`page_save(blocks_json, md)`、`page_export_md`。
- 搜索：`search_query(text, limit)`、`search_reindex`。
- 数据库（P2）：`db_list/create`、`field_*`、`row_*`、`view_*`。
- AI：`ai_chat(stream)`、`ai_summarize/organize/continue`、`ai_embed_page`、`ai_settings_get/set`（provider/model/baseUrl/key/ollama）。
- 设置：`settings_get/set`。
### MCP tools（agent↔Rust，stdio）
- `list_pages` / `read_page` / `create_page` / `update_page` / `search`。
- `list_tasks` / `create_task` / `update_task`（P2 数据库域）。
- 设计原则：AI 经 MCP 操作，人只看数据记录（契合"给 AI 用、给人看"）；写操作可留审批/diff（可选）。

---

## 7. 里程碑
### P0 · spike（1–2 天，一票否决）
- 搭 Tauri2 + React + BlockNote 最小原型。
- **必验**：① Windows 中文 IME 在 BlockNote 里组合输入正常；② 块编辑/拖拽/斜杠菜单可用；③ 空闲 RAM 实测（目标显著低于 Electron 系）。
- **IME 过不了 → 停或换编辑器/方案，别往下投。**
### P1 · MVP
- 文件夹树 + 块编辑文档 + md/SQLite 存储 + tantivy 搜索 + AI 聊天/整理 + MCP server。
### P2 · 项目管理
- 数据库域：表格 + 看板 + 任务。
### P3 · 按需
- 日历视图 + 文件级同步 + 多端。

---

## 8. 风险与对策（来自勘察）
| 风险 | 对策 |
|---|---|
| Windows 中文 IME（WebView2+BlockNote） | P0 一票否决验证 |
| WebView2 大文档 JS 堆吃内存 | 块虚拟化/懒加载、大文档分片、实测 RAM |
| BlockNote 许可 NOASSERTION | 分发前核对 LICENSE；必要时换 TipTap 自组块编辑 |
| markdown 往返丢真 | JSON sidecar 为权威，md 仅镜像/导出 |
| 范围蔓延（AppFlowy 功能太多） | 严守 §3 砍掉项；按行为热点故意简化 database/document |
| tantivy/rusqlite/MCP 学习成本 | 均为成熟宽松件，文档充足；MVP 先用最简实现 |
| 与 xin 栈分裂 | 本项目独立 Tauri；若只想要轻笔记+看板，可改在 xin(Go+Viva) 加域（本规格按独立产品定） |

---

## 9. 验收口径（用户既定）
- **功能可用即算完成**；权限/鉴权等安全加固非必需。
- P0 必须**实测** IME + RAM，不能只编译绿。
- 数据/导出类改动须用真实数据核对结果，不能只编译。
- 临时产物放 %TEMP% 并清理，不塞项目工作区；项目只留源码与正式文档。

---

## 10. 附录
### 10.1 AppFlowy 参考
- 仓库 github.com/AppFlowy-IO/AppFlowy（AGPL-3.0）；Rust 核 `frontend/rust-lib`；Flutter `frontend/appflowy_flutter`；块编辑器 github.com/AppFlowy-IO/appflowy-editor；看板 github.com/AppFlowy-IO/appflowy-board；CRDT github.com/AppFlowy-IO/AppFlowy-Collab；云 github.com/AppFlowy-IO/AppFlowy-Cloud。
### 10.2 专业分析工具链（可继续深入用）
- 打包：repomix（MIT，已跑）、gitingest（MIT）、code2prompt（MIT）。
- 知识图谱/AI 理解：DeepWiki-Open（MIT，需 LLM key）、CodeBoarding（MIT）、Potpie（Apache-2.0）；GitNexus（⚠️PolyForm 非商用）、SocratiCode（⚠️AGPL）。
- 架构图：GitDiagram（MIT）。架构治理：ArchGuard（MIT，JVM）。
- 语言依赖：cargo-modules（MPL，需 nightly）、dependency-cruiser（MIT，JS/TS）；dart-code-metrics 已归档。
- 行为热点：code-maat（Clojure）/ 本文用 Python 复现其方法（git log --numstat → 热点/耦合）。
- 交互浏览：Sourcetrail（已归档）。
### 10.3 勘察命令快照
- `git clone --depth 1 https://github.com/AppFlowy-IO/AppFlowy.git`；`git -c http.sslBackend=openssl fetch --deepen=4000 origin`（schannel 间歇 SSL 失败时切 openssl）。
- `npx --yes repomix@latest --style xml -o out.xml`（全仓 6.67M tokens）。
- `git log --no-merges --pretty=format:'@@%H|%ad' --date=short --numstat` → Python 统计 revisions/churn/co-change。
- 离线解析 `frontend/rust-lib/Cargo.toml` [workspace.dependencies] 与各 crate Cargo.toml（cargo metadata 因 git 依赖网络会卡，改用离线解析）。
### 10.4 数据快照（2026-11-26）
- 体量/依赖/契约/功能面/行为热点见 §1；中间产物（克隆+历史、gitlog、repomix 打包）分析结束后已从 %TEMP% 清理。
