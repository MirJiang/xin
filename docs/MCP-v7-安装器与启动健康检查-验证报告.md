# MCP v7：每用户安装器 + 启动健康检查 · 验证报告

> **历史记录（2026-11-29 更新）**：安装器已从 Tauri 自带 NSIS 换成 Inno Setup 6.7
> （中文界面、品牌大图、每用户安装），实现见 [安装器改版-候选方案](安装器改版-候选方案.md) 与
> [UPDATE.md](UPDATE.md) §2.5。本报告第 1 节的 NSIS 命令只保留为当时的验证记录，**不要照用**。
>
> 2026-11-28 · Windows-only；按用户决定，**不做 Authenticode 证书**。
> 更新器已冻结；明确不做的项见 [更新器-非目标清单](更新器-非目标清单.md)。
> 结论：**NSIS 每用户安装器已构建并完成静默安装/卸载验证；更新助手加入启动健康标记，
> 新版本启动失败或 60s 内未报到会自动回滚。**

## 1. NSIS 每用户安装器

`tauri.conf.json`：

```json
"bundle": {
  "targets": ["nsis"],
  "windows": {
    "nsis": { "installMode": "currentUser", "displayLanguageSelector": false }
  }
}
```

- 默认装到用户目录（`%LOCALAPPDATA%` 下，用户可写），**不需要管理员/UAC**；
- 安装包包含 `xin.exe` + `xin-mcp.exe`（sidecar）；
- 未签名（按决定不做 Authenticode）；首次运行可能弹 SmartScreen “未知发布者”，
  属预期，用户点“更多信息 → 仍要运行”；
- 装到 `Program Files`（perMachine）不在支持范围：更新器会明确报错，要求安装器/手动替换。

实测：

| 项 | 结果 |
|---|---|
| 构建 | `xin_0.1.0_x64-setup.exe`，7,302,887 字节（约 6.96 MiB） |
| 静默安装 | `/S /D=<临时目录>` exit 0；`xin.exe` / `xin-mcp.exe` / `uninstall.exe` 均存在 |
| 静默卸载 | `/S` exit 0；安装目录被删除 |
| 安装目录 | 用户可写，因此后续便携替换式自更新可用 |

## 2. 启动健康检查（二次恢复）

之前只判断“新进程 3s 内没退出”；如果新版本能启动但 UI/初始化失败，仍会留下坏版本。
现在：

1. 助手替换前写 `pending.json`；
2. 启动新 `xin.exe` 后等待 `healthy.json`（默认 60s，可用
   `XIN_UPDATE_HEALTHY_TIMEOUT` 缩短测试）；
3. 新版本前端在 **boot 成功后**调用 `update_mark_healthy`，写 `healthy.json`；
4. 若进程提前退出 / 超时未报到：
   - 杀掉新进程；
   - 用 `.bak` 还原两个文件；
   - 重启旧版本；
   - 写 `last-result.json`（`ok:false`，错误如 `new version did not become healthy within 8s`）。

### 实测

| 场景 | 结果 |
|---|---|
| 正常升级 | 助手日志 `started new version (healthy)`；`last-result.json` `ok:true`；新版本运行 |
| 模拟启动不健康 | 设 `XIN_UPDATE_NO_HEALTHY=1`、timeout 8s；结果 `ok:false`，错误 “did not become healthy”；`restored xin.exe` + `restored xin-mcp.exe`；旧版本重启 |
| 替换时文件被占用 | 上一轮已验证：`xin-mcp.exe` 被锁 → `xin.exe` 从 `.bak` 还原，旧版本重启 |
| 新版本启动后崩溃 | 未覆盖：健康标记一旦写入，后续运行时崩溃不会自动回滚（见缺口） |

## 3. 测试结果

| 项目 | 结果 |
|---|---|
| `cargo test` | **45 通过**（25 lib + 20 integration） |
| `mcp-audit.cjs` | **26/26** |
| `pnpm build` | 通过 |
| `pnpm tauri build` | 通过（NSIS 安装器 6.96 MiB） |
| 静默安装/卸载 | 通过 |
| 健康升级 | 通过 |
| 不健康回滚 | 通过 |
| 文件占用回滚 | 通过（v6） |
| 后台更新提示 | 通过（v6） |

## 4. 明确不做 / 已知缺口

1. **运行时崩溃自动回滚**：明确不做；健康标记写入后（boot 成功）再崩溃不会自动回滚。
   不做双阶段标记/外部 watchdog，保留 `.bak` 手工回退。原因见
   [更新器-非目标清单](更新器-非目标清单.md#1-双阶段健康标记--运行期-watchdog)。
2. **Authenticode**：明确不做（按用户决定）；SmartScreen/企业策略仍可能拦截。
3. **周期自动检查**：明确不做；仅启动 8s 一次 + 关于页手动。
4. 表格仍不支持合并单元格、列宽写回。
5. Windows-only；macOS/Linux 未验证。
6. 安装器自身不参与自更新：更新仍是下载两个 exe 并替换；卸载信息/快捷方式保留。

## 5. 复现

```pwsh
pnpm tauri build
# 安装器：src-tauri\target\release\bundle\nsis\xin_0.1.0_x64-setup.exe
# 静默安装到临时目录：
#   setup.exe /S /D=C:\Temp\xin-install
# 健康回滚：便携目录 + 设置 XIN_UPDATE_NO_HEALTHY=1 + XIN_UPDATE_HEALTHY_TIMEOUT=8
# 结果：%LOCALAPPDATA%\xin\updates\last-result.json
```
