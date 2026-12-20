# Auto Monitor 开发流水线硬约束

本文件是仓库级 Agent 指令入口。流水线开发和使用 Auto Monitor 执行的代码任务遵循 [项目宪法](docs/constitution.md)、[实现指南](docs/pipeline-implementation-guide.md)和[开发任务工程规范](auto_monitor/engineering_standards.md#流水线硬约束)。涉及流水线职责、消息协议和证据来源时，以硬约束为准。规划、实现、审查和验收均须逐项核对。缺少对应实现或有效证据的项目保留为未满足。

## Git 提交说明

- 本仓库的人工提交和自动生成的业务提交说明采用符合中文习惯的表达。标题写清「做了什么」和「改了哪里」，例如「修正 TIG 分页回归测试的模拟逻辑和断言」。
- 按实际改动选词。涉及测试时，说明改的是测试数据、测试准备、模拟逻辑还是断言。涉及测试模拟和断言时，避免用「分页夹具」「夹具修复」这类笼统的直译。
- 产品名、协议名、文件名和代码标识符采用项目中的原名，例如 TIG、Watcher 和 `page_action`。
- 提交正文只补充有助于理解改动的原因、影响和已完成的验证。发布范围和术语应与实际改动一致。

## 用户提示和审核结论

- 中文提示直接说明发生了什么、卡在哪一步、如何继续。路径、角色名和审计编号沿用原名。
- 测试问题按实际情况写成「测试数据」「测试准备」「模拟逻辑」或「断言」。中文任务的角色报告也遵守这项约定。原始日志保留原文，便于排查。

## 项目技能

- 规划、实施和审查代码任务及工程质量改进时，使用 `auto_monitor/skills/software-engineering/SKILL.md`，将需求、实现、验证、交付和恢复连接到实际证据。
- 巡检任务、核对停滞和交付时，使用 `auto_monitor/skills/paseo-watch/SKILL.md`。
- 排查停止、恢复受阻、只读执行和现场回执时，使用 `auto_monitor/skills/task-recovery/SKILL.md`。执行已有授权范围内的修复并核对恢复后的实际状态。
- 拆分或调整派单时，使用 `auto_monitor/skills/task-decomposition/SKILL.md`。
- 验证页面操作、刷新和浏览器存储时，使用 `auto_monitor/skills/browser-acceptance/SKILL.md`。
- 设计、重构或精简界面时，使用 `auto_monitor/skills/interface-clarity/SKILL.md`，同时核对 UX、DX、AX 和既有行为。
- 原生界面视觉设计参考 [Meta Astryx](https://github.com/meta/astryx) 的主题令牌、可组合控件和无障碍实践；沿用本项目 HTML/CSS/JS 结构，不为视觉参考单独引入 React 或 StyleX。
- 审查检查结果或补交回执时，使用 `auto_monitor/skills/review-evidence/SKILL.md`。
- 探索系统性能上限并制定可验证的优化方案时，使用 `auto_monitor/skills/performance-analysis/SKILL.md`。

按当前任务读取相关技能。新增或修改技能时沿用 `skill-creator` 的编写和验证流程。

## 软件工程规范

本仓库的代码改动及 Auto Monitor 的代码任务采用 [开发任务工程规范](auto_monitor/engineering_standards.md)。规划、实施与验收按实际改动核对可重入、复用、性能、可维护性、接口文档和实际测试证据。新增和修改的可执行行按 100% 覆盖要求核验，回执须注明实际测量范围。

## 原生桌面迁移约束

- 桌面程序的构建、运行和验收不使用 Docker，必须交付当前系统可直接运行的原生可执行程序，并实际核对 glibc 与图形运行库兼容性。不替换宿主机系统 glibc。
- 发行程序运行时不依赖 Python、Conda 或项目构建目录；构建工具与应用私有运行库分别管理。保留 Python 兼容入口，直到旧版全部业务能力完成对照验收。
- 按旧版实际操作补齐后端、HTTP/IPC、页面、持久化和失败恢复。窗口能打开、命令退出成功或界面改版不能作为全量功能迁移完成的依据。
