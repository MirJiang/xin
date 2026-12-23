# Xin Office 富内容预览验证报告

> 日期：2026-12-23  
> 状态：代码、自动化测试、真实文档桥接解析、浏览器 DOM/截图验证、生产构建与 release exe 构建均完成。未替换用户已安装/正在运行的 Xin。

## 1. 本次目标

把原有“只提取文字”的 Office 近似预览升级为富内容只读预览：

- Word：超链接、嵌入图片、表格、横向/纵向合并单元格、常用文字格式、列表、书签、页眉页脚、脚注/尾注。
- Excel：多工作表、共享字符串/富文本、公式缓存结果、日期/百分比/货币等常用格式、超链接、批注、合并单元格、行列尺寸/隐藏、嵌入图片。
- PowerPoint：每页独立预览、形状大致位置、递归组合变换、文字格式、超链接、图片/背景/裁剪、原生表格、演讲者备注。
- 文档内容不执行脚本、不加载远程图片；危险链接协议降级为普通文字。

## 2. 实现结构

| 文件 | 职责 |
| --- | --- |
| `src-tauri/src/office.rs` | 统一预览模型、ZIP 包读取、图片 data URI、链接白名单、关系路径解析、入口与共享测试 |
| `src-tauri/src/office/xml.rs` | 宽容的 OOXML XML 树；正确处理 `Event::GeneralRef`，不解析 DTD/外部实体 |
| `src-tauri/src/office/docx.rs` | Word 正文、格式、列表、书签、链接、图片、表格/合并、页眉页脚、脚注尾注 |
| `src-tauri/src/office/xlsx.rs` | Excel 工作表关系映射、富文本、格式、公式缓存、链接、批注、合并、图片 |
| `src-tauri/src/office/pptx.rs` | PowerPoint 页面顺序、比例、形状定位、组合变换、文字、图片、表格、备注 |
| `src/components/OfficePreviewView.tsx` | 工作表/幻灯片页签、富 HTML 渲染、前端二次净化、Ctrl+点击外链 |
| `src/components/FilePane.tsx` | 用统一富预览组件替换原文字/表格分支 |
| `src/app.css` | Word 页面、Excel 表格/图片、PPT 页面与备注等预览样式 |

接口返回结构由旧的 `blocks/slides/rows` 改为：

- `kind`：`docx | xlsx | pptx`
- `html`：Word 正文 HTML
- `sheets`：Excel 工作表或 PowerPoint 每页的 `{ name, html }`
- `truncated`：是否触发大小/数量上限
- `warnings`：图表、嵌入对象、媒体等无法完整显示时的明确提示

## 3. 真实文档验证

样本由 `python-docx`、`openpyxl`、`python-pptx`、Pillow 生成，Excel 公式经 LibreOffice 重算后带入缓存值。通过 `xin.exe --bridge 8788` + Vite + ego-browser 实际打开，不是只检查 JSON。

### Word（rich.docx）

DOM 断言结果：

- 标题 `h1=1`；粗体/斜体/删除线各 1 处。
- 图片 1 张，`naturalWidth=480`，实际解码成功。
- 外链 `https://example.com/xin`；模拟 Ctrl+点击后 `openExternal` 收到同一 URL。
- 表格 1 个，合并表头 `colspan=3`；表格几何宽度与三列一致。
- 正文顺序、制表符、`&` 转义均正确。
- 纵向合并、危险 `javascript:` 链接由 Rust 单测覆盖。

### Excel（rich.xlsx）

DOM 断言结果：

- 工作表页签：`销售明细`、`第二张表`；第二张表内容为 `第二张表内容 / 42.5`。
- 图片 1 张，`naturalWidth=480`，实际解码成功。
- 外链 `https://example.com/product`。
- 合并区域：`A1:D1` 为 1×4，`A9:C9` 为 1×3。
- 公式 `B4*C4` 的 title 正确，缓存结果展示 `¥200.00`。
- `85%`、`2026-12-23`、`¥100.00` 格式正确。
- 行高、列宽、填充、边框、对齐与隐藏由单测覆盖。

### PowerPoint（rich.pptx）

DOM 断言结果：

- 页签：`第 1 页`、`第 2 页`；第二页显示 `第二页`。
- 图片 1 张，`naturalWidth=480`，实际解码成功。
- 外链 `https://example.com/ppt`。
- 原生表格 1 个，绝对定位形状 5 个。
- 演讲者备注 `details=1`，默认折叠，可展开。
- 背景图、裁剪、组合变换、表格合并由 Rust 单测覆盖。

三份文档均 `warnings=0`，浏览器无脚本错误，截图已人工核对。

## 4. 自动化与构建

- `cargo test --lib office::`：**22 passed / 0 failed**。
- `cargo test --lib`：**142 passed / 0 failed / 1 ignored**（忽略的是既有 10k 页面基准测试）。
- `pnpm build`：TypeScript 与 Vite 生产构建通过。
- `cargo build --release --bin xin --features tauri/custom-protocol`：通过，产物为 `src-tauri/target/release/xin.exe`。
- `git diff --check`：通过。

## 5. 明确边界

这是本地、离线、只读的富内容预览，不是 Office 排版引擎：

- 不保证分页、字体度量、复杂主题继承、旋转/翻转、动画/切换、阴影/3D 与 Office 完全一致。
- 图表、SmartArt、OLE/嵌入对象、透视图、宏、视频/音频不渲染，会在预览中明确提示；公式不重算，优先显示文件内缓存结果。
- Excel 图片显示在表格下方画廊，不做单元格绝对覆盖；复杂条件格式、主题 tint、分数/会计格式为近似或不支持。
- 旧版 `.doc/.xls/.ppt` 仍提示用系统程序打开。
- 为保护界面，Excel 最多 20 表/500 行/60 列，PowerPoint 最多 60 页/单页 500 形状；超限会标记截断。
- 已安装的桌面版不会自动更新；需使用新构建的 exe 或后续发布安装包。

## 6. 复用注意

- 新增 OOXML 内容时优先扩展 `office/` 下对应格式模块，不要把原始 XML 或未转义文本直接拼进 HTML。
- 所有外链必须经过 `safe_href`；所有图片必须经过 `Package::image`。
- `quick-xml` 0.42 会把实体引用拆成 `Event::GeneralRef`，修改 XML 解析器时务必保留该分支及实体回归测试。
- 前端 `sanitizeOfficeHtml` 是第二道防线，不能因为 Rust 已转义而移除。

## 7. 2026-12-23 验证事故与防护

本轮浏览器验证最初直接启动 `xin.exe --bridge`，随后调用 `workspace_open` 指向临时工作区。该 API 会保存真实 `%APPDATA%\xin\config.json`，验证结束又清理了临时目录，导致 v0.2.10 更新后打开空工作区。**更新本身只替换 exe，没有删除数据**；原工作区 `C:\Users\m1563\Documents\XinWorkspace` 及数据库（1 页面、25 会话、42 消息）完整保留，配置已备份并恢复，Xin 已重开。

后续 `--bridge` 在未设置 `XIN_DATA_DIR` 时自动使用 `%TEMP%\xin-bridge-<pid>` 隔离配置；只有显式设置 `XIN_DATA_DIR=%APPDATA%\xin` 才允许访问真实配置。所有浏览器验证必须先设置隔离数据目录，禁止对真实配置调用 `workspace_open`。
