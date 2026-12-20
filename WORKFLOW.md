# Auto Monitor 流水线

代码开发和流水线改造均按 [项目宪法](docs/constitution.md)、[硬约束](auto_monitor/engineering_standards.md#流水线硬约束)及 [实现指南](docs/pipeline-implementation-guide.md)验收。下文记录现有执行入口的行为，严格流程的剩余差距见 [传送带复核](docs/conveyor-enforcement-audit.md#按流水线实现指南复核-s1s6)。

现有任务使用 protocol 执行引擎。完整协议与流程图见 [角色职责流水线](docs/protocol-pipeline.md)。新加的 S1–S6 消息入口可单独试跑阶段路由、派单等待和日志恢复，通过原生 `conveyor` 命令提交角色及工具消息。 [S1–S6 消息投递](docs/cli-reference.md#s1s6-消息投递)

1. Reviewer 从原始需求、追加指令和已接收成果中规划剩余派单。
2. 独立 Reviewer 会话复核复杂计划的需求覆盖，具体遗漏返回规划 Reviewer。
3. Watcher 校验字段、编号、依赖引用和版本，转交当前派单。
4. Worker 实现、运行全部检查、准备依赖和采集浏览器或性能证据。
5. Reviewer 只读审查候选和实际结果，返回 accept 或带具体 requests 的 revise。
6. Watcher 转交修复要求，或按接收结论完成本地 Git 发布与成果登记。
7. 完成当前需求后处理队首追加需求；异常交由可选 Referee 决定恢复路径。

Watcher 不运行验收 shell、不修改测试、不判断断言或业务是否完成、不创建独立现场执行任务。Guardian 仅负责进程存活及原检查点恢复。

验证派单保持源码只读，本轮 execution_root 用于脚本、构建、临时数据库、浏览器配置和原始输出。原始失败必须保留，Reviewer 决定其验收含义。

当前计划省略的待办会保留；确需替换时 Reviewer 使用 retired_task_ids。恢复不重置累计预算，不重复已捕获的角色执行，不清空已接收成果。暂停、停止、锁和权限仍由运行控制执行。

旧流水线代码、手填现场回执门禁、周期审核及补审授权接口已经移除。历史记录继续可读，有独立 Reviewer 的旧任务恢复时迁移到当前协议。
