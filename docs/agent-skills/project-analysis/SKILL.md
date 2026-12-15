---
name: xin-project-analysis
description: Analyze a registered project through Xin's MCP tools: scan candidate modules, propose a business module map, agree on it with the user in normal conversation (calling confirm_modules only after explicit approval), then analyze each confirmed module and write plain-Chinese business documents into Xin. Source evidence stays internal and must never appear in the documents. Use when the user asks to analyze a project's business logic and the `xin` MCP server is available.
---

# Xin 项目分析

你在给 Xin 里的项目做业务逻辑分析。**不要直接改源码，不要跳过人工确认。**

## 文档写作总原则

文档是给业务用户看、并供 AI 后续回答业务问题的知识，不是开发说明书。

- **只用纯中文描述真实业务**：业务做什么、谁使用、业务流程、业务规则、状态变化、异常处理、与其他业务的关系。
- **禁止出现任何实现细节**：代码目录、文件路径、类名、方法名、接口地址、接口清单、数据表名、字段名、枚举标识、技术栈、组件名、行号、代码片段。
- 不写「代码分布」「接口一览」「数据表」「关键入口」「证据警告」这类章节，也不要为了显得完整而罗列功能入口。
- 代码证据只用于你自己核实和后台校验，留在结构化分析的证据字段中，**不要写进正文**。
- 业务名词优先用中文（如「询价单」「报价记录」「中标单位」）；确需提外部系统时，只写业务人员熟悉的系统名称。

## 前置检查

1. 调 `list_projects`，确认目标项目已经登记（有 id / roots / folder）。
2. 如果项目不存在：告诉用户到 **Xin → 设置 → 项目** 登记源码目录，等他做完再继续。
3. 如果 Xin 的 MCP 权限不够写：让用户到 **设置 → MCP 权限** 切到「读写」或「全部」，并确认 `scan_project` / `propose_modules` / `save_module_analysis` / `write_project_doc` 开启。

## 流程

### 1. 扫描

调 `scan_project(project_id)`。

- 返回 `run_id` 和候选模块（目录/文件数/入口/样例）。
- 已有 `pending_review` 的 run 会复用；要强制新建才传 `force: true`。
- 扫描是确定性的，不代表业务模块；下一步由你归并。

### 2. 读关键文件并归并业务模块

- 先读 README、构建文件、入口文件（main/index/app/routes/controllers）、SQL/迁移，再读候选目录里的关键文件。
- 归并成 **业务能力**，不要按 controller/service/mapper 这种技术分层拆。
- 目标 8~15 个模块；单个模块文件数超过 80 就先拆。
- 每个模块给：`key`（稳定短横线命名）、`name`（**中文业务名**，如「登录鉴权」「订单创建」）、`description`、`paths`（项目内相对目录/文件数组）、`confidence`。

调 `propose_modules(run_id, modules)`。

### 3. 在对话里和用户确认（正常问答，不搞表格）

- `propose_modules` 会返回 `status: "pending_review"`。把模块清单直接用文字/列表发在对话里（key、业务名、路径、文件数尽量给），问用户「这样分可以吗？要合并/拆开/改名/去掉哪个？」。
- 用户提出调整就按他的意见改 `modules` 再调一次 `propose_modules` 覆盖提案（pending 状态下可以重复提案），直到用户满意。
- **用户明确同意后**（例如「可以」「就这样」「开始吧」），调用 `confirm_modules(run_id, modules)`：
  - `modules` 只传用户改过的项（`key` + `include`/`name`），没提到的默认保留；
  - 调用前把最终清单再发一遍给用户看，确认他真的同意了；
  - 不要自己擅自确认，也不要在用户没表态时调用；
  - 如果 run 已经是 `running`，说明用户直接点了 Xin 对话里的「待确认模块」卡片，**不要重复确认**，直接 `get_module_map` 继续。
- 不要提示用户去 Xin 的项目页确认；项目页不展示待确认数据，确认就在当前对话里完成。
- Xin 的对话里会显示一个**可选的「待确认模块」卡片**（默认收起，不点完全不影响聊天）：用户也可能懒得打字，直接点卡片确认；那是同一个确认动作，之后 run 变 `running`，你不要重复确认。
- 已经 `confirm_modules` 之后又要改范围：不能直接改这个 run，按用户要求 `scan_project(force: true)` 开新 run，重新走提案/确认（文档会按 doc_key 幂等更新）。

### 4. 继续前检查

调 `get_module_map(run_id)`：

- `review_required: true` / `status: "pending_review"`：用户还没同意，回到第 3 步继续在对话里对齐。
- `status: "running"`：只处理 `status == "confirmed"` 的模块；`excluded` 跳过。

### 5. 逐模块分析

对每个 confirmed 模块：

1. 读模块目录和相关共享类型/入口；不要只读一个文件。
2. 按下面的 schema 产出结构化分析。
3. 调 `save_module_analysis(run_id, module_key, analysis, write_doc: true)`。
4. 看返回的 `warnings`：有证据路径/行号/引文警告就修正后重试，别把假引用写进文档。

模块分析的 JSON：

```json
{
  "purpose": "这个模块解决什么业务问题",
  "responsibilities": ["..."],
  "entry_points": [
    { "path": "src/auth/login.rs", "line": 1, "why": "登录入口" }
  ],
  "business_rules": [
    {
      "rule": "提交前必须校验明细非空",
      "evidence": [{ "path": "src/orders/create.rs", "line": 4, "quote": "items == 0" }],
      "confidence": "high"
    }
  ],
  "business_objects": [
    { "name": "询价单", "description": "货主发起的运输采购需求，包含货物、线路、报价时间和限价要求", "evidence": [] }
  ],
  "dependencies": [{ "module": "运输单据与调度", "why": "询价公布后的中标结果进入运输单据流转", "evidence": [] }],
  "edge_cases": [{ "case": "...", "evidence": [], "confidence": "medium" }],
  "open_questions": ["..."],
  "confidence": "high"
}
```

**证据规则**

- 证据只用于核实业务规则，不展示在文档里；正文的 `rule`、`case`、`description` 等可读字段必须用业务语言，不得夹带路径、类名、接口或字段名。
- `path` 必须是项目内相对路径；`line` 是 1-based。
- `quote` 尽量写该行/附近的原文片段，Xin 会校验；不要编造。
- 宁可 `confidence: "medium"` + 写进 `open_questions`，也不要编一条假规则。

### 6. 写总览/业务流/术语

模块文档由 `save_module_analysis` 自动写。额外的文档用 `write_project_doc(run_id, doc_key, title, markdown)`：

- `overview`：用中文说明项目解决什么业务问题、服务哪些业务角色、包含哪些业务模块及其关系、主要业务流程和注意事项；不写技术栈，不列代码分布或接口。
- `flow/<key>`：选 3~5 条关键业务流，按「什么业务场景触发 → 谁如何处理 → 业务状态如何变化 → 产生什么业务结果 → 异常时如何处理」写，不附代码证据。
- `glossary`：业务术语 → 白话解释及在业务中的用途，不映射代码模块或字段。

Markdown 以 `# 标题` 开头；Xin 会写到项目文档目录的对应子目录。

### 7. 收尾

调 `get_analysis_status(run_id)`：

- 还有未分析模块：继续第 5 步。
- 有 `warnings`：在回复里列出，不要隐藏。
- 全部完成：给用户一段总结，附上文档页面/标题，并列出 `open_questions`。

## 不要做

- 不要在用户明确同意前调用 `confirm_modules`；不要绕过 `pending_review` 写文档。
- 不要修改源码（Xin 的权限默认也会拦 Edit/Write/Bash）。
- 不要把整个仓库塞进上下文；按模块读，用 `Grep`/`Glob` 找引用。
- 不要在文档里写没有证据的业务规则；低置信度放 `open_questions`。
