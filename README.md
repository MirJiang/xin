# Xin · 轻量本地优先笔记与任务（clean-room AppFlowy 替代）

Tauri 2（Rust + 系统 WebView2）+ React/TypeScript/Vite + BlockNote 块编辑器。
本地优先、单用户、离线可用；不做实时协同/CRDT/云账号。自有代码 MIT。

- 规格书：[轻量AppFlowy替代_Tauri_构建规格书.md](轻量AppFlowy替代_Tauri_构建规格书.md)
- 安装器：[中文安装器方案 A（Inno Setup）](docs/安装器改版-候选方案.md)
- 验证报告：[P0](docs/P0-spike-验证报告.md) · [P1](docs/P1-MVP-验证报告.md) · [P2](docs/P2-数据库域-验证报告.md) · [P2.5 界面/菜单对齐 AppFlowy](docs/P2.5-界面菜单对齐AppFlowy-验证报告.md) · [P3 日历+Git 同步](docs/P3-日历与Git同步-验证报告.md) · [P3.5 交互与性能补强](docs/P3.5-交互与性能补强-验证报告.md) · P4：[MCP 权限与 AI 历史](docs/P4-1-MCP权限与AI历史-验证报告.md) · [提醒通知](docs/P4-2-提醒通知-验证报告.md) · [视图与表格可调](docs/P4-3-视图与表格可调-验证报告.md) · [表格批量与转换](docs/P4-4-表格批量与转换-验证报告.md) · [日历增强](docs/P4-5-日历增强-验证报告.md) · [页面树拖拽与多选](docs/P4-6-页面树拖拽与多选-验证报告.md) · [封面目录评论](docs/P4-7-页面级封面目录评论-验证报告.md) · [AI 增强](docs/P4-10-AI增强-验证报告.md) · [细节打磨（配色/搜索框/设置页）](docs/P4-12-细节打磨-验证报告.md) · [MCP v2 对照 dbx 审计](docs/MCP-v2-对照dbx-审计.md) · [MCP v3 拆分与 P0 修复](docs/MCP-v3-拆分与P0修复-验证报告.md) · [MCP v4 富文本/WAL/原子写/轮询](docs/MCP-v4-富文本与WAL-验证报告.md) · [MCP v5 表格与签名更新](docs/MCP-v5-表格与自动更新-验证报告.md) · [MCP v6 更新回滚与后台提示](docs/MCP-v6-更新回滚与后台提示-验证报告.md) · [MCP v7 安装器与启动健康检查](docs/MCP-v7-安装器与启动健康检查-验证报告.md) · [更新器 v8 下载与重启安装](docs/更新器-v8-下载与重启安装-验证报告.md) · [更新器 v9 左下角入口与弹窗](docs/更新器-v9-左下角入口与更新弹窗-验证报告.md) · [UI v10 顶栏与搜索弹窗](docs/UI-v10-顶栏与搜索弹窗-验证报告.md) · [搜索重构与导出](docs/搜索重构与导出-验证报告.md) · [新建页面直接进内容页](docs/新建页面直接进内容页-验证报告.md) · [去掉页面级封面/目录/评论](docs/去掉页面级封面目录评论-验证报告.md) · [本地 Agent 发现与对话设计](docs/本地Agent发现与对话-设计规划.md) · [项目分析工具设计](docs/项目分析工具-设计规划.md) · [本地 Agent 与项目分析验证](docs/本地Agent与项目分析-验证报告.md) · [AI 页签与页签菜单](docs/AI页签与页签菜单-验证报告.md) · [旧代码清理](docs/旧代码清理-验证报告.md) · [本地 Agent 工作台](docs/本地Agent工作台-验证报告.md) · [项目设置：列表与多目录](docs/项目设置-列表与多目录-验证报告.md) · [目录选择统一原生](docs/目录选择统一原生-验证报告.md) · [本地 Agent 目录扩充](docs/本地Agent目录扩充-验证报告.md) · [AI 输出 Markdown](docs/AI输出Markdown渲染-验证报告.md) · [AI 过程折叠与 Agent 一键接入 MCP](docs/AI过程折叠与Agent一键接入MCP-验证报告.md) · [AI 对话内确认模块](docs/AI对话内确认模块-验证报告.md) · [Windows 自动更新](docs/UPDATE.md) · [更新器非目标清单（冻结）](docs/更新器-非目标清单.md)

## 开发

```pwsh
pnpm install
pnpm tauri dev        # 桌面开发窗口（会先构建 xin-mcp sidecar）
pnpm build            # 前端产物 dist/
pnpm sidecar          # 只构建独立 MCP（debug）
pnpm build:installer  # 构建中文安装器（Inno Setup 6.7+；产物在 src-tauri/target/release/bundle/inno/）
cd src-tauri; cargo build --release --features tauri/custom-protocol   # 单文件 exe（内嵌 dist）
```

> 安装器需要 Inno Setup 6.7+：`winget install --id JRSoftware.InnoSetup -e`。
> `tauri.conf.json` 已关掉自带打包（`bundle.active=false`），`pnpm tauri build` 只出 exe；
> 发布用的中文安装器走 `pnpm build:installer`。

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
node scripts\build-sidecar.cjs                  # 构建独立 MCP：target\debug\xin-mcp.exe + sidecar
.\src-tauri\target\debug\xin-mcp.exe            # agent 用 MCP stdio server（独立进程）
node scripts\mcp-audit.cjs                      # MCP 冲突审计（默认 xin-mcp.exe）
node scripts\mcp-test.cjs                       # 页面/搜索 MCP 回归
node scripts\p2-task-test.cjs                   # 数据域任务工具回归
```

> `--bridge` 默认使用 `%TEMP%\xin-bridge-<pid>` 隔离配置，浏览器测试不会改写真实工作区。
> 只有显式设置 `XIN_DATA_DIR=%APPDATA%\xin` 时，桥接进程才会读取/保存真实配置。

**MCP 是独立进程**：`xin-mcp.exe` 和 GUI 共享 `xin-core` 库，但生命周期分开。GUI 的
`--mcp` 只保留为旧配置的回退，不再推荐。设置 → MCP → 一键复制配置会指向
`%LOCALAPPDATA%\xin\mcp\run\xin-mcp.exe`——这是 app 启动时暂存的稳定副本，所以：

- agent 常驻 MCP 时不会锁住 `target\debug\xin.exe` / 安装目录的 GUI exe，`cargo build`、
  `cargo test`、自动更新都不会被挡住；
- 刷新暂存副本用**原子替换**（copy 到同目录临时文件 → 把旧文件重命名到一边 → 新文件就位）。
  Windows 允许重命名正在运行的 exe，所以旧会话继续跑旧版本、**新会话自动拿到新版本**；
  重命名留下的 `.old` 在下次启动时清理，不会再出现「更新完客户端还在跑旧版本」；
- `xin-mcp --version` 输出 `xin-mcp 0.1.0`，且在打开工作区之前处理（不迁移、不重建索引）；
  设置 → 关于 会显示暂存 / 安装目录 / 运行中的 MCP 版本；
- `server_status` 工具返回 build / 工作区 / 策略 / exe / pid，出问题先看它。

开发期 agent 配置仍可走 `scripts\xin-mcp.cmd`：它把最新的 `target\debug\xin-mcp.exe`
复制成 `%LOCALAPPDATA%\xin-mcp\run\dev-*.exe` 再运行，因此重编译不会被旧会话锁住：

```yaml
# 例：DSH 的 cordis.patch.yml
command: "C:\\Windows\\System32\\cmd.exe"
args: ["/c", "C:\\VibeCodingProject\\xin\\scripts\\xin-mcp.cmd"]
```

（改 MCP 代码后：`cargo build --bin xin-mcp`，重连一次该 server；GUI 不用关。）

## 更新（Windows 便携版）

**左下角「有新版本 0.2.0」按钮**（启动后静默检查，只有检测到新版本才出现；已是最新就完全不显示）
→ 弹出更新窗口展示**更新内容**，可**取消**或**下载**（进度条就在弹窗里，应用不退出）→
下载完成后同一个弹窗点「重启并安装」，应用退出，由 PowerShell 助手替换并**自动重新打开**新版本。
设置 → 关于 里的「检查更新」是手动入口（发现更新时打开同一个弹窗）。读取 HTTPS manifest，
校验 Ed25519 签名 → 校验 SHA-256/size → 只接受 `xin.exe` + `xin-mcp.exe` → 暂存到
`%LOCALAPPDATA%\xin\updates\`。替换前备份 `.bak`；替换/重启/**启动后健康检查**失败会自动
还原旧版本并把结果写到 `last-result.json`（关于页显示上次失败）。还有 NSIS 每用户安装器
（`pnpm tauri build`，无需管理员；未做 Authenticode）。GitHub Release 构建自带更新源：
仓库变量 `XIN_UPDATE_ENDPOINT` / `XIN_UPDATE_PUBKEY` 编译进二进制，`latest.json` 由 CI 用
`XIN_UPDATE_SIGNING_KEY` 签名并与安装包一起发布，客户端固定拉
`https://github.com/MirJiang/xin/releases/latest/download/latest.json`；本地/未注入时按钮会明确提示。
`Program Files` 等受保护目录请用安装器。
生成密钥、打包、签清单见 [docs/UPDATE.md](docs/UPDATE.md)；实测见
[更新器 v9 报告](docs/更新器-v9-左下角入口与更新弹窗-验证报告.md)。
更新器已冻结；明确不做双阶段健康标记、周期检查、Authenticode、静默安装等，见
[更新器-非目标清单](docs/更新器-非目标清单.md)。

## 功能

- **界面/菜单**：**无边框窗口**（自绘最小化/最大化/关闭按钮、八向边缘拖拽调整大小、顶栏双击最大化）；**多文档页签**（一个打开的文件一个页签，**放在顶栏原面包屑的位置**，可切换 / 中键或 × 关闭，页面被删自动收起）；对齐 AppFlowy 结构（工作区卡 ⋯菜单 → 搜索 Ctrl+P → 新建页 → 收藏 → 「个人」分组树）；**顶栏 = 页签 + 页面图标(emoji) + AI（机器人）、更新、设置 + 窗口按钮**（页面级的收藏 / 分享 / ⋯ 菜单已撤）；**全局右键菜单**（页面行 / 文件夹 / 数据库 / 表格行 / 看板卡片 / 空白处，自绘浮层：Escape 关闭、方向键 + Enter 选择，文本框保留系统菜单）；**中性配色**（浅色：浅灰窗口底 + 白面板；深色：中性灰；无色强调、无边框，**浅色 / 深色 / 跟随系统** 三档，对齐 AppFlowy 的外观设置）、**搜索弹窗**（侧栏/菜单/Ctrl+P/Ctrl+F 打开：输入即搜、↑↓ 选择、Enter 打开并定位高亮、Esc 关闭、搜索历史与「仅当前文件夹」；内容页不再常驻搜索框）、**设置**（**独立内容页**，不是弹窗：左分区 常规 / **本地 Agent** / **项目** / **快捷键** / MCP / 关于，右内容，Esc 返回；MCP 能力级别用页签）。
- **文档**：文件夹树（**拖拽移动/多选批量**，文件夹里可以同时放页面和数据库）、**新建页面直接打开内容页**（默认「未命名 / 未命名 2」并全选标题，第一行输入自动成为页面标题与 `.md` 文件名；手动改名后不再覆盖）、块编辑（BlockNote）、`.md` 镜像 + `.json` sidecar 落盘、自动保存、Markdown 导出、**删除即永久删除（无回收站）**、**页面图标**、**图片上传（本地 attachments）**。
- **外部文件与 Office 预览**：文件留在原路径，不复制进工作区；文本/Markdown/CSV/图片/音视频/PDF 可预览。Word、Excel、PowerPoint 支持**富内容只读预览**：保留超链接（Ctrl+点击用系统浏览器打开）、嵌入图片、表格与合并单元格、常用文字/单元格格式；Excel 支持多工作表、公式结果和日期/百分比/货币格式，PowerPoint 保留页面形状的大致位置与演讲者备注。分页、字体度量和 Office 专属对象不保证完全一致，无法显示的内容会明确提示。验证见 [Office 富内容预览报告](docs/Office富内容预览-验证报告.md)。
- **搜索**：**文件即索引**（直接扫 Markdown，中文单字/多词都能命中，不建倒排索引、无重建/跨进程锁；外部文本文件走 SQLite 文本缓存）；**搜索历史、限定文件夹（后端过滤）、打开后定位高亮**。
- **AI / 本地 Agent**：**已取消在线模型**，只留本机 agent。内置 **41 个主流 CLI 目录**：自动扫描 PATH/常见安装目录；设置里全部展示，已安装的可选，未安装的给安装命令/文档。**32 个有对话模板**（Claude Code、OpenCode 已验证；Codex/Gemini/Cursor/Qwen/Aider 等 30 个标「实验」），9 个仅识别。**机器人图标打开独立 AI 页签**，页头 `AI 助手` 后跟模式 **对话 / 项目分析**：对话不选目录，自动把当前打开的页面、外部文件、接入目录作为上下文（Claude 额外 `--add-dir`）；项目分析选登记项目（用项目源码目录）。底部输入框左侧点 agent 名弹下拉切换，右下可选模型；**默认完全权限，不显示权限行**；Claude Code 自动注入 Xin MCP；其他 agent 在设置 → 本地 Agent 里可「一键接入 MCP」，写完当场校验（配置回读 + agent 自检 + xin-mcp 握手），失败会指出是哪一步。流式对话、**回复顶部的「思考与工具」折叠组**（生成中展开、结束后自动收起；工具压成单行：图标 + 名称 + 参数摘要）、停止、多轮 resume、会话历史都在 AI 页签里；**AI 回答按 Markdown 渲染**（标题/列表/表格/代码高亮/任务列表/引用/链接）。页签右键支持**关闭所有 / 当前 / 左右**，涉及 AI 或未保存内容先确认。
- **项目**：设置 → 项目只有项目列表；添加项目是应用内弹窗，一个项目可以加多个源码目录（弹窗里逐个添加/移除），保存时自动在当前工作区建同名文档目录。外部 agent 或 Xin 内本地 agent 通过 MCP `scan_project` 扫候选模块、`propose_modules` 提业务模块，**模块范围直接在 AI 对话里用正常问答对齐**（要合并/拆开/改名/去掉哪块直接说，agent 重新提案；同意后 agent 调 `confirm_modules` 继续；对话里另有一个默认收起的「待确认模块」快捷卡片，点开可勾选/改名确认，不点也不影响聊天；卡片只属于发起它的会话，新建会话不会带过去；同一项目重新扫描/重新提案会取代旧提案，不会出现重复卡片；项目页不再放待确认数据），之后逐模块 `save_module_analysis`（校验 `file:line` 证据）并写模块文档，`write_project_doc` 写总览/业务流/术语。文档是普通页面，幂等更新，用户改过的页面返回 DOC_CONFLICT 不覆盖。外部 agent 的 skill 模板见 [docs/agent-skills/project-analysis/SKILL.md](docs/agent-skills/project-analysis/SKILL.md)。
- **数据库域**：表格（虚拟滚动、**列宽拖拽/列冻结/行高三档/多选批量**）+ 看板（跨列与**列内排序**）+ 日历（月/周、**跨天事件、周期重复、周起始日**、拖拽改期、逾期标红）；工具栏 **筛选（持久化）**/排序（持久化）/分组/字段显隐重排/**类型转换**/**整库导出 CSV（Excel 友好）或 JSON**；字段类型 text/number/select/multi_select/date/checkbox/url；数据库可建在**工作区根目录或任意文件夹**下（删文件夹会一并删掉里面的库）。
- **提醒**：今日/逾期横幅 + 每日一次系统通知。
- **MCP**：**独立 `xin-mcp` 进程**（与 GUI 共享 `xin-core`，设置页一键复制指向稳定副本，不受 GUI 更新锁影响）；`list_pages/list_folders/read_page/create_page/update_page/search/db_list/list_tasks/create_task/update_task/delete_task/server_status` + 项目分析 `list_projects/scan_project/propose_modules/confirm_modules/get_module_map/save_module_analysis/write_project_doc/get_analysis_status`；**权限分级（只读/读写/全部）+ 逐工具开关**（允许即执行，不允许直接拒绝，无审批队列；每次调用重读配置，改权限不用重启）；`update_task(delete)` 改为必须「全部」权限，并提供独立的 `delete_task`；页面写冲突用 `rev/expected_rev`，GUI 每 4s 探测外部 rev 并提示重新加载/覆盖；**markdown 支持粗斜体、链接、嵌套列表、任务列表、引用、代码块、图片**；**SQLite WAL + 页面文件原子写**；**一键复制接入配置**（通用 / Claude / Cursor / Cline / Windsurf，VS Code 用 `servers`+`type:stdio`）；**设置 → 本地 Agent 一键接入**（OpenCode / Codex / Gemini / Qwen / Cursor 写入各自配置，写前备份到 `%LOCALAPPDATA%\\xin\\agent-mcp`，写完校验：配置回读 + agent 自检 + `initialize`/`tools/list` 握手，也可一键移除）。

## 结构

```
src/            React 前端（侧栏/顶栏/编辑器/数据域/搜索/AI/设置）
src-tauri/      Rust：xin-core 库（core/db/search/md/local_agent/analysis/mcp/mcp_host）
                + xin 桌面壳（main/commands/bridge）+ xin-mcp 独立 stdio 进程
                + binaries/（Tauri sidecar 产物）
docs/           正式文档与验证证据
scripts/        回归、审计、sidecar 构建脚本
```

## 里程碑

P0 spike ✅ → P1 MVP ✅ → P2 数据库域 ✅ → P2.5 界面/菜单对齐 AppFlowy（结构）✅ → P3 日历 + Git 同步 ✅ → P3.5 交互与性能补强 ✅ → P4 收尾（MCP 权限/审批、AI 历史与增强、提醒、视图筛选、表格批量/冻结/类型转换、日历跨天重复、页面树拖拽、图片上传、搜索增强）✅ → P4-12 细节打磨（纸墨配色、搜索框、设置页分栏、深浅主题）✅ → 外观收敛（去强调色 / 无边框 / 去 Git 同步入口 / MCP 改页签）✅ → 底色改中性浅色（对齐 AppFlowy 三档主题）✅ → 搜索改文件扫描（去 tantivy）+ 整库导出 CSV/JSON ✅ → 新建页面直接进内容页 + 第一行自动命名 ✅ → 去掉页面级封面/目录/评论 ✅ → 本地 Agent 发现/对话 + 项目分析 MCP 工具/GUI 确认 ✅ → 取消在线模型 / AI 改页签 + 页签关闭菜单/未保存确认 ✅ → 本地 Agent 工作台（多 agent 选择/模型/权限/工具/会话）✅ → 项目设置改项目列表 + 多目录添加弹窗 ✅ → AI 输出 Markdown/代码高亮渲染 ✅。
