# MCP v3：拆分独立进程 + P0 修复 · 验证报告

> **后续 v4（2026-11-28）**：已修复 markdown 富文本保真（审计 26/26）、SQLite WAL、页面文件原子写、
> GUI 外部变更轮询/主动冲突提示。本文保留 v3 的历史结论；剩余项见
> [MCP-v4-富文本与WAL-验证报告](MCP-v4-富文本与WAL-验证报告.md)。

> 2026-11-28 · 范围：把 MCP 从 GUI exe 拆成独立 `xin-mcp`（共享 `xin-core`），同时修复上一轮审计的 P0：
> 策略/工作区热重载、页面写冲突 `rev/expected_rev`、不可逆操作门控。
> 结论：**拆分与 P0 全部落地；Rust 29 项、前端构建、4 套 MCP 回归、Tauri dev/build、真实 GUI 冲突流程均通过。**
> 仍留 2 个已知缺口：markdown→blocks 富文本保真、SQLite 仍为 rollback journal（未切 WAL）。

## 1. 结构：一个库、两个进程

```
xin-core（lib）
├── core / db / md / search / sync / ai / mcp / mcp_host
├── xin（Tauri 桌面壳）        main.rs + commands.rs + bridge.rs
└── xin-mcp（独立 stdio）      src/bin/xin-mcp.rs
```

- `Cargo.toml`：`[lib] xin_core` + `[[bin]] xin` + `[[bin]] xin-mcp`，`default-run = "xin"`。
- GUI 的 `--mcp` 只作为旧配置回退；新配置一律指向独立二进制。
- `xin-mcp` debug 18.9 MB / release **5.8 MB**（GUI debug 37.9 MB），不链接 Tauri/WebView。

## 2. 分发：Tauri sidecar + 稳定运行副本

- `tauri.conf.json`：`bundle.externalBin = ["binaries/xin-mcp"]`。
- `scripts/build-sidecar.cjs`：构建 `xin-mcp`，按 `rustc -vV` 的 host triple 复制到
  `src-tauri/binaries/xin-mcp-<triple>[.exe]`。tauri-build 会在编译前校验 sidecar 存在，
  脚本先放占位/旧文件再覆盖，避免鸡生蛋。
- `beforeDevCommand` / `beforeBuildCommand` 已接入；`pnpm sidecar` 可单独构建。
- `mcp_host.rs` 把 sidecar 暂存到稳定路径：
  `%LOCALAPPDATA%\xin\mcp\run\xin-mcp.exe`（macOS/Linux 用各自 data dir）。
  - 源文件更新时尝试覆盖；旧 MCP 正在运行 → Windows 拒绝覆盖，返回
    `mcp_note="运行副本暂未更新（可能正被旧 MCP 占用）"`，下次重连/重启 app 再刷新。
  - 设置页「一键复制配置」指向这个副本，不再指向 `current_exe()`。
  - 自动更新只需替换安装目录的 sidecar；运行中的旧副本不影响 GUI 更新。
- 开发期 `scripts/xin-mcp.cmd` 改为跑 `target\debug\xin-mcp.exe` 的唯一副本
  `%LOCALAPPDATA%\xin-mcp\run\dev-*.exe`；copy 失败硬报错，不再静默跑旧版。
- `server_status` 返回 `build / pid / exe / workspace / policy / config / tools`；
  `serverInfo.version` 带 build（如 `0.1.0+7aafb99d-dirty`）。

## 3. 策略与工作区：每次调用重读，切换 fail closed

- `Core::reload_mcp_settings()` 在每次 `tools/call` 前读 `config.json`：
  - 解析失败 → 直接返回错误（fail closed），不会沿用旧权限；
  - `mcp` 字段更新 → 改权限无需重启；
  - 工作区与启动时不一致 → 返回「工作区已切换，请重启 MCP 连接」；
  - 启动时就缺失的工作区仍返回原来的 `workspace not found`，不会被误报成“切换”。
- `mcp_permissions_get` 返回重读后的值。
- 实测：`read → all` 不重启，下一次 `create_page` 立即放行；反向收紧同理。
- `mcp_reloads_policy_and_pins_workspace` 单测覆盖策略变更与工作区拒绝。

## 4. 页面写冲突：rev + expected_rev + GUI 提示

- `page` 表新增 `rev INTEGER NOT NULL DEFAULT 0`（旧工作区自动迁移）。
- `PageRow` 返回 `rev`；`page_save(id, blocks, expected_rev)`：
  - 先做条件 `UPDATE ... WHERE id=? AND rev=?` 抢新 rev，输家直接 `REV_CONFLICT:<current>`，
    **不写磁盘文件**；
  - 成功后 `rev+1`，再写 `.md`/`.json`；
  - 不传 `expected_rev` 保持旧的 last-write-wins（MCP 可显式传，GUI 必传）。
- MCP `read_page` 返回 `page.rev`；`update_page` 接受 `expected_rev`。
- `EditorPane` 记录加载 rev，自动保存带 rev；冲突时：
  - 暂停自动保存；
  - 显示「磁盘上的内容已更新（rev N），自动保存已暂停」；
  - 提供「重新加载 / 用当前内容覆盖」。
- 实测（真实 GUI + CDP）：GUI 打开 `rev0` → MCP 写 `rev1` → 在编辑器输入触发保存 →
  出现冲突条、磁盘仍是 `rev1`；点「重新加载」后编辑器变成 `v1`，冲突条消失。

## 5. 安全与工具面

- 新增 `delete_task`（`destructiveHint: true`），只允许「全部」。
- `update_task(delete=true)` 保留兼容，但「读写」下直接拒绝并提示改用 `delete_task`。
  —— 现在 `rw` 与 `all` 对删除有真实区别，和设置页文案一致。
- `tool_kind` 不再把未暴露的工具当挡箭牌；读工具补 `readOnlyHint`、`openWorldHint=false`。
- `resolve_task_fields` 严格校验：未知字段报错并列出「名称（id）」；
  数字 key 仍支持原始字段 id。
- `SearchIndex::query` 前 `reader.reload()`：另一个进程（GUI/MCP）刚提交的页立即可搜。
- 新增 `list_folders`；`list_pages`/`list_tasks` 加 limit（默认 200/100，上限 1000），
  `read_page` 加 `max_chars`（默认 100k）；`create_page` 的无效 folder 报「文件夹 N 不存在」。
- `initialize` 返回 `instructions`，协议协商支持 2025-06-18（客户端请求 2024-11-05 也兼容）。

## 6. 测试结果

| 项目 | 结果 |
|---|---|
| `cargo test` | **31 通过**（14 lib + 17 integration），含 `page_save_rejects_stale_rev`、`mcp_reloads_policy_and_pins_workspace` |
| `pnpm build`（tsc + vite） | 通过 |
| `node scripts\mcp-audit.cjs` | **24/26**；2 个 FAIL 是已知 markdown 保真（见 §7） |
| `scripts\mcp-test.cjs` | ALL PASSED（页面/搜索/索引） |
| `scripts\p2-task-test.cjs` | ALL PASSED（含 `delete_task`、缺失工作区不静默替换） |
| `scripts\p4-mcp-perm-test.cjs` | ALL PASSED（权限/逐工具/总开关） |
| `scripts\p3-sync-test.cjs` | ALL PASSED（Git 同步未受影响） |
| `pnpm tauri dev` | sidecar 构建、Vite、GUI 启动正常 |
| `pnpm tauri build --debug --no-bundle` | 通过，sidecar 校验通过 |
| `pnpm tauri build --no-bundle`（release） | 通过；GUI release 10.0 MB、`xin-mcp` release 5.8 MB；release app 能解析 sidecar 并暂存 |
| 真实 GUI 冲突流程（CDP） | 通过：冲突条 + 重新加载后 `v1`，磁盘未被 `Xv0` 覆盖 |
| 设置页 MCP 面板（CDP） | 显示「独立进程 xin-mcp · stdio · build …」、13 个工具、暂存路径 |

## 7. 已知缺口

1. **markdown→blocks 仍是扁平 MVP**：`update_page(markdown)` 会丢内联样式/嵌套列表（审计 2 个 FAIL）。
   当前已在工具描述和 README 标注「整页替换，慎用」；推荐 agent 更新用 `blocks`。
   彻底修需要 `pulldown-cmark` → BlockNote inline/children 的映射，留待下一批。
2. **SQLite 仍是 rollback journal**（文件头 `1/1`），未切 WAL；并发读写靠 5s busy_timeout。
3. **GUI 页面列表不会自动出现 MCP 新建的页**（已打开页面的冲突有保护；列表需重新聚焦/重开）。
4. **macOS / Linux 的 sidecar 路径、签名/公证、安装器未在真机验证**；当前只在 Windows 验证。
5. 自动更新只完成了「稳定副本 + 可刷新」的地基，未接 updater 流程。

## 8. 复现

```pwsh
pnpm sidecar
node scripts\mcp-audit.cjs                      # 24/26，2 个 markdown 已知项
node scripts\mcp-test.cjs                       # 页面/搜索
node scripts\p2-task-test.cjs                   # 任务/删除门控
node scripts\p4-mcp-perm-test.cjs               # 权限
node scripts\p3-sync-test.cjs                   # Git 同步
cargo test --manifest-path src-tauri\Cargo.toml
pnpm tauri dev
```

真实 MCP 配置（设置页一键复制）：

```json
{
  "mcpServers": {
    "xin": {
      "command": "%LOCALAPPDATA%\\xin\\mcp\\run\\xin-mcp.exe",
      "args": []
    }
  }
}
```
