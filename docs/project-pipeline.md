# 项目严格流水线

代码任务的[文档、框架、伪代码和函数契约阶段](mandatory-development-sequence.md)在原生与 Python 入口均为强制要求，不依赖下面的项目策略开关。项目策略仍用于绑定项目必验检查、冻结测试、覆盖率和人工方案确认；不能用未配置策略为由跳过准备阶段。

在项目根目录保存 `.auto-monitor-pipeline.json`，为该项目启用严格流水线。已有 Git 仓库应将配置随基线提交。普通目录沿用应用私有快照。新任务创建时记录策略内容，方案确认同时绑定这份策略。桌面、Web、CLI 和历史任务续接共用同一入口。

以下示例使用项目已有的本地构建和验收入口：

```json
{
  "version": 1,
  "required_checks": ["check:1", "check:2"],
  "protected_paths": ["tests/frozen", "ci/test-runner.sh"],
  "test_reports": {"check:1": {"minimum_executed": 20, "maximum_skipped": 0}},
  "coverage": {
    "check_id": "check:3",
    "source_paths": ["src"],
    "exempt_paths": ["tests", "docs", "README.md", "Cargo.toml", "Cargo.lock"]
  }
}
```

- `required_checks` 引用任务配置中登记的检查编号。当前模块在自己的合入候选上执行与其相关的检查，全部必验检查在需求级验收及其最终合入候选上执行。项目可把接口文档、可重入回归或性能基线检查登记为必验命令。
- `test_reports` 可要求必验命令按实际测试运行结果写出 `{"passed":20,"failed":0,"skipped":0}`，路径取环境变量 `AUTO_MONITOR_TEST_REPORT`。每次调用使用新路径。缺少统计、失败数量非零、通过数量不足或跳过超上限都会阻断该检查，即使命令退出码为 0。项目需把已有测试运行器的统计转为此格式。
- `protected_paths` 是可选的文件和目录清单，用于保护冻结测试、运行器等项目资产。策略文件自动保护。路径相对于项目根目录，支持目录前缀。
- 代码任务须选择新功能、Bug 修复或重构，并为 `coverage.check_id` 配置受控 LLVM 采集器。控制器对 `source_paths` 内新增和修改的可执行行要求 100% 命中。改动路径须归入 `source_paths` 或 `exempt_paths`，两组范围不能重叠。覆盖证据绑定实际受检版本，合入候选变化时重新采集。工具配置见 [受控覆盖率](structured-pipeline-fixes.md#受控覆盖率配置)。
- 文档任务允许修改 Markdown、MDX、reStructuredText、AsciiDoc 和普通文本，项目声明的生产源码仍归代码任务。界面设计沿用 `design/` 的范围和内置图纸验收。当前受控入口支持代码、文档和界面设计。

每条验收项须登记实际检查。Reviewer 接收时，在 `acceptance_evidence` 为本派单的每条需求填写 `ref_requirement` 和一个已通过的 `check_id`。控制器核对需求引用、结果、候选树及冻结版本。逐条引用保存在交付记录。界面设计中按策略由内置检查接收的中间派单使用程序回执。

## 操作与恢复

- 严格项目自动启用方案确认。多仓任务中各参与仓库都须登记策略。以受控项目为工作目录的普通命令入口拒绝启动，请把该命令作为受控任务的客观检查执行。
- 运行期间修改原项目的策略会拦住后续执行和发布，旧候选、报告和用量保留。恢复原策略可继续原检查点。改用新策略时创建受控续接任务。
- 原生进度响应的 `workflow.project_pipeline` 返回任务绑定的策略，`workflow.intervention` 在等待时包含阶段、责任方、原因和操作标识。任务执行看板区分方案确认、模块签收、预算、外部等待和仲裁。
- 同仓候选发布使用 Git 引用锁。发布已占用时保留审核并登记等待，锁释放后继续；原分支已推进时按新基线准备并审查合入候选。
- 规则约束 Auto Monitor 的受控入口。项目外部的 Git 提交、命令和远程部署由组织的仓库与发布权限管理。

## 同仓库发布队列

审核通过后，同一 Git common directory 的发布按入队顺序执行。队列保存在 Git 元数据目录的 `auto-monitor-publication-queue.json`，独立锁 `auto-monitor-publication-queue.lock` 串行登记；实际检出和引用更新仍使用既有发布锁及 Git 引用事务。不同 worktree 共享队列，重复登记保留原位置并更新候选。

任务等待时保存原 Reviewer 报告及阶段，重启后继续发布，不重复调用模型。原分支推进时释放旧候选的队列位置，重新准备并复验合入候选。已经进入目标分支的候选、已删除的执行目录、明确暂停或停止的排队任务会在下一次队列检查时清理。存在未完成检出事务时，先恢复该事务再释放位置，避免覆盖现场。离线但未停止的队首保留位置；需要让后续任务推进时，显式暂停或停止队首。损坏的队列保持原文件并拒绝发布，不能静默清空。队列最多容纳 256 项。

只读查看：`auto-monitor-cli tasks publication-queue --data-dir /absolute/data --task task-2`，或 `POST /api/tasks/task-2/publication-queue`，正文 `{}`。响应 `position` 从 1 开始，未登记时为 `null`；`entries` 保留执行目录、分支和候选。查看不清理队列、不触发发布。

## 工程要求与交付扩展

代码任务的规划、实现与审查自动带入内置 [高质量软件工程技能](../auto_monitor/skills/software-engineering/SKILL.md)。该技能和既有工程规范一起嵌入原生程序，Python 兼容入口读取同一份技能。角色修正报告格式时不增加业务工作。

已验收原生产物可以进入 [本地部署审批](local-deployment-approval.md)。原始任务的报告和候选可以使用 [历史任务评测](history-evaluation.md) 离线复核。两者都保留当前授权和已有候选，不重新运行历史命令。

本次实际检查和未满足的覆盖率要求见 [补充验收记录](project-pipeline-verification.md)。
