# 第四轮：恢复会话后的格式停止与自动仲裁验证

> 历史命令涉及的 `measure-python.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

原会话 `01a27d61-3ca1-7182-a6d0-3b326ffde736` 对应 Paseo `f14894b8-d3c2-4e57-ba0a-377b7f984544`，上游压缩请求失败后停止。读取原任务及三轮源码摘要后，按已有“提交代码并继续检查”授权提交 `4414816`。预存的 `planning.rs`、`pipeline_policy.rs` 和 `protocol.rs` 两段字段扩展保留在工作区，没有混入提交。

本轮只修改 Python `protocol_pipeline.py` 的格式修正耗尽和恢复入口，不调用真实模型、不发布应用、不启动原任务的并发执行者。

验收范围：

- AC1：规划、Worker、Reviewer、Referee 首次报告后最多两次格式修正；仍非法则 action_required，不交给 Referee 增加机会。
- AC2：连续重新启动保持停止，不清零 format_attempts，不增加角色调用；原候选、失败阶段和日志继续保存。
- AC3：只有同阶段、同轮次的已捕获结果可进入既有恢复路径；仍核对 Schema、任务、候选和输入绑定。非法结果不能获得新调用；输入变化也不能重新开放调用。
- AC4：业务审查触发的强制自动仲裁沿用既有 Reviewer 后端，普通受阻请求在无 Referee 时继续等待。已捕获的合法 Referee 报告仍可消费。
- AC5：原有正常交付、预算恢复、审查累计计数和补审流程保留。

原始 `coverage.initial.log` 和 `regression.initial.log` 记录 6 项审查循环失败：第三轮新增的无 Referee 等待判断错误拦截了项目既有强制自动仲裁。本轮按 review_arbitration.status=requested 区分该入口，保留原断言。首次 trace 采集期间又修正了保存报告轮次和循环内停止检查，源码发生变化，该轮覆盖率不作为最终证据。

`guard-final.log`：16 项定向回归通过，包含全部审查循环、格式耗尽和无 Referee 受阻恢复。最终完整结果及实测新增行见 `coverage-final.log`、`python-coverage.json`。用 `python3.12 docs/evidence/conveyor-resume-2026-12-16/measure-python.py` 复现；脚本核对源文件摘要，运行三个真实 unittest 模块，以 trace 行命中与 dis 可执行行相交计算本轮生产差异，不声明全仓覆盖率。

未增加页面报告编辑功能；人工报告恢复仍使用既有 captured_turn 检查点机制。严格入口、统一 submit_result、完整封闭状态表、工具及凭据隔离、写入 allowlist 和 Python 独立客观检查仍须继续完成。

最终三个模块共 **83 项测试通过，0 失败、0 跳过**；本轮 `protocol_pipeline.py` 增改可执行行实测 **17/17** 命中，采集前后源码摘要一致。Rust 文件本轮未改动，未重复采集 Rust 覆盖率。
