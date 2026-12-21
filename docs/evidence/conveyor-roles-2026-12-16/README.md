# 第三轮角色约束与受阻恢复验证

> 历史命令涉及的 `measure-python.py`、`measure-rust.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

本轮以第二轮结束后的工作区为基线，保留已有未提交修改。Rust 改动涉及 `protocol.rs`、`recovery.rs`、`supervisor.rs`、`agent_workflow.rs`、`agent_turn.rs`；Python 改动涉及 `protocol_pipeline.py`、`processes.py`，共享 `role_handoff.json` 同步说明路由。只运行受控测试角色和临时项目，没有调用真实模型、发布应用或恢复用户运行中的任务。

| 检查 | 结果 | 原始记录 |
| --- | --- | --- |
| Rust 单元测试 | 110 通过，1 个子进程入口未直接运行 | unit.log |
| 输出协议字段权限 | 10 通过 | protocol.log |
| Worker / Reviewer 路由 | 3 通过，1 个子进程入口未直接运行 | routing.log |
| Referee 路由、来源绑定和等待恢复 | 10 通过 | referee.log |
| 计划覆盖检查 | 5 通过 | planning.log |
| 暂停与返工交接 | 各 1 通过，交接的子进程入口未直接运行 | pause.log、requests.log |
| 结构化流水线 | 19 通过，3 个入口未直接运行 | structured.log |
| 设计里程碑 | 2 通过，1 个子进程入口未直接运行 | design.log |
| 完整原生角色回归 | 145 通过，5 个子进程入口未直接运行，1 个文件限制测试另跑 | workflow.log |
| 文件大小限制，未插桩最终构建 | 1 通过 | file-limit.log |
| Python 协议流水线与进程清理 | 73 通过，无跳过 | python.log |

Rust 合计 **307 通过，0 失败**；Python 合计 **73 通过，0 失败**。Rust 未直接运行的入口中包含两个需要 LLVM 13 的专项采集测试；其余为父测试派生的子进程入口，不冒充全部都直接执行。

本轮冻结验收：

- AC1：Worker replan 必须先交 Referee。没有 Referee 时停止，不再调用 Planner 或 Worker；重新启动保持等待。Rust 和 Python 都验证实际角色调用顺序。
- AC2：受阻请求的任务、候选和输入版本与当前一致时，恢复器不得把旧实现当成新实现交给 Reviewer；等待后仍保留来源约束。过期来源不影响新的合法恢复。
- AC3：保存的 retry_worker、replan 裁决各只消费一次额度，wait 不消费；再次启动不重复记账，不重复调用角色。
- AC4：非空输出字段须属于当前阶段和动作。跨角色放入派单、审核关闭、实施 claims、裁决、变更和复验请求均拒收；合法阶段保留原始内容，后续业务校验仍执行。
- AC5：合法实施、独立复验、验收、人工设计签收、合入与暂停恢复保持既有约束；已保存的 Referee 结果不因当前配置移除角色而重复请求模型。
- AC6：进程组清空后才能接受输出；短暂退出包装进程可自然清空，持续后台进程仍被终止并拒收。

最初的结构化测试把停滞任务的总调用数固定为 7，这依赖一次裁决被算成两次而提前停止。纠正计数后，现场实际为 3 次实施、1 次有效裁决、重复恢复报告最多两次修正，总调用 10 次。更新调用数断言并补充这些具体计数、无接收成果和再次启动不新增调用的断言。`structured.initial.log` 和 `structured-diagnostic.log` 保留原始失败，没有删减有效断言。

Python 初始进程清理失败及 PID 现场保存在 `python*.initial.log`。基线单项对照曾通过，候选多次捕获到组内短暂退出的隔离包装进程，因此按观察到的回收竞态修正共用进程清理路径，没有将它解释为输出路由的必然结果。进程测试不再固定 `/proc` 扫描次数，仍明确断言 SIGTERM 行为，并增加真实后台子进程清理；最终全部通过。

Rust 本轮增改生产行覆盖为 **61 / 61**；Python 为 **14 / 14**。仅计相对本轮开始时保存源码的差异，不重复计前两轮或测试文件。Rust 采用 LLVM 插桩的协调器测试主进程数据；Python 未安装 coverage 包，使用标准库 trace 记录真实执行次数，以 dis 递归计算可执行行，未命中行也保留在分母。源码和固定二进制摘要均核对，详见 `measurement-inputs.json`、`diff-coverage.json`、`python-inputs.json` 和 `python-coverage.json`。

Rust 构建使用 `RUSTFLAGS='-C instrument-coverage'`，`CARGO_TARGET_DIR=/tmp/auto-monitor-codex-coverage/target`，对本表各 target 执行 `cargo test -p auto-monitor-core --no-run --message-format=json`。构建结果复制到 `/tmp/conveyor-third-coverage/bin/` 后固定摘要，测试期间不覆盖。完整角色组使用 `--test-threads=6 --skip a_native_file_limit_failure_waits_for_configuration_instead_of_spending_referee_calls`；文件限制另以未插桩构建执行该名称的 `--exact` 测试。

从仓库根目录运行 `python3 docs/evidence/conveyor-roles-2026-12-16/measure-rust.py` 可基于保留的原始 profiles 复算 Rust 覆盖率。运行 `python3.12 docs/evidence/conveyor-roles-2026-12-16/measure-python.py` 会重新执行两个完整 Python 测试模块并采集本轮增改行。原始 Rust profiles 与 LCOV 在 `/tmp/conveyor-third-coverage/`。

这些回归不证明已完成真实模型验收、全部后端工具隔离或全仓覆盖率。[审计报告](../../conveyor-enforcement-audit.md)中的剩余缺口继续保留；历史可能重复计过的裁决记录也没有自动回退或扩大授权。
