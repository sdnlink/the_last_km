# 原分支删除后的任务恢复

当任务保存的 `source_branch`（例如 `master`）已不存在，但原仓库已切到 `main`，读取任务时核对该仓库最后一项已接收交付。只有 `main` 包含该交付提交，才将读取结果中的活动分支和仓库登记统一解析为 `main`。恢复运行沿原检查点收尾，保存新的分支登记，不重跑已捕获的角色结果。

原分支仍存在、没有已接收交付、`main` 不包含最后交付、原目录在其他分支，或有未完成的 `source-publication.json` 时，不推断替代分支。原始报告和审计记录保留。读取本身不改写 workflow.json，也不移动 Git 引用。

现场 task-3 记录 `master`，原仓库实际仅有 `main`，其中包含已接收提交 `0504950172585201f467c52001023b078d678e85`；检查点为 `done`，此前模型调用 27 次。恢复结果及测试证据见 `docs/evidence/removed-source-branch-recovery/`。

现场旧桌面进程仍使用旧逻辑，首次 continue 请求重现原错误。确认任务 Failed、无活动角色、原检查点 done、原分支已删除且 main 包含 T-1/T-2 交付后，将 workflow.json 备份为 `workflow.before-main-branch-recovery.json`，原子替换文件，仅改 `source_branch` 和 `repository_workspaces.main.source_branch` 为 main。随后通过既有 CLI continue 请求恢复。现场随后处理应用中排队的“分析 docs/design.md 并根据文档开发”要求，进入 plan 并启动第 28 次调用；原交付未改写。不将后续规划描述为原派单重跑或任务已全部完成。

定向分支恢复和四项发布恢复回归通过；本次新增或修改生产源码 LLVM 实测 31/31 行命中，排除测试代码，不宣称分支全覆盖。Core Clippy `-D warnings`、版本一致性和原生构建通过。首次额外窗口键盘验收未生成测试任务，因此保留原始失败，不将窗口打开视为验收通过。

窗口键盘检查两次均未生成测试任务，保留为未通过，不作为本次通过证据。现场后续规划进入第 29 次调用时出现另一条 `report-format: spec 无效：invalid type: map, expected a sequence`，仍在原任务规划的格式修正流程；该错误与已删除 master 引用无关。本次不改写模型原始报告或新增产品需求。
