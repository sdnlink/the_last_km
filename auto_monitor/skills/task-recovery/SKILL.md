---
name: task-recovery
description: Diagnose stopped Auto Monitor tasks, resolve executable evidence gaps using existing authorization, and resume the saved candidate without repeating completed work.
---

# 恢复停止的任务

从控制台任务、原运行的 state.json、最近角色报告和检查日志定位停止阶段。核对当前派单、候选指纹、发布树、交接版本、原始失败及累计预算。区分实现缺陷、模型传输失败、执行环境故障和缺少实际观察。

只读 Worker 或 Reviewer 的权限只描述该角色。Watcher 的已批准检查可以在 Git 树隔离副本、临时 Cargo 目录或独立浏览器配置中写入测试数据。检查已有 local_test_runner、现场执行器和浏览器用例是否能完成所需操作。沿用用户已提供的授权，说明实际缺少的能力和可检测的恢复条件，避免仅因只读角色再拆一个同样只读的取证派单。

已有原测试时优先复用原测试对象。Python 专项内嵌 Rust 测试可通过 local_test_runner 的 --git-tree、--test-blob、--expect-rust-test 和 --show-cargo-output 采集具名结果及原始输出。新增公开 API 观察使用独立执行目录并记录输入、实际返回值、错误、数据库目录及关闭后重开的步骤。回执只能证明实际执行的操作。

沿原交接提交绑定候选的证据，让 Reviewer 判断 AUD 和验收。模型传输失败沿保存候选续审。具体代码缺陷交给有对应文件修改范围的 Worker。候选变化时重新核对证据适用范围。

自动审批服务失败时保留真实错误，在原执行路径有限重试。审批未通过的操作保持待执行，报告其动作及原因。已有授权继续有效。

操作完成后核对回执已经保存、恢复请求已经发出，以及新的实际模型调用或检查确实启动。巡检任务按该次巡检的权限执行，有明确暂停、停止指令时遵守该指令。
