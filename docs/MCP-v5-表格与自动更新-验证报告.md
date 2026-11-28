# MCP v5：表格支持 + 签名自动更新 · 验证报告

> **后续 v6（2026-11-28）**：更新助手加入 `.bak` 备份、失败自动还原/重启和
> `last-result.json`；启动 8s 后台检查 + 顶部提示已实测。见
> [MCP-v6-更新回滚与后台提示-验证报告](MCP-v6-更新回滚与后台提示-验证报告.md)。
> 本文“已知缺口”里的 Authenticode、周期检查、运行期自动回滚已由
> [更新器-非目标清单](更新器-非目标清单.md) 明确冻结，不要再当 TODO。

> 2026-11-28 · Windows-only。
> 结论：**markdown 表格已映射为 BlockNote table（GUI 实测 1 表/2 行/4 格）；签名更新器完成
> manifest 校验 → 下载 → SHA/size → 解压白名单 → 暂存 → PowerShell 替换 → 重启的闭环，
> 本地签名更新链路（check + dry-run install）实测通过；篡改 manifest 被拒。**

## 1. markdown 表格

- `md_to_blocks` 开启 `Options::ENABLE_TABLES`，解析 `TableHead` / `TableRow` / `TableCell`。
- 输出 BlockNote `table` 块：
  - `content.type = "tableContent"`
  - `headerRows` / `headerCols`
  - `rows[].cells[]` 带 `tableCell` props（colspan/rowspan/对齐/颜色）
- `blocks_to_md` 反向输出 GFM 表格（表头 + `---` 分隔）。
- `blocks_to_text` 把单元格文本纳入搜索索引。
- 实测：
  - `cargo test md::tests` 3/3（基础、富文本、表格）
  - 真实 GUI（CDP）：`table=1`、`tr=2`、`td/th=4`，表头与加粗单元格正常。

## 2. 签名自动更新

### 协议

manifest：

```json
{
  "version": "0.2.0",
  "notes": "…",
  "url": "https://…/xin-0.2.0.zip",
  "sha256": "<64 hex>",
  "size": 18866988,
  "signature": "<base64 Ed25519>"
}
```

签名 payload：`xin-update-v1\n{version}\n{sha256}\n{size}\n{url}`。

### 安全链路

1. `update_check`：HTTPS（仅 localhost 允许 HTTP）→ 拉 manifest → 校验 Ed25519（公钥编译进 release）→ semver 比较。
2. `update_install`：再次校验 → 下载 → 校验 `size` 与 SHA-256 → 打开 zip。
3. 解压白名单：只接受根目录 `xin.exe` / `xin-mcp.exe`；拒绝 `..`、目录、其他文件。
4. 暂存：`%LOCALAPPDATA%\xin\updates\<version>\`。
5. 替换：写 PowerShell 助手 → 等当前 PID 退出 → 重试复制两个文件 → 重启 `xin.exe`。
6. 安装目录必须可写；`target\debug|release` 默认拒绝（`XIN_UPDATE_ALLOW_DEV=1` 仅测试）。

### UI

设置 → 关于：
- 显示实际版本 / build（来自 `app_paths`，不再硬编码）。
- 「检查更新」→ 显示最新版本 / 大小 / notes；有更新时出现「下载并安装」。
- 未配置 endpoint/pubkey 时给出明确提示。

### 实测

| 项 | 结果 |
|---|---|
| 单元测试 | 6/6：版本比较、签名验签/篡改、SHA/payload、zip 缺文件/路径穿越、解压两文件 |
| 本地签名链路 | 0.2.0 fixture：`update_check` → `available=true`；`update_install`（dry-run）→ 暂存 18.8 MB zip，解出 `xin.exe` + `xin-mcp.exe` |
| **便携目录真实替换** | **PASS**：debug 旧包（hash `3A3238…`）→ release 新包（`B2DDAA…`）；PowerShell 日志 `copied xin.exe/xin-mcp.exe`；新进程从便携目录重启，CDP 可连 |
| **后台检查/提示** | **PASS**：启动 8s 后顶部出现「发现新版本 0.2.0」；点「查看」跳到设置 → 关于；「忽略」写入 localStorage |
| 篡改 manifest | 改 size 后 `update_check` → **「更新签名校验失败」** |
| 真实 GUI（release） | 关于页显示 build；未配置更新源时点检查 → 明确错误提示 |
| 全量回归 | cargo **43 通过**（23 lib + 20 integration）、`mcp-audit` **26/26**、p2/p4/p3 全绿、`pnpm build`、`pnpm tauri build --no-bundle` 通过 |

## 3. 已知缺口

1. **Program Files/提权/回滚**：真实替换只在可写便携目录验证；受保护目录需要安装器，替换中断时没有双版本回滚。
2. **没有 Authenticode 代码签名**：只有更新包 Ed25519 签名；Windows 安装包仍未证书签名。
3. 表格暂不支持合并单元格、列宽写回；markdown 表格只映射基础行列。
4. 后台检查固定 8s 后执行一次，不做周期轮询；同一版本「忽略」记录在 localStorage。
5. Windows-only（按用户要求）；macOS/Linux 未验证。

## 4. 复现

```pwsh
# 表格
cargo test --manifest-path src-tauri\Cargo.toml md::tests

# 更新单元测试
cargo test --manifest-path src-tauri\Cargo.toml update::tests

# 本地签名更新（dry-run）
node scripts\update-keygen.cjs --out "$env:TEMP\update-key.json"
# 打包 zip / 生成 manifest 后：
$env:XIN_UPDATE_ENDPOINT="http://127.0.0.1:8811/manifest.json"
$env:XIN_UPDATE_PUBKEY="<public key>"
$env:XIN_UPDATE_DRY_RUN="1"
.\src-tauri\target\debug\xin.exe --bridge 8803
# POST /cmd/update_check, /cmd/update_install
```

完整发版流程见 [UPDATE.md](UPDATE.md)。
