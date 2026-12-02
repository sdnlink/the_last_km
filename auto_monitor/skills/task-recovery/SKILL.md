---
name: task-recovery
description: Diagnose stopped Auto Monitor tasks, resolve executable evidence gaps using existing authorization, and resume the saved candidate without repeating completed work.
---

# 恢复停止的任务

从控制台任务、原运行的 state.json、最近角色报告和检查日志定位停止阶段。核对当前派单、候选指纹、发布树、交接版本、原始失败及累计预算。区分实现缺陷、模型传输失败、执行环境故障和缺少实际观察。

先核对 pipeline_mode。protocol 流水线由 Worker 执行全部检查、环境准备和取证，Reviewer 判断验收，Watcher 仅校验格式、转交要求和保存状态。验证 Worker 的源码保持只读，本轮 execution_root 可写入脚本、Cargo 产物、临时数据库和浏览器配置。将 Reviewer 或 Referee 的具体要求转交 Worker，先核对既有 local_test_runner、浏览器工具及历史证据；不要因尚未人工登记执行器而停止可在本机完成的工作。legacy 检查点沿原模式恢复，迁移须明确保留原派单、证据和预算。

已有原测试时优先复用原测试对象。Python 专项内嵌 Rust 测试可通过 local_test_runner 的 --git-tree、--test-blob、--expect-rust-test 和 --show-cargo-output 采集具名结果及原始输出。新增公开 API 观察使用独立执行目录并记录输入、实际返回值、错误、数据库目录及关闭后重开的步骤。回执只能证明实际执行的操作。

Worker 保存原始输出、实际命令、退出状态、产物路径及候选绑定，让 Reviewer 判断 AUD 和验收。已捕获的角色结果优先沿保存阶段接收，不能因格式纠正或预算中断重复实际操作。模型传输失败沿保存候选续审。具体代码缺陷交给有对应文件修改范围的 Worker。候选变化时由 Reviewer 核对证据适用范围。

自动审批服务失败时保留真实错误，在原执行路径有限重试。审批未通过的操作保持待执行，报告其动作及原因。已有授权继续有效。

操作完成后核对回执已经保存、恢复请求已经发出，以及新的实际模型调用或检查确实启动。巡检任务按该次巡检的权限执行，有明确暂停、停止指令时遵守该指令。
