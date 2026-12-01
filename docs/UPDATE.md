# Windows 自动更新（签名清单 / 便携版）

> 当前是**手动检查 + 两步安装**的签名更新：先「下载」暂存，再「重启并安装」。
> 仅支持 Windows 便携版 / 用户可写目录；`Program Files` 等受保护目录请用安装器更新。
>
> **更新器功能已冻结。** 明确不做：双阶段健康标记/运行期 watchdog、周期自动检查、
> Authenticode 证书、后台静默安装等。见 [更新器-非目标清单](更新器-非目标清单.md)；
> 恢复任何一项前先在该文件留下批准记录。

## 1. 生成签名密钥（只做一次）

```pwsh
node scripts\update-keygen.cjs --out update-key.json
# 输出 XIN_UPDATE_PUBKEY=...
```

- `update-key.json` 含私钥，**不要提交、不要放进发布包**；仓库已忽略 `update-key*.json`。
- 公钥通过构建环境注入二进制；私钥只用于签名更新包。

## 2. 构建带公钥/更新源的版本

```pwsh
$env:XIN_UPDATE_PUBKEY="<上一步输出的 public key>"
$env:XIN_UPDATE_ENDPOINT="https://your-host/xin/manifest.json"
pnpm tauri build
```

- `XIN_UPDATE_PUBKEY` 会编译进 release 二进制；release 不再接受运行时改公钥。
- `XIN_UPDATE_ENDPOINT` 编译为默认值，运行时仍可用同名环境变量覆盖（签名仍保护内容）。
- debug 构建允许运行时 `XIN_UPDATE_PUBKEY`，方便本地联调。

## 2.5 安装器（每用户，无管理员）

```pwsh
pnpm build:installer
# 产物：src-tauri\target\release\bundle\inno\xin_0.1.0_x64-setup.exe
```

- Inno Setup 6.7 构建，**简体中文界面**；默认装到 `%LOCALAPPDATA%\xin`（用户可写），**不需要 UAC**；
- 安装包带 `xin.exe`、`xin-mcp.exe` 和卸载程序；首次安装会检测 WebView2，缺失时用随包的
  bootstrapper 安装（需要联网）；
- 静默安装：`xin_0.1.0_x64-setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=C:\path`；
  静默卸载：`unins000.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`；
- `tauri.conf.json` 已设 `bundle.active=false`：`pnpm tauri build` 只出 exe，不再出 NSIS 包；
- 从旧 NSIS 版升级时，安装器会删掉旧的 `uninstall.exe` 和卸载注册项，不会出现两条「Xin」；
- 未做 Authenticode（按决定），首次运行可能有 SmartScreen “未知发布者”；
- `Program Files`/perMachine 不在自更新范围；更新器会明确报错，请用安装器或手动替换。

## 2.6 GitHub Releases 更新通道（当前采用的主流做法）

- 客户端固定拉：`https://github.com/MirJiang/xin/releases/latest/download/latest.json`；
- 每次发版，`.github/workflows/release.yml` 会：
  1) 用仓库变量 `XIN_UPDATE_ENDPOINT` / `XIN_UPDATE_PUBKEY` 编译（公钥编进二进制、endpoint 作为默认值）；
  2) 打完 `xin-v<tag>-win64.zip` 后用 `scripts/update-sign.cjs` 签出 `latest.json`（url 指向本 tag 的 zip）；
  3) 把 `latest.json` 和安装包/zip 一起发布到该 tag 的 GitHub Release。
- 私钥只在仓库 Secret `XIN_UPDATE_SIGNING_KEY`（内容 = `update-key.json` 原文）里，供 CI 签名；
  本机备份在 `%USERPROFILE%\.xin\update-key.json`（**丢失后无法再签新版本，务必备份**）。
- `releases/latest` 会自动跳过 draft / prerelease；仓库是 public，客户端不需要任何鉴权。
- 国内拉 GitHub 如果变慢，后续可以把 endpoint 换成对象存储/CDN（清单格式不变，换 host 需重新构建）。

## 3. 打包与签名 0.2.0

```pwsh
# 1) 把新版本的 xin.exe + xin-mcp.exe 打成根目录 zip
Compress-Archive -Path .\release\xin.exe,.\release\xin-mcp.exe -DestinationPath .\xin-0.2.0.zip -Force

# 2) 生成 manifest（自动计算 size/sha256，并用私钥签名）
node scripts\update-sign.cjs `
  --key update-key.json `
  --zip .\xin-0.2.0.zip `
  --url https://your-host/xin/xin-0.2.0.zip `
  --version 0.2.0 `
  --notes "修复……" `
  --out .\manifest.json
```

把 `manifest.json` 和 zip 上传到 HTTPS 主机，`XIN_UPDATE_ENDPOINT` 指向 manifest 即可。

发布前用**客户端同一份代码**校验清单（不要另写 Python 校验器，payload 会漂移）：

```pwsh
.\src-tauri\target\release\xin.exe --verify-manifest .\manifest.json --pubkey <base64 公钥>
# 成功：ok 0.2.0 sha256=… size=… url=…；失败：退出码 2 + 原因
```

签名 payload：

```
xin-update-v1\n{version}\n{sha256}\n{size}\n{url}
```

更新器会：
1. 校验 manifest 的 Ed25519 签名（用编译进二进制的公钥）；
2. 要求 HTTPS（仅 `127.0.0.1` / `localhost` 允许 HTTP 调试）；
3. 下载后校验 `size` + SHA-256；
4. 只接受 zip 根目录的 `xin.exe` 与 `xin-mcp.exe`，拒绝路径穿越和其他文件；
5. 暂存到 `%LOCALAPPDATA%\xin\updates\<version>\`（**下载阶段应用不退出**，设置页显示进度；
   完成后按钮变成「重启并安装」）；
6. 点「重启并安装」后启动 PowerShell 助手：等当前进程退出 → 用 `[IO.File]::Replace` **原子替换**
   安装目录的 `xin.exe` / `xin-mcp.exe`（旧文件同时成为 `.bak`；即使 MCP 副本正在运行也能替换，
   旧会话继续跑旧映像）→ 启动新版本 → 等待 `healthy.json`（默认 60s，
   `XIN_UPDATE_HEALTHY_TIMEOUT` 可调）；
7. 新版本 boot 成功后前端调用 `update_mark_healthy` 写标记；超时/进程退出/替换失败 →
   还原 `.bak` 并重启旧版本，结果写 `last-result.json`。

### 界面流程（左下角入口 + 弹窗）

| 状态 | 左下角按钮 | 更新弹窗 |
|---|---|---|
| 没有新版本 | **不显示** | —（不会出现） |
| 有新版本 | 「有新版本 x.y.z」 | 更新内容 + 包大小 + **取消 / 下载** |
| 下载中 | 「下载中 37%」 | 弹窗内进度条 + `正在下载 37%（4.5 / 12.1 MB）`，取消置灰 |
| 已下载 | 「更新已就绪」 | `已下载 x.y.z（n MB）…` + **稍后 / 重启并安装** |
| 正在安装 | 「更新已就绪」 | 应用退出，助手替换文件并重新打开 |

启动 8s 后静默检查一次：有新版本才让左下角按钮出现（没有就完全不显示）。
「取消 / 稍后」只关闭弹窗，已下载的包会保留——再点按钮直接回到对应状态。
关于页保留「检查更新」作为手动入口；发现更新时打开同一个弹窗。

命令层对应关系：`update_download`（第一步）、`update_install`（第二步，参数
`{ version }` 可选；不传或暂存不存在时退回「下载 + 安装」）。

## 4. 本地联调（不替换真实文件）

```pwsh
$env:XIN_UPDATE_ENDPOINT="http://127.0.0.1:8811/manifest.json"
$env:XIN_UPDATE_PUBKEY="<public key>"
$env:XIN_UPDATE_DRY_RUN="1"
.\src-tauri\target\debug\xin.exe --bridge 8803
# POST /cmd/update_check                 -> 有新版本？
# POST /cmd/update_download              -> 只下载/校验/解压（SSE /events 推 update-progress）
# POST /cmd/update_install {"version":"0.2.0"}  -> dry-run 下只返回暂存信息，不退出、不替换
```

若要测试真实替换，必须在**便携目录**（非 `target\debug|release`）并把
`XIN_UPDATE_ALLOW_DEV=1` 仅作为开发期开关；生产不要设置。

要完全隔离配置/暂存/MCP 副本（不动真实 APPDATA/LOCALAPPDATA）：设置 `XIN_DATA_DIR=<空目录>`，
config、`updates\`、`mcp\run\` 都会落在它下面。

## 5. 安全边界

- 签名覆盖 version / sha256 / size / url；notes 仅展示，不参与签名。
- 更新包不包含数据库、配置、工作区；只替换两个程序文件。
- 下载与安装分两步：下载阶段不退出应用；安装必须由用户点「重启并安装」，不做静默替换。
- `update_install` 只接受已通过校验的暂存包，且拒绝不比当前版本新的版本号（防降级/伪造参数）。
- 不会自动提权；安装目录不可写会直接报错。
- 替换前会把旧文件备份为 `xin.exe.bak` / `xin-mcp.exe.bak`（`File.Replace` 同时完成替换与备份，
  旧文件仍被运行时也可以替换；残留的 `~RF*.TMP` 下次更新清理）。任一文件替换/重启/**健康检查**
  失败，助手会用 `.bak` 还原并重启旧版本，结果写到
  `%LOCALAPPDATA%\xin\updates\last-result.json`；设置 → 关于 会显示上次失败。
- 健康标记只在 boot 成功后写；如果新版本启动后立即崩溃/白屏，会在 60s 内回滚。
  健康标记写入之后的运行期崩溃不会自动回滚。
- `.bak` 保留在安装目录，可用于手工回退；下一次更新会覆盖。
- 启动 8s 后做一次后台检查，发现新版本在顶部提示「查看 / 忽略」；安装仍需点击确认。
  「忽略」按版本记在 localStorage，不会反复打扰。
- 回滚只覆盖“替换/重启/启动健康检查失败”，不覆盖新版本运行一段时间后崩溃；Program Files
  安装器/提权不在支持范围。

## 6. 明确不做

以下项已冻结，**不要因为“顺手”重新实现**：

- 启动 2–3 分钟后的双阶段健康标记、运行期 watchdog、自动降级；
- 周期自动更新检查（仅启动一次 + 关于页手动）；
- Authenticode 代码签名证书；
- 后台静默安装、自动 UAC 提权。

完整原因、替代方案和“什么情况下才重新考虑”见
[更新器-非目标清单](更新器-非目标清单.md)。
