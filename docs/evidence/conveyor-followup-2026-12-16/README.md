# 第二轮传送带检查回执

> 历史命令涉及的 `measure-coverage.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

本轮基线是第一轮检查结束后的工作区。生产改动涉及 `workflow_contract.rs`、`supervisor.rs`、`agent_workflow.rs` 和 `agent_delivery.rs`。仅在临时项目执行受控角色子进程，没有调用真实模型或恢复用户正在运行的任务。

最终共 **149 项通过，0 项失败**：单元 110、结构化流水线 19、设计 2、报告路由 3、暂停恢复 1、返工交接 1、原生角色定向回归 12、演进延后合入 1。另有 7 个未直接运行的入口，含 2 个需要 LLVM 13 的专项采集测试，其余为父测试派生的子进程入口。过滤的角色回归范围见下文，不声明全仓测试全部执行。

本轮四个 Rust 生产文件的增改可执行行实测 **61 / 61 命中**。源码及固定二进制采集前后摘要一致，LLVM 导出没有诊断。逐行范围见 `diff-coverage.json`，这不是整个项目或第一轮修改的覆盖率。

| 验收项 | 触发与断言 | 证据 |
| --- | --- | --- |
| AC1 | 直接调用报告路由、Reviewer 调用入口和验收台账；缺失、失败、旧派单、旧候选、旧输入、旧需求版本、过期 spec、未冻结需求或无待办均不能推进。拒收不写新的 routing journal；真实主循环在未冻结需求时也不启动角色 | unit.log、workflow.log |
| AC2 | 非 Review 阶段、未解决阻塞和损坏的问题台账不能登记验收；无阻塞且客观检查有效时可以接收 | unit.log |
| AC3 | Reviewer 省略旧问题仍返回 revise，以及已提交修复但尚未显式关闭的旧问题，均继续累计同一验收项的拒绝次数，第二次进入仲裁；历史上未绑定编号的控制器阻塞保留原状，不臆造需求编号 | unit.log |
| AC4 | 原有路由、暂停继续、返工交接、保存报告恢复、原项目并发修改和普通目录交付仍按既有行为执行 | routing.log、pause.log、requests.log、workflow.log、structured.log |
| AC5 | 设计自动摘要不当成 Reviewer 报告；发布审计失败、缺少原始证据、索引失败均保留现场，可恢复同一候选；中间派单先提交任务分支，概念和视觉稿分别在人工签收后才写入原项目 | design.log |
| AC5 | Git 项目和普通目录分别执行设计签收场景；自动交付记录的 merged 和 written_to_directory 与实际一致；普通目录不创建 .git | design.log |
| 发布恢复 | 原分支发布锁占用时保持原提交、保留 Reviewer 报告且不登记接收；释放锁后不重新调用当前 Reviewer | workflow.log |
| 延后合入兼容 | 演进候选在独立验证前不能提前合入，复验和最终发布保持原有次数与幂等语义 | evolution.log |

最终结果以各日志的 `test result` 为准；未直接运行的入口与过滤范围保留在日志中。`*.initial.log` 和 `*.recovery.log` 保留最初发现的失败。初始设计回归先暴露自动摘要误走角色协议，再暴露中间自动提交越过人工签收；均修复程序，没有删除原有“签收前不向原项目写入图纸”断言。设计测试现在同时覆盖 Git 项目和普通目录，并补充视觉稿签收及交付记录断言。诊断信息改为输出实际阶段、错误和已有回执键，便于定位缺失记录。

覆盖率采用与本轮开始时保存源码的差异 `source.patch`，与 LLVM DA 行相交，排除测试模块；不把第一轮已有修改重复计入。`measurement-inputs.json` 保存源码、固定二进制、编译参数和基线提交，`diff-coverage.json` 保存逐行命中及采集工具、原始 profile 摘要。测量协调器生产代码只采用执行沙箱中测试主进程 PID 2 的 profiles，不把角色子进程或故障注入的中断文件作为协调器证据。

构建入口：

```sh
RUSTFLAGS='-C instrument-coverage' CARGO_TARGET_DIR=/tmp/auto-monitor-codex-coverage/target \
  cargo test -p auto-monitor-core --lib --test structured_workflow --test design_pipeline \
  --test review_requests --test role_routing --test role_pause --test agent_workflow \
  --no-run --message-format=json
```

将输出二进制复制到 `/tmp/conveyor-followup-coverage/release-bin/`，核对记录的摘要后运行；测试期间不覆盖这些文件。设置 `LLVM_PROFILE_FILE=/tmp/conveyor-followup-coverage/release-profiles/%m-%p.profraw`，从仓库根目录运行 `python3 docs/evidence/conveyor-followup-2026-12-16/measure-coverage.py` 可复算。原始 LCOV 和 profile 在 `/tmp/conveyor-followup-coverage/`。

`workflow.log` 只运行名称包含以下文本的 12 项回归：`restored_review_without_frozen`、`native_session_runs_real_roles`、`invalid_or_absent_reports`、`corrected_report_keeps`、`budget_stop_keeps`、`waiting_review_respects`、`each_accepted_assignment`、`source_publication_lock_defers`、`git_ref_lock_failure`、`main_publication_preserves`、`ordinary_directory_delivers`、`ordinary_directory_preserves`。`evolution.log` 单独运行 `evolution_candidate_gate_retries_only_verification_and_merges_once`。本轮没有重跑完整角色组或现场真实模型验收。

此次修正不会回滚旧运行已经写入原项目的文件；新规则约束后续发布和未完成事务。严格流程仍可选、工具权限与凭据隔离、统一 submit_result、统一状态转移表和 Python 独立检查的缺口仍见[审计报告](../../conveyor-enforcement-audit.md)。
