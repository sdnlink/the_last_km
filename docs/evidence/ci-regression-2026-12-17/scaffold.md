# 框架核对

沿用 tests/support.py 的 ScriptedProvider、tests/test_protocol_pipeline.py 的 ProtocolProvider；沿用 Rust agent_workflow.rs 的 setup/contract/role_child；沿用 web/tests/native-model.cjs 的 contract/agent 和 tools/verify-native-upgrade.mjs 的 command/evidence。已有函数保留，不新建应用层绕行入口。

待核对接口：ScriptedProvider._command 接受提示和只读边界并消费一个模拟回合；contract 返回派单；agent/role_child 根据真实上下文回报；升级命令通过 CLI 操作原任务。测试独立隔离层只在 unittest 范围生效。新测试准备工具须显式区分原生完整阶段与旧版基线模拟，不能伪造阶段接受。

会话审查：上述符号在真实源码中存在；改动仅从既有测试入口接入。
