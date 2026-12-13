# 质量要求与资源预算

原生与 Python 兼容入口的代码任务共用 [开发任务工程规范](auto_monitor/engineering_standards.md)。规划将与改动相关的要求列入验收，Worker 保存实际测试、性能及覆盖证据，Reviewer 独立核对交付。

quality_policy 保存任务批准的需求、验收资产和资源限制。需求及验收要求交给 Reviewer；Worker 实施并返回原始结果；Watcher 校验协议和累计预算，依 Reviewer 接收结论发布。

已有测试断言应保留。测试准备、模拟逻辑或断言确有缺陷时，Reviewer 指定修复范围，Worker 修改并验证。Watcher 不改测试，不以启发式检查代替业务审核。

max_tokens 和 max_cost_usd 使用提供方真实报告的用量；提供方缺少必要计量时保留真实原因。max_runtime、max_agent_calls、运行目录与会话存储上限跨恢复累计，不能通过重开角色或恢复任务清零。

运行空间不足时，仅清理当前角色已停止使用的可再生成增量缓存，保留已声明证据和依赖对象。空间可用后沿原检查点恢复。人工停止、暂停和权限拒绝不能被预算或自动恢复机制绕过。

历史质量状态保留供审查和迁移，不再启动旧 Watcher 业务门禁。详见 [验收指南](ACCEPTANCE_GUIDE.md)。
