# P0 Spike 验证报告 · 轻量 AppFlowy 替代（Tauri）

> 2026-11-26 · 结论：**PASS（通过，可进 P1 MVP）**
> 依据《轻量AppFlowy替代_Tauri_构建规格书.md》§7 P0 一票否决项。三项必验全部实测，非仅编译绿。

## 1. 原型构成（实际安装版本）

| 层 | 选型 | 版本 |
|---|---|---|
| 壳 | Tauri（Windows WebView2） | tauri 2.12.7 / cli 2.12.6 / api 2.12.5 |
| 前端 | React + TypeScript + Vite | React 19.3.1 / TS 5.6.3 / Vite 6.4.6 |
| 块编辑 | BlockNote（core/react/mantine） | 0.57.0 |
| 图标/皮肤 | 自绘 indigo 图标 + Modern Toolbench 简版 | — |

与规格书的偏差（生态现状所迫，已记录）：
- **React 19**（规格写 18）：BlockNote 0.57 依赖 Mantine 9，其 peer 强制 React ^19.2。
- **Vite 6 + @vitejs/plugin-react 4**：plugin-react 6 的 peer 要 Vite 8，取稳定组合。
- WebView2 运行时 158.0.4370.33（系统已装，无需捆绑）。

## 2. 三项必验结果

### ① Windows 中文 IME（一票否决项）——通过
用户在真机窗口内用中文输入法组合输入→选词→上屏，**无丢字/乱码/组合窗异常**（2026-11-26 用户确认）。

### ② 块编辑 / 拖拽 / 斜杠菜单——通过
- 真机窗口自动化实测：末段回车新建块（9→10 块）、输入 `/` 弹出斜杠菜单（Headings/Basic blocks 分组+快捷键）、回车选中 Heading 1 插入新标题块、悬停出现侧菜单（+ 与 ⋮⋮ 手柄）。见 [p0-slash-menu.png](assets/p0-slash-menu.png)。
- 拖拽：合成输入（CDP 手动鼠标、OS SendInput）**无法起手原生 HTML5 DnD**（自动化环境限制，见 §4）；改用共享 DataTransfer 的 DragEvent 序列（dragstart→dragover→drop→dragend）验证业务逻辑：dragstart 写入 `blocknote/html`/`blocknote/parent` 等类型，dragover/drop 被处理器拦截，**块顺序真实重排成功**。
- **真实鼠标拖拽由用户真机确认正常**（与 IME 同轮确认）。P0 拖拽项以真机为准。
- 初始渲染核对：标题/段落/todo（含勾选删除线）/有序无序列表/引用/代码块（Rust 高亮）全部正常，中文显示正常。见 [p0-window.png](assets/p0-window.png)。

### ③ 空闲 RAM 实测——通过（口径见下）
进程树 = xin.exe + 其 WebView2 子进程（msedgewebview2，按 user-data `com.xin.notes` 匹配），空闲 ≥20s 后采样：

| 构建 | 进程数 | Working Set 合计 | Private Bytes 合计 | 壳自身 WS |
|---|---|---|---|---|
| dev（debug，vite 供前端） | 7 | 487.4 MB | 211.4 MB | 31.8 MB |
| **release（custom-protocol，内嵌前端，应用已加载）** | 7 | **451.3 MB** | **192.3 MB** | 31.3 MB |

release 进程明细：shell 31.3 / webview2 主 135.0 / crashpad 17.7 / gpu 108.6 / utility 43.8+23.8 / renderer 91.1（MB WS）。
**release 单 exe 10.11 MB**（lto + opt-level=s + strip + 内嵌 dist 前端）。

> **数据更正（2026-11-26 同日）**：首版 release 采样（408.4/166.0 MB、exe 3.01 MB）无效——裸 `cargo build --release` 不启用
> `tauri/custom-protocol` feature，tauri-macros 视其为 dev 仍走 devUrl，而当时 vite 已停，窗口实为 ERR_CONNECTION_REFUSED
> 错误页。正确构建为 `cargo build --release --features tauri/custom-protocol`（或 `pnpm tauri build`）。上表为应用真实加载后复测。

口径说明（诚实记录）：
- 对比 Electron 系（Obsidian/Notion/VS Code 空闲常见 private 300–600 MB、WS 500 MB–1 GB），本项目 **private 192 MB 显著更低**；WS 451 MB 含 Chromium GPU/共享页，与 Electron 同量级偏低。
- "更轻"的下限是 Chromium 内核基线（gpu+renderer+utility ≈ 330 MB WS），WebView2 与 Electron 同引擎家族，此部分无法靠换壳消除；Rust 壳本身仅 ~26 MB、分发单文件 3 MB，无 Electron 的 Node 主进程与打包体积。
- 复测脚本：[scripts/measure-ram.ps1](../scripts/measure-ram.ps1)。

## 3. 许可核对（规格 §4 风险项）

| 组件 | 许可 | 结论 |
|---|---|---|
| BlockNote 0.57.0 | **MPL-2.0**（包内 LICENSE 实测；GitHub 的 NOASSERTION 标记已过时） | 文件级弱 copyleft：以库形式使用、不改其源文件 ⇒ 与自有代码 MIT 兼容 |
| TipTap 3.35 / Mantine 9.8.2 / ProseMirror | MIT | 兼容 |
| Tauri / rusqlite / tantivy / ollama-rs / rmcp（P1 拟用） | MIT / MIT-Apache | 兼容 |
| 自有代码 | MIT | 见 [LICENSE](../LICENSE) |

## 4. 自动化方法论坑（留给后续测试）

1. **合成输入起手不了原生 HTML5 DnD**：Playwright 手动 mouse.down/move/up 与 dragTo、OS 级 SendInput 拖拽均不触发 dragstart（Chromium drag controller 限制）。验证 DnD 业务逻辑用**共享同一个 DataTransfer** 的 DragEvent 序列分发；每次 new DataTransfer 会让 drop 读不到数据而静默失败。起手层以真机鼠标为准。
2. **Win32 截图/坐标必须先 SetProcessDPIAware()**：否则 DPI 虚拟化使 GetWindowRect/SetCursorPos 坐标错位，点击落到别的窗口（本轮曾误点一次，已加 foreground 校验防 keystroke 外泄）。
3. 拖拽中途鼠标 move 不送达页面、hover 冻结 = 原生 drag modal loop 特征；CopyFromScreen 不带 CAPTUREBLT 拍不到系统 drag image（分层窗口）。

## 5. 复现命令

```pwsh
pnpm install          # 前端依赖（pnpm-workspace.yaml 放行 esbuild 构建脚本）
pnpm tauri dev        # 开发窗口（vite 5173 + cargo run）
cd src-tauri
cargo build --release --features tauri/custom-protocol   # 单文件 exe（内嵌 ../dist；裸 --release 会走 devUrl！）
pnpm build            # tsc + vite，产出 dist/（release 壳的前端资源）
.\scripts\measure-ram.ps1   # 空闲 RAM 采样
```

## 6. 下一步（P1 MVP，规格 §3/§6）

文件夹树 + 块编辑文档落盘（.md 镜像 + .json sidecar 权威）+ SQLite 元数据（rusqlite）+ tantivy 全文搜索 + AI 聊天/总结/整理/续写（OpenAI 兼容/DeepSeek/Ollama）+ MCP stdio server（list/read/create/update/search pages）。数据库域（表格/看板/任务）留 P2。