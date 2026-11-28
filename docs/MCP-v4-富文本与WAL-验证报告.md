# MCP v4：富文本、WAL、原子写与外部变更刷新 · 验证报告

> **后续 v5（2026-11-28）**：markdown 表格已映射 BlockNote table，并加入签名自动更新（检查/下载/替换）。
> 见 [MCP-v5-表格与自动更新-验证报告](MCP-v5-表格与自动更新-验证报告.md)。

> 2026-11-28 · Windows-only 稳定化批次。
> 结论：**markdown→BlockNote 保真、SQLite WAL、页面文件原子写、GUI 外部变更刷新全部落地；
> mcp-audit 从 24/26 变为 26/26，Rust 35 项、4 套 MCP 回归、Tauri release build 全绿。**

## 1. markdown → BlockNote 保真

替换了原来的扁平 MVP 解析器，接入 `pulldown-cmark 0.13`，支持：

- 标题 H1–H6、段落、软/硬换行
- **粗体**、*斜体*、~~删除线~~、`行内码`
- `[链接](url)` / `![图片](url)`
- 无序 / 有序 / 任务列表，**嵌套列表映射为 BlockNote `children`**
- 引用、fenced code block、分隔线、HTML block（降级为段落）、脚注引用
- 文本以 BlockNote inline content 数组输出（`{type:"text",text,styles}` / `{type:"link",href,content}`），
  不再把 `**粗体**` 当字面量

实测：

| 检查 | 结果 |
|---|---|
| `mcp-audit` markdown 两项 | **PASS**；整体 **26/26** |
| `cargo test md::tests` | 2/2（基础 + 富文本/嵌套列表） |
| 真实 GUI（CDP） | `<strong>`/`<em>`/`<code>`/`<a>` 均渲染；嵌套 list 的 block 在父 list block 内部；checkbox 正常 |
| 回写 `.md` | `blocks_to_md` 仍保留 `**粗体**`、`[链接](url)`、两空格缩进的子项 |

## 2. SQLite WAL

- `open_workspace`：`PRAGMA journal_mode=WAL` + `synchronous=NORMAL`，保留 5s `busy_timeout`。
- `sync.rs` 的 `.gitignore` 增加 `.app/index.sqlite-wal` / `.app/index.sqlite-shm`；
  `ensure_ignore` 会给旧工作区补上缺的 pattern，不会覆盖用户已有规则。
- 新增 `Core::checkpoint_wal()`：`PRAGMA wal_checkpoint(TRUNCATE)`，最多重试 3 次；
  在 `sync_init` / `sync_commit` / `sync_push` 前执行，避免 Git 只拿到旧主库、漏掉 WAL 里的新写入。
- 单测 `workspace_uses_wal_and_can_checkpoint` 断言 `journal_mode=wal` 且 checkpoint 成功。
- `p3-sync-test` 全绿，新增断言 `.gitignore` 同时包含 search-index 与 WAL 两个文件。

> 说明：MCP 进程如果正持有长读，TRUNCATE 可能短暂 busy；重试后仍失败会让 Git 操作报错，
> 而不是静默提交旧数据。

## 3. 页面文件原子写

- `write_page_files` 改为「临时文件 + rename」：先写 `.json` sidecar（权威），再写 `.md` 镜像；
  每个文件都在同目录替换，避免读到半截 JSON/Markdown。
- 临时文件命名 `.<文件名>.<pid>.tmp`，成功后不残留；Windows 上 rename 被拒绝时回退为
  删除目标再 rename（小窗口，但好于直接截断）。
- 单测 `page_save_rejects_stale_rev` 增加「保存后 pages 目录无 .tmp」断言。
- `.gitignore` 原有 `*.tmp` 继续覆盖临时文件。

## 4. GUI 外部变更刷新

- `App.tsx` 每 5s 刷新 folders/pages/dbs/favorites（`visibility=visible` 且不在设置页/工作区缺失时），
  侧栏可以看到 MCP 新建的页/库，不需要手动重载。
- 新增轻量命令 `page_rev`（GUI command + bridge route）：
  - `EditorPane` 每 4s 探测当前页 `rev`；
  - 发现与本地 `revRef` 不一致时，**用户还没输入就弹出「磁盘已更新」**；
  - 自动保存继续带 `expected_rev`，冲突时暂停保存，提供「重新加载 / 用当前内容覆盖」。
- 真实 GUI（CDP）验证：
  - MCP 建页后 7s 内侧栏出现「轮询页面」；
  - MCP 把已打开页写成 `rev2` 后 6s 内出现冲突条，编辑器仍显示旧内容；
  - 点「重新加载」后正文变为磁盘版本，磁盘未被旧编辑器覆盖。

## 5. 测试结果

| 项目 | 结果 |
|---|---|
| `cargo test` | **35 通过**（16 lib + 19 integration） |
| `pnpm build` | 通过 |
| `node scripts\mcp-audit.cjs` | **26/26** |
| `scripts\mcp-test.cjs` | ALL PASSED |
| `scripts\p2-task-test.cjs` | ALL PASSED |
| `scripts\p4-mcp-perm-test.cjs` | ALL PASSED |
| `scripts\p3-sync-test.cjs` | ALL PASSED（含 WAL ignore 断言） |
| `pnpm tauri build --no-bundle`（release） | 通过；release GUI + `xin-mcp` sidecar 构建成功 |
| 真实 GUI（CDP） | 富文本渲染、侧栏轮询、主动冲突条、重新加载均通过 |

## 6. 已知缺口

1. **表格 / 定义列表 / 复杂 HTML** 仍是降级文本，不映射 BlockNote table；需要时再补。
2. 段落中「文字 + 图片」混排时，图片降级为链接；单独图片会成为 image block。
3. 软换行按空格处理，不保留原始换行；对笔记场景够用。
4. 轮询是 5s/4s 的轻量方案，不是文件系统 watcher；极端情况下最多晚几秒提示。
5. 自动更新仍只完成 sidecar/稳定副本的基础，未接 updater 流程。
6. macOS/Linux 按用户要求暂不投入；当前代码未在真机验证。

## 7. 复现

```pwsh
node scripts\mcp-audit.cjs                      # 26/26
node scripts\mcp-test.cjs                       # 页面/搜索
node scripts\p2-task-test.cjs                   # 任务/删除
node scripts\p4-mcp-perm-test.cjs               # 权限
node scripts\p3-sync-test.cjs                   # Git + WAL
cargo test --manifest-path src-tauri\Cargo.toml
pnpm build
pnpm tauri build --no-bundle
```

关键文件：`src-tauri/src/md.rs`（富文本解析）、`core.rs`（WAL/原子写/rev）、`commands.rs`（page_rev）、
`src/App.tsx`（5s 刷新）、`src/components/EditorPane.tsx`（4s rev 探测 + 冲突条）。
