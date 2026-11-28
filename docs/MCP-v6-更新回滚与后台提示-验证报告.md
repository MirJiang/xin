# MCP v6：更新回滚 + 后台更新提示 · 验证报告

> **后续 v7（2026-11-28）**：加入 NSIS 每用户安装器（静默安装/卸载验证）和启动健康检查
> （boot 后未报到则自动回滚）。见
> [MCP-v7-安装器与启动健康检查-验证报告](MCP-v7-安装器与启动健康检查-验证报告.md)。
> 本文“已知缺口”里的 Authenticode、周期检查、运行期自动回滚已由
> [更新器-非目标清单](更新器-非目标清单.md) 明确冻结，不要再当 TODO。

> 2026-11-28 · Windows-only。
> 结论：**更新助手现在先备份 `.bak`，替换/重启失败会自动还原并重启旧版本；失败结果写入
> `last-result.json`，设置 → 关于 会显示上次失败。启动 8s 的后台检查 + 顶部提示也已实测。**

## 1. 回滚逻辑

PowerShell 助手（由 `update::spawn_apply` 生成）：

1. 等旧进程 PID 退出；
2. 对 `xin.exe` / `xin-mcp.exe` 逐个：
   - 新文件先复制为 `<file>.update`；
   - 旧文件备份为 `<file>.bak`；
   - 删除旧文件并 `Move-Item` 新文件到位；
3. 两个都成功后启动新 `xin.exe`，等 3s；若新进程已退出 → 视为失败；
4. 任一步失败：
   - 用 `.bak` 还原已替换的文件；
   - 重启旧 `xin.exe`；
   - 写 `%LOCALAPPDATA%\xin\updates\last-result.json`（`ok:false` + 错误 + 版本 + 时间）。
5. 成功也写 `last-result.json`（`ok:true`），并保留 `.bak` 供手工回退。

设置 → 关于 会读取 `last-result.json`；上次失败时显示：
「上次更新 0.2.0 失败：…（已回滚到旧版本）」。

## 2. 实测

### 2.1 成功替换（上一轮）

- debug 旧包 hash `3A3238…` → release 新包 hash `B2DDAA…`
- 助手日志：`installed xin.exe` / `installed xin-mcp.exe` / `started new version`
- 新进程从便携目录重启，CDP 可连 `http://tauri.localhost/`

### 2.2 强制失败 → 回滚（本轮）

- 便携目录：debug 旧包 hash `04AFBE…`
- 先用 `[IO.File]::Open(..., 'ReadWrite', 'Read')` 锁住 `xin-mcp.exe`，模拟“文件被占用”；
- 触发 0.2.0 安装：
  - `xin.exe` 替换成功；
  - `xin-mcp.exe` 删除失败（被锁）；
  - 助手执行 `restored xin.exe`，`.bak` 还原；
  - `last-result.json`：`ok:false`，错误为「文件正由另一进程使用」；
  - 旧 `xin.exe` 重启。
- 验证：`app\xin.exe` hash 仍为 `04AFBE…`（旧版），没有半新半旧。
- `xin-mcp.bak` 还原失败是预期的：旧 `xin-mcp.exe` 本身没被替换（仍被锁），所以目标仍是旧文件。

### 2.3 后台提示

- 启动 8s 后静默检查；有更新时顶部出现「发现新版本 0.2.0 · notes」；
- 点「查看」→ 设置 → 关于；点「忽略」→ 按版本写 localStorage；
- 真实 GUI（CDP）已验证。

## 3. 测试结果

| 项目 | 结果 |
|---|---|
| `cargo test` | **44 通过**（24 lib + 20 integration） |
| `mcp-audit.cjs` | **26/26** |
| `pnpm build` | 通过 |
| `pnpm tauri build --no-bundle` | 通过 |
| 便携目录成功替换 | 通过（上一轮） |
| 便携目录强制失败回滚 | 通过（hash 保持旧版、last-result=false、旧 app 重启） |
| 后台更新提示 | 通过（显示、查看跳关于、忽略 persisted） |
| `last-result.json` BOM | 单测覆盖；PowerShell 写无 BOM UTF-8，Rust 读取兼容 BOM |

## 4. 已知缺口

1. `Program Files`/提权/安装器仍未处理；回滚只覆盖替换与重启失败，不覆盖新版本运行一段时间后崩溃。
2. 没有 Authenticode 证书；更新包 Ed25519 签名之外，安装包仍未签名。
3. 后台检查只在启动 8s 后一次；没有周期轮询/多通道。
4. 表格仍不支持合并单元格、列宽写回。
5. Windows-only。

## 5. 复现

```pwsh
cargo test --manifest-path src-tauri\Cargo.toml
pnpm build
pnpm tauri build --no-bundle
# 回滚：便携目录 + 锁住 xin-mcp.exe + 关于页安装 0.2.0
# 结果文件：%LOCALAPPDATA%\xin\updates\last-result.json
```
