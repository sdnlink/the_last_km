# Git 提交说明

- 本仓库的人工提交和自动生成的业务提交说明采用符合中文习惯的表达。标题写清「做了什么」和「改了哪里」，例如「修正 TIG 分页回归测试的模拟逻辑和断言」。
- 按实际改动选词。涉及测试时，说明改的是测试数据、测试准备、模拟逻辑还是断言。涉及测试模拟和断言时，避免用「分页夹具」「夹具修复」这类笼统的直译。
- 产品名、协议名、文件名和代码标识符采用项目中的原名，例如 TIG、Watcher 和 `page_action`。
- 提交正文只补充有助于理解改动的原因、影响和已完成的验证。发布范围和术语应与实际改动一致。

## 用户提示和审核结论

- 中文提示直接说明发生了什么、卡在哪一步、如何继续。路径、角色名和审计编号沿用原名。
- 测试问题按实际情况写成「测试数据」「测试准备」「模拟逻辑」或「断言」。中文任务的角色报告也遵守这项约定。原始日志保留原文，便于排查。

## 项目技能

- 巡检任务、核对停滞和交付时，使用 `skills/paseo-watch/SKILL.md`。
- 排查停止、恢复受阻、只读执行和现场回执时，使用 `auto_monitor/skills/task-recovery/SKILL.md`。执行已有授权范围内的修复并核对恢复后的实际状态。
- 拆分或调整派单时，使用 `auto_monitor/skills/task-decomposition/SKILL.md`。
- 验证页面操作、刷新和浏览器存储时，使用 `auto_monitor/skills/browser-acceptance/SKILL.md`。
- 设计、重构或精简界面时，使用 `auto_monitor/skills/interface-clarity/SKILL.md`，同时核对 UX、DX、AX 和既有行为。
- 审查检查结果或补交回执时，使用 `auto_monitor/skills/review-evidence/SKILL.md`。

按当前任务读取相关技能。新增或修改技能时沿用 `skill-creator` 的编写和验证流程。
