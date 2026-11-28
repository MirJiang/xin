# MCP v2 对照 dbx 的审计

> **后续（2026-11-28）**：v3 已完成独立 `xin-mcp` 拆分、策略热重载、`rev/expected_rev` 写冲突、`delete_task` 门控；
> 本文的 P0/P1 结论保留为“拆分前”的历史审计，落地结果与剩余缺口见
> [MCP-v3-拆分与P0修复-验证报告](MCP-v3-拆分与P0修复-验证报告.md)。

> 2026-11-28 · 对象：当前工作区（未提交的 v2 改动）+ `@dbx-app/mcp-server` 0.4.146
> 方法：读代码 + 在**临时 APPDATA / 临时工作区**跑真实 stdio MCP（不动现有数据）+ 4 项专项测试
> 结论：v2 解决了「MCP 常驻锁住构建产物」和「审批队列卡住写入」两个显性冲突；但「两个进程共享可变状态」这个根因还没解决。按 dbx 的标准，还差 3 个 P0。

## 1. dbx 的做法（只列能迁移到 xin 的部分）

参考：[dbx MCP README](https://github.com/t8y2/dbx/blob/main/packages/mcp-server/README.md) · [npm](https://www.npmjs.com/package/@dbx-app/mcp-server)

| 维度 | dbx | 对 xin 的映射 |
|---|---|---|
| 进程与分发 | 独立的 Rust `dbx-mcp` 二进制（npm 启动器只是壳），桌面不开也能查；`DBX_DATA_DIR` 指定数据目录 | xin 现在是「GUI exe + `--mcp`」，生命周期和安装包绑死 |
| 策略 | **Settings → MCP 一份权威策略，每次请求重新读取**；三档（只读 / 数据读写 / 完全访问）+ 连接 allowlist + 连接/库 scope | xin 的策略只在进程启动时读一次 |
| 权限收窄 | `DBX_MCP_ALLOW_WRITES=0` 只能把本次进程收紧为只读，不能放宽中央策略 | xin 没有环境变量级硬限制 |
| 工具面 | 全部 `dbx_` 前缀；发现（连接/库/表/Schema）→ 执行；`max_rows` 默认 100、上限 1000；只读 `dbx_query` 与可写 `dbx_execute_query` 分开 | xin 是 10 个无前缀工具；`search` 这种名字很容易和别的 server 撞 |
| 危险操作 | 只在「完全访问」下开放；破坏性 SQL / Mongo / Redis 命令单列；未知 Redis 命令 fail closed | xin 的 `update_task(delete)` 在「读写」档就能永久删任务 |
| 桌面集成 | `dbx_open_table` / `dbx_execute_and_show` 明确要求桌面在运行，其余本地工具不要求 | xin 所有工具都依赖「GUI 先打开过工作区」的配置 |
| 传输 | stdio 默认；可选 Streamable HTTP + Bearer，默认只绑 loopback，远程要 host/origin 白名单 | xin 只有 stdio（当前够用） |
| 观测 | 错误里带策略上下文；scope 开启时隐藏写工具和桌面工具 | xin 错误文案不错，但不带工作区/构建版本 |

## 2. v2 实际改了什么

- **删审批队列**：`mcp_pending*` / `list_pending` / `run_tool_approved` 全部删除；权限变成二元的「允许即执行，不允许报错」。[mcp.rs](src-tauri/src/mcp.rs#L119-L134) [McpPanel.tsx](src/components/McpPanel.tsx#L44-L47)
- **加 `scripts/xin-mcp.cmd`**：启动前把 `target\debug\xin.exe` 复制到 `%LOCALAPPDATA%\xin-mcp\run\xin.exe`，让常驻进程只锁副本。[xin-mcp.cmd](scripts/xin-mcp.cmd#L1-L26) [README.md](README.md#L38-L52)
- **设置页一键复制配置**：通用 / Claude / Cursor / Cline / Windsurf / VS Code，命令取 `current_exe()`。[McpPanel.tsx](src/components/McpPanel.tsx#L105-L122) [commands.rs](src-tauri/src/commands.rs#L379-L389)
- 权限判定仍是 `Core::load()` 时读入的 `self.cfg.mcp`。[core.rs](src-tauri/src/core.rs#L332-L357) [core.rs](src-tauri/src/core.rs#L910-L945)

## 3. 实测结果

环境：`xin.exe`（2026-11-28 02:34 构建，SHA256 `2883FB…`），每次用新的临时 APPDATA + 临时工作区。

### 3.1 22 项主检查：17 通过 / 5 未通过

| 检查 | 结果 | 证据 |
|---|---|---|
| handshake / 10 个工具 / 无 annotations | 通过 | `protocolVersion=2024-11-05`，`serverInfo.name=xin` |
| `policy=read` 拦 `create_page`、放 `list_pages` | 通过 | 中文拒绝原因正确 |
| **改配置为 `all` 后不重启，下一次调用生效** | **未通过** | 仍报「当前 MCP 权限为只读」——策略是启动快照 |
| 重启后读到新策略并建页 | 通过 | `{"policy":"all"}` |
| 建页落 `.md` + `.json` | 通过 | `pages/跨进程索引测试.md` |
| **markdown 粗体/斜体回写后保留样式** | **未通过** | 存成字面量 `"**粗体** 与 *斜体*"` |
| **markdown 嵌套列表保留层级** | **未通过** | 嵌套项变成顶层 `bulletListItem`，`children=[]` |
| 两个进程：B 能通过 SQLite 看到 A 新建的页 | 通过 | `list_pages` 2 条 |
| **两个进程：B 的 `search` 能看到 A 的页** | **未通过** | B `search=[]`，A `search` 命中——B 的 tantivy reader 没 reload |
| 8 个并发建页（A/B 各 4） | 通过 | 10 条全部落库，无报错 |
| `rw` 下建任务 | 通过 | 默认「任务」库 |
| `rw` 下 `update_task(delete)` 永久删任务 | 通过（但这正是问题） | `{"deleted":1}`，无回收站 |
| 删除后确实不存在 | 通过 | 删除不可逆 |
| **未知字段名被拒绝** | **未通过** | `data={"1":"未知字段","不存在的字段":"abc"}`，脏 key 落库 |

### 3.2 专项

| 专项 | 结果 |
|---|---|
| 两次写同一页（丢失更新） | A 读（mtime `1795805252`）→ B 写 → A 用旧内容写：**两次 mtime 相同、A 静默覆盖 B**，最终只剩 `A 的旧内容`；`update_page` schema 没有 `expected_rev` |
| 不存在的 `folder_id` | `create_page` 报 `Query returned no rows`（不是可读校验错误）；且没有 `list_folders` 工具，agent 无法发现有效 folder id |
| 包装脚本在副本被占用时 | 现有 MCP 进程锁着 `run\xin.exe`，`copy /y` 失败被 `>nul 2>nul` 吞掉；脚本检测「文件存在」后直接运行**旧副本**。实测副本哈希 `FB68…`、源 `2883…`，探针返回旧协议版本，mtime 未变 |
| SQLite 并发模式 | 文件头 `write_version=1/read_version=1` → **rollback journal，不是 WAL**；只靠 `busy_timeout=5s` |
| 启动副作用 | `open_workspace` 会迁移表、`ensure_default_task_db`（自动建「任务」库）、`purge_legacy_trash`（删旧软删文件）——只读模式启动 MCP 也不是纯只读 |

### 3.3 当前进程状态

- GUI：`target\debug\xin.exe`（PID 3608，父进程 `cargo run`），哈希 `2883…`。
- MCP：`%LOCALAPPDATA%\xin-mcp\run\xin.exe`（PID 21064，父进程 `cmd /c scripts\xin-mcp.cmd`），哈希 `FB68…`——**正在跑的不是最新构建**。

## 4. 问题分级

### P0（不修就不能说 v2 安全）

1. **策略/工作区是启动快照**
   - 用户把「全部」收紧为「只读」后，常驻 MCP 仍能写；反向放宽也要重启才生效。
   - 用户切换工作区后，MCP 仍写旧工作区（`cfg.workspace` 只在 `load()` 时读）。
   - 失败模式是「静默用旧权限」，不是报错。

2. **MCP 与 GUI exe 仍然绑死**
   - 包装脚本只覆盖开发期、只支持 Windows、只认 debug 路径；复制失败会静默跑旧二进制。
   - 设置页「一键复制」用的是 `current_exe()`：开发时就是 `target\debug\xin.exe`，用户安装后就是安装目录的 exe——**又把「MCP 常驻锁 exe / 更新器换不掉文件」带回来了**。
   - dbx 的独立二进制解决的正是这一类生命周期耦合。

3. **写冲突没有防线**
   - `page_save` 直接覆盖，没有版本前置条件；mtime 是秒级，同秒两次写无法区分。
   - `EditorPane` 的 `loaded.current` 让外部修改永远不会进入已打开的编辑器；用户下一次按键自动保存时，会把 agent 的修改整页覆盖。[EditorPane.tsx](src/components/EditorPane.tsx#L16-L39) [EditorPane.tsx](src/components/EditorPane.tsx#L105-L112)
   - `.md` 和 `.json` 分两次 `std::fs::write`，不是原子写；两个进程交错会留下 md/json 不一致。[core.rs](src-tauri/src/core.rs#L1291-L1301)

4. **不可逆操作没有被单独门控**
   - `tool_kind` 把 `row_delete/page_delete/db_delete/field_delete` 标成 destructive，但这些工具都没暴露；真正能删数据的 `update_task(delete=true)` 被归为 write。
   - 结果是：**当前 10 个工具下 `rw` 和 `all` 行为完全一样**，但设置页写着「全部 = 含删除类」。文案与实现不符。
   - 删除已无回收站（v2 移除了 trash），风险比 v1 更高。

### P1

5. **搜索索引跨进程不刷新**：`SearchIndex::query` 直接用启动时的 reader，不 `reload()`；GUI 搜索也会漏掉 MCP 刚写的页。[search.rs](src-tauri/src/search.rs#L101-L124)
6. **SQLite 不是 WAL**：GUI + MCP 同时读写时，读者/写者会互相阻塞；8 并发这次过了，但长查询 + 写会撞 5s busy timeout。
7. **markdown 回写会降级富文本**：`md_to_blocks` 是扁平 MVP，不还原内联样式/嵌套/表格；`update_page(markdown)` 却像是一个正常入口。[md.rs](src-tauri/src/md.rs#L137-L219)
8. **未知任务字段静默落库**：`resolve_task_fields` 对未知 key 原样保留，UI 里看不见，形成脏数据。[mcp.rs](src-tauri/src/mcp.rs#L101-L117)
9. **工具面缺发现与上限**：没有 `list_folders`；`list_tasks`/`read_page` 无条数/字符上限；`search` 名字太通用；没有 readOnly/destructive annotations。

### P2

10. 协议固定 `2024-11-05`，没有 `instructions`/`server_status`（工作区、构建哈希、当前策略、pid），出问题很难自查。
11. 测试脚本改写真实 `%APPDATA%\xin\config.json`（`p4-mcp-perm-test.cjs`），崩溃/被杀就把用户配置留在临时工作区；没有 `XIN_DATA_DIR` 这类隔离入口。
12. 启动即迁移/清理，读模式也不是纯只读；`save_config` 也是非原子写。

## 5. 建议的最小改法

### 5.1 策略热重载（P0-1）

- `run_stdio` 持有 `mut core`；每次 `tools/call` 前调用 `core.reload_mcp()`：
  - 重新读 `cfg_path`（解析失败 → 直接报错，fail closed）；
  - 更新 `cfg.mcp`；
  - 比较 `cfg.workspace` 与当前 `self.ws`，不一致 → `Err("工作区已切换，请重启 MCP/重连")`。
- `mcp_permissions_get` 自然返回新值。
- `save_config` 改成「临时文件 + rename」，避免 MCP 读到半截 JSON。
- 对应 dbx：**每次请求重读中央策略**；这是投入最小、收益最大的一条。

### 5.2 独立 MCP 二进制（P0-2）

- 新增 `src-tauri/src/bin/xin-mcp.rs`（或把 core 抽成 lib），只做 stdio，不带 Tauri/WebView；Cargo 产出 `xin-mcp.exe`。
- Tauri 用 `externalBin` 随安装包分发；设置页复制配置指向它，而不是 GUI exe。
- 迁移期兜底：
  - `xin-mcp.cmd` 加 `if errorlevel 1 exit /b 1`，不要静默跑旧副本；
  - 复制到**版本化目录**（如 `run\<源文件哈希>\xin.exe`），不要覆盖正在运行的副本；
  - 设置页的「复制配置」改用这个稳定入口。
- 这样 GUI 更新、MCP 常驻、用户不关 agent 三者互不打架。

### 5.3 写冲突与不可逆操作（P0-3/P0-4）

- `page` 加 `rev INTEGER NOT NULL DEFAULT 0`；`page_save` 带 `expected_rev`，不匹配返回当前 `rev` + 错误；`read_page`/`create_page`/`update_page` 都返回 `rev`。不要用秒级 `mtime` 当版本号。
- `EditorPane` 记录加载时的 `rev`；每 2s 或窗口聚焦时轻量查 `rev`；不一致显示「磁盘内容已更新」条，提供「重新加载 / 覆盖」；自动保存必须带 `expected_rev`。
- `update_page` 的 `markdown` 入口：要么改为仅 `blocks`，要么显式标注「整页替换、会丢失内联样式/嵌套」，并要求 `expected_rev`。
- `update_task(delete)`：拆成 `delete_task`（destructive）或按参数门控（只有 `all` 允许）；补 `destructiveHint`。
- 默认策略建议从 `rw` 改为 `read`，特别是删除已经不可逆。

### 5.4 搜索与存储（P1）

- `SearchIndex::query` 开头 `self.reader.reload()`（跨进程提交可见；GUI 搜索同样受益）。
- `open_workspace` 设 `journal_mode=WAL`、`synchronous=NORMAL`；Git 忽略 `*.sqlite-wal` / `*.sqlite-shm`，提交前 `wal_checkpoint(TRUNCATE)`。
- `write_page_files` 用临时文件 + rename；跨进程再加 per-page lock 或把 blocks 作为 DB 唯一真源、文件异步派生。

### 5.5 工具面（P1/P2）

- 加 `list_folders`；`create_page` 校验 folder 存在，错误文案给出有效 id。
- 加 `limit/offset`（`list_pages`、`list_tasks`）和 `max_chars`/`format`（`read_page`）；`list_tasks` 默认 50。
- 工具名加 `xin_` 前缀（至少把 `search` 改 `search_pages`），旧名保留 alias 过渡。
- 补 annotations：读工具 `readOnlyHint: true`，删除类 `destructiveHint: true`；加 `title`。
- 初始化返回 `instructions`（工作区、策略、写冲突提示）和 `server_status`（构建哈希、pid、策略、工作区）。
- 协议支持 2025-06-18：回显客户端版本（不支持的才回落到 2024-11-05）。

### 5.6 测试隔离（P2）

- 加 `XIN_DATA_DIR`（或 `XIN_CONFIG`）环境变量，测试全部用它；禁止测试写真实 APPDATA。
- 把本次审计固化成 `scripts/mcp-conflict-audit.cjs`：策略热重载、跨进程搜索、丢失更新、破坏性门控、未知字段各一条。

## 6. 验收标准（v3 算不算修好）

- GUI 里把权限从「全部」改「只读」→ 下一次 MCP 调用立即拒绝写，无需重启。
- GUI 切换工作区 → MCP 明确报「工作区已切换」，不再往旧目录写。
- 重编译后重连 MCP → `server_status.build` 是新哈希；副本被占用时给出可见错误，不静默跑旧版。
- 两个客户端编辑同一页 → 后写者拿到冲突错误，不静默覆盖；GUI 能看到「磁盘已更新」。
- GUI 搜索能立刻命中 MCP 新建的页。
- `rw` 下 `update_task(delete)` 被拒；`all` 下才允许，且工具带 destructive 标注。
- 未知任务字段被拒，并列出有效字段名。
- 8 并发写 + 1 次 GUI 保存无 `SQLITE_BUSY`；`read_page`/`list_tasks` 有上限。

## 7. 复现

主检查已固化到 `scripts/mcp-audit.cjs`：每次创建临时 APPDATA + 临时工作区，**不读写真实配置**。

```pwsh
node scripts\mcp-audit.cjs                      # 默认 src-tauri\target\debug\xin.exe
node scripts\mcp-audit.cjs path\to\xin.exe      # 指定二进制
```

当前预期是 **17/22**；5 个 FAIL 正好对应第 4 节的 P0/P1 缺口（策略热重载、markdown 样式/嵌套、跨进程搜索、未知字段）。修好后应变成 22/22。

其余专项是本次临时脚本：丢失更新/脏 folder（`xin-mcp-audit2.cjs`）、启动副作用（`xin-mcp-audit3.cjs`）；包装脚本的行为可直接复现：

```pwsh
$req='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
$req | cmd /c scripts\xin-mcp.cmd   # 副本被占用时观察哈希/mtime 是否变化
```

