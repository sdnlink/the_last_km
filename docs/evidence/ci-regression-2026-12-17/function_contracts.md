# 函数契约核对

- Rust setup()：构造隔离 Git 仓库及角色配置，默认交付纯文本 app.txt；明确 documentation，涉及真实代码阶段的用例另设 code，不改变生产默认值。
- FixtureProvider.start_command()：根据真实结构化输入返回单一绑定报告，Worker 可写、Reviewer 只读；selftest 的交付为 fixture.txt 文本，明确 documentation。
- native-model contract()/agent()：根据控制器的阶段合同生成准备、实现和验证派单；实际写阶段产物、源码骨架及契约，审查从真实磁盘读取；旧基线无合同保留旧路径。
- 升级 command()：只使用公开 tasks 接口，原候选和证据不可变；失败返回命令、退出码及日志，不清零预算。

会话审查：本轮按实际代码目标逐步收紧修改范围，新增工具函数契约在实现前同步核对；不将此记录作为运行时 Reviewer 批准。
