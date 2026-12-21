# 传送带加固验证回执

> 历史命令涉及的 `measure-coverage.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

测试使用受控角色子进程和临时 Git 仓库，没有调用真实模型、部署应用或修改正在运行的业务任务。

| 检查 | 实际结果 | 原始记录 |
| --- | --- | --- |
| 核心单元测试 | 106 通过，1 个子进程入口未直接运行 | unit.log |
| 结构化流水线 | 19 通过，3 个入口未直接运行，其中两个为 LLVM 13 原生采集专项，本轮未运行 | structured.log |
| 角色完整回归 | 138 通过，3 失败，5 个子进程入口未直接运行，1 个文件限制测试另跑 | workflow.log |
| 修正后的角色定向回归 | 13 通过，覆盖上述 3 项失败和本轮关键约束 | workflow-corrected.log |
| 文件大小限制，未插桩最终构建 | 1 通过 | file-limit-final.log |
| 输出协议 | 8 通过 | protocol.log |
| 检查点往返恢复 | 1 通过 | checkpoint.log |

完整角色组的三个失败分别是 MCP / Paseo 测试准备将临时执行器放在隔离环境不可读的位置，以及旧断言仍期待再次启动可以获得格式修正额度。前两项把测试子程序复制到本轮可读目录；后一项改为断言人工停止持续生效、调用数不增加。13 项定向回归全部通过，没有通过删除原有只读写入、版本绑定或日志保留断言解决失败。

`*.initial.log`、`workflow-focused.log` 保留此前失败。早期插桩运行还存在并行重编译移除正在使用的测试执行器的问题，不能作为该候选的通过证据；最终将二进制复制到固定目录，再记录摘要并运行。没有重跑整个角色组来代替三项修正后的定向验证。

六个受本次加固影响的 Rust 生产文件共测得 **76 / 76 增改可执行行命中**。范围为保存的 `source.patch` 中新增行与 LLVM DA 行的交集，排除测试模块，不是整个项目覆盖率。预存的 planning.rs、protocol.rs 和未跟踪 pipeline_policy.rs 不计入本次范围。源码及二进制摘要在采集前后均一致，详见 `measurement-inputs.json` 和 `diff-coverage.json`。

覆盖率只采用测试主进程在执行沙箱 PID 2 写出的数据，测量协调器生产代码。故障注入子进程的一份原始数据头损坏，合并失败原文保留在 `profile-merge.initial.log`，没有使用它填充命中率。文件大小限制测试使用未插桩构建，避免覆盖率运行库写入影响该限制。原始 LCOV 与 profiles 位于 `/tmp/conveyor-coverage/`，采集工具摘要及采用的 profiles 摘要保存在覆盖率回执中。

构建命令：

```sh
RUSTFLAGS='-C instrument-coverage' CARGO_TARGET_DIR=/tmp/auto-monitor-codex-coverage/target \
  cargo test -p auto-monitor-core --lib --test structured_workflow --test agent_workflow \
  --test protocol_reports --test task_state_roundtrip --no-run --message-format=json
```

按 `measurement-inputs.json` 记录的二进制运行，设置 `LLVM_PROFILE_FILE=/tmp/conveyor-coverage/final-profiles/%m-%p.profraw`。完整角色组使用 `--test-threads=8 --skip a_native_file_limit_failure_waits_for_configuration_instead_of_spending_referee_calls`；文件限制测试通过 `python3 tools/cargo.py test -p auto-monitor-core --test agent_workflow a_native_file_limit_failure_waits_for_configuration_instead_of_spending_referee_calls -- --exact` 单独执行。

`measure-coverage.py` 从保存的差异、当前源码、二进制及原始 profile 复算覆盖率。运行前核对记录的摘要；不要以重建后的不同二进制覆盖已记录文件。原始编译仍有预存的 pipeline_policy.rs 未使用函数警告，本轮未修改这些函数。

这些验证证明本轮所述加固行为，不证明[审计中的剩余缺口](../../conveyor-enforcement-audit.md)已完成。
