# P3 日历视图 + 文件级同步（Git）· 验证报告

> 2026-11-26 · 结论：**P3 第一批（日历视图 + Git 同步 + 逾期提醒）实测可用**
> 依据规格书 §3 P3（日历视图 / 文件级同步 Git·WebDAV·S3）、§5 数据模型。UI 实测仍走 web + `--bridge` + CDP。

## 1. 日历视图

| 项 | 实现 |
|---|---|
| 数据 | `db_view.type='calendar'`，`config.dateField` 指向日期字段；新库默认三视图 表格/看板/日历 |
| 老库升级 | `ensure_calendar_view` 幂等：有日期字段且没有日历视图的库自动补一个（已实测老「任务」库自动得到第 3 个视图） |
| 前端 | 自绘月视图（不引 FullCalendar，保持轻）：周一开头 6×7 网格、上月/今天/下月导航、日期字段可切换、今天描边 |
| 交互 | **点空白格子 = 在该日期新建一行**；点卡片 = 移除日期（回到「未分组」）；卡片显示标题 + 状态芯片 |
| 提醒（P3 轻量） | 过去的日期且状态未完成 ⇒ 卡片标红（`overdue`） |
| 新建视图 | 视图标签右侧 ＋ 菜单可新建 表格/看板/日历；看板缺单选字段、日历缺日期字段时**明确报错**（`board view needs a select field` / `calendar view needs a date field`） |

**实测证据**：打开「任务」库 → 切「日历」→ 42 格、周标题「一…日」、今天高亮、标题「2026 年 11 月」；点 15 号格子 → `row_list` 出现 `{"5":"2026-11-15"}`；补标题/状态后卡片显示「写用户手册 + 进行中」；11-03 的「旧任务」显示为逾期红标。截图 [p3-calendar.png](assets/p3-calendar.png)。

## 2. 文件级同步（Git）

| 项 | 实现 |
|---|---|
| 方式 | 工作区即 Git 仓库，调用系统 `git`（不引入 libgit2）；同步 `pages/` 与 `.app/index.sqlite` |
| 排除 | 自动写 `.gitignore`：**`.app/search-index/`（派生数据，可重建）** 与 `*.tmp` |
| 身份 | 每次命令注入 `GIT_AUTHOR_*`/`GIT_COMMITTER_*`，不碰用户全局 git 配置 |
| 命令 | `sync_status / init / set_remote / commit / pull / push`（Tauri command + bridge + `Core` 三层同源） |
| 安全语义 | 拉取用 **`pull --ff-only`**：不会自动合并；冲突直接报错停下。空提交报「没有需要提交的变更」。未初始化/未配远程时操作给出明确错误，不静默 |
| 前端 | 设置弹层「同步（Git 文件级）」：分支/变更数/↑ahead↓behind/最近提交；远程 URL 设置；提交/拉取/推送按钮；成功绿条、失败红条（原文展示 git stderr） |

**实测证据**（`scripts/p3-sync-test.cjs`，临时工作区 + 本地 bare 远程，走 bridge 真实 HTTP）：

```
ok - workspace starts un-initialized
ok - commit before init reports an explicit error
ok - init creates main branch + initial commit
ok - .gitignore excludes .app/search-index/
ok - remote set
ok - status shows pending changes: 1
ok - commit clears pending changes
ok - empty commit is reported as such
ok - push leaves nothing ahead
ok - remote received the commit: add 同步笔记
ok - clone contains the synced page        ← 另一台机器 clone 即得数据
ok - pull fast-forwarded the remote change
ok - conflicting pull is refused, not silently merged
ok - local file untouched after refused pull
ALL P3 GIT SYNC TESTS PASSED
```

## 3. 单测

`cargo test` 17 项全绿，新增：
- `db::tests::calendar_view_defaults_and_creation`：默认日历视图存在且 `dateField=截止日期`、`ensure_calendar_view` 幂等、无日期字段建日历视图报错、无单选字段建看板报错。
- 既有：默认 schema / 行补丁语义 / 字段级联 / 搜索 / AI wire / 老库升级 / md 往返。

## 4. 复现

```pwsh
pnpm dev                                          # web 前端
.\src-tauri\target\debug\xin.exe --bridge 8788      # 后端桥
node scripts\p3-sync-test.cjs                     # Git 同步全链路（临时仓库+bare remote）
cd src-tauri; cargo test                          # 17 项
```

## 5. 已知边界

- 同步只做 Git；WebDAV / S3 未做（规格列为 P3 可选项，Git 已能覆盖"文件级同步"诉求；后续可加同构的 remote 适配）。
- 冲突不自动解决：`--ff-only` 失败即停，需要用户自己 `git merge/rebase` 或用命令行处理（界面上给出 git 原文错误）。
- `.app/index.sqlite` 是二进制，同一时刻两端各自写会产生 Git 冲突——目前靠「先拉后提交/推送」流程约束，未做行级合并（本地单用户场景够用）。
- 日历未做拖拽改日期、周视图、提醒通知（只有逾期红标）。
- 溢出日期（上月/下月）格子也可点击新建，属于有意行为。

## 6. 下一步

- P3 余项：WebDAV/S3 远程、多端（同一工作区多机）。
- 或像素级 UI 复刻（P2.5 结构对齐满意度不够时）。
