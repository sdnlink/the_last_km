# 第六轮：角色输出契约与普通 Worker 等待

> 历史命令涉及的 `measure-python.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

基于 `376b6b0`，本轮修改四个 Python 生产文件及相应测试、文档。预存的 Rust 修改保持原样。使用受控角色子进程、临时 Git 仓库及本地 worktree，不调用真实模型、不发布程序、不恢复已停止的用户任务、不推送远程。

冻结验收：

- AC1：所有阶段与允许动作的字段权限在实际 JSON 接收器执行；不能仅依赖模型遵守 Schema。Worker submit 不可夹带派单，Reviewer accept 不可夹带新派单，非审核角色不可关闭审计问题。
- AC2：Schema 与接收器共用角色字段权限。保留 v1 必填字段和合法空数组；拒绝非空越权字段，不将输出静默降级为有效报告。
- AC3：合并的新报告和已保存验收报告都核对模块和审计编号；未知编号、重复模块不能更新目标 ref。合法修正沿原提交恢复，不重复 Worker 操作。
- AC4：普通 Worker wait 不进入验收，按既有 Referee 配置裁决或等待；共用验收入口在任何发布副作用前拒绝 wait、replan 和未提交报告。
- AC5：预算、累计时长、报告格式修正、正常交付、精确合并、子任务演进和跨轮证据复用保持原行为。

`test_pipeline_protocol_contract.py` 对五个阶段的 15 种允许动作与六个字段进行 90 组权限核对，另覆盖已知/未知模块与审计编号、重复模块及严格 Schema 的 required 字段。首次原始结果见 `contract.initial.log`：多组非法能力被旧接收器放过；新编号参数当时尚未实现，也保留原 TypeError，没有将这些错误描述成模型或环境问题。

`worker-wait.initial.log` 实测普通 Worker wait 后，模拟 Reviewer accept 可使整份任务 done。该日志中的三组 StopIteration 来自直接调用共用验收入口时缺少 Reviewer 记录：旧入口先寻找 Reviewer 而没有验证 Worker 已提交；新入口先拒绝非 submit，不再走到发布。真实路由测试另明确断言不调用验收 Reviewer、没有接收派单。

三个既有等待回归移除了已经不应发生的 Reviewer 等待回应；Referee 时长测试的调用上限由 4/6 调整为 3/5，匹配去掉一次错误的 Reviewer 调用。累计预算、Referee 时长不变、恢复后实际交付的断言保留，没有删减业务检查。

最终定向 trace 采集共 13 项测试通过，四个生产文件的本轮增改可执行行实测 **36/36** 命中：pipeline_protocol.py 23/23、protocol_pipeline.py 8/8、main_merge_flow.py 4/4、protocol_execution.py 1/1。采集包含模块导入，因此新模块级能力表也进入实测分母。源码摘要前后一致；没有以测试文件、生成物或旧采集填充命中率。详情见 python-inputs.json、python-source.patch、python-coverage.json、coverage.log。

复现：`python3.12 docs/evidence/conveyor-contract-2026-12-16/measure-python.py`。脚本在 trace 内加载测试模块，使用 dis 的实际可执行行与本轮差异相交，不声明全仓覆盖率。

严格入口、统一 submit_result、全部后端工具和凭据隔离、写路径 allowlist、封闭状态表与 Python 控制器独立检查继续列为未完成项。本轮只补齐已证明的字段/编号拒收和 wait 状态漏洞。

最终九个模块的回归共 **148 项通过，0 失败、0 跳过**，包含公开 Supervisor 的真实子进程交付、预算恢复、精确合并和子任务演进。命令与测试源码摘要见 test-inputs.json，原始输出见 regression.log。13 项 trace 测试是这 148 项的子集，不能相加成 161 项。Rust 本轮未修改、未重新构建或测量。
