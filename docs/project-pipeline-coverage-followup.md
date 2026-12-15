# 项目流水线覆盖率续接记录

本页保留首次续接的历史结果。后续已按固定源码补齐至 **1634/1634，100%**，见 [覆盖率补齐验收](project-pipeline-coverage-completion.md)；下文 15 行待补证状态对应当时版本。

2026-12-14，基于 `6fc6007` 继续补充原流水线的覆盖率验收。当前增改生产范围实测 **1575 / 1590**，仍有 **15 行未命中**。整体验收继续待补证，没有将 100% 门槛标为通过。

## 已补行为与实际修复

- 严格验收缺少整个客观检查回执时，原先索引会 panic，现返回明确的缺少检查错误。新增断言同时核对候选、仓库、绑定和失败状态；自动设计接收也遵守相同门禁。
- 严格策略拒绝受保护路径和生产源码目录中的文档；更新检查不能移除策略必验项，拒绝后原配置和候选绑定保持不变。
- 测试统计的模拟逻辑让命令正常退出，再由实际统计不足触发门禁失败，核对错误摘要及失败回执。
- 真实设计角色完成两套线框、方案A视觉稿、交互说明和规范。中间图纸由客观检查接收，概念选择和最终交付仍须人工签收；审计记录损坏时保留原候选，修复记录后续接，不重复已经完成的 Worker。
- 保存的 Referee 报告按 Plan、Coverage、Review 的原仲裁阶段恢复，不重复模型调用；缺少提交、同候选恢复预算耗尽、恢复台账达上限及重复取证路径分别拒绝推进。
- 无 Referee 的重复补证进入配置等待；演进任务遇到项目策略变化保留候选和调用次数，恢复原策略后沿原任务继续。
- PowerShell 验收脚本的生成实际核对 Unicode BOM、UTF-16 编码命令、编码路径和语法检查命令。本次没有执行 Windows PowerShell 运行时。

## 固定程序和独立采集

本次最终检查使用独立目录 `/tmp/am-resume-coverage/fixed/profiles`，不合并此前不同测试程序的 profile。运行前后生产源码与测试程序摘要一致：`sources_unchanged=True`、`binaries_unchanged=True`。候选由 Git HEAD、[源码差异](evidence/project-pipeline-coverage-2026-12-14/source.patch)及 [receipt.json](evidence/project-pipeline-coverage-2026-12-14/receipt.json) 中的源码摘要共同确定，没有声称已生成新的 Git 提交。

构建入口：`RUSTFLAGS='-C instrument-coverage' cargo test --offline -p auto-monitor-core --lib --test agent_workflow --test structured_workflow --test design_pipeline --test plan_coverage --test referee_routing --test retry_budget --test native_supervision --no-run --target-dir target/project-pipeline-coverage --message-format=json`；CLI 使用同目标目录的 `cargo test --offline -p auto-monitor-cli --test native_tasks --no-run`。准确程序、实际参数、退出码与时长见 [manifest.json](evidence/project-pipeline-coverage-2026-12-14/manifest.json)。运行器和采集过程分别保存在 [run-checks.py](evidence/project-pipeline-coverage-2026-12-14/run-checks.py) 与 [measure-coverage.py](evidence/project-pipeline-coverage-2026-12-14/measure-coverage.py)，其中绝对路径对应本次现场。

以下按实际运行分组，子进程入口及显式忽略项保留原记录；不将重叠检查相加宣称唯一用例数。

| 原始日志 | 实际结果 | 退出码 |
| --- | --- | --- |
| `unit.log` | 83 通过，0 失败，1 忽略，0 过滤 | 0 |
| `design.log` | 1 通过，0 失败，1 忽略，0 过滤 | 0 |
| `structured.log` | 19 通过，0 失败，3 忽略，0 过滤 | 0 |
| `native_llvm_profiles_produce_candidate_bound_incremental_coverage.log` | 1 通过，0 失败，0 忽略，21 过滤 | 0 |
| `project_policy_measures_changed_code_without_a_reviewer_coverage_rule.log` | 1 通过，0 失败，0 忽略，21 过滤 | 0 |
| `plan_coverage.log` | 5 通过，0 失败，0 忽略，0 过滤 | 0 |
| `referee_routing.log` | 8 通过，0 失败，0 忽略，0 过滤 | 0 |
| `retry_budget.log` | 4 通过，0 失败，1 忽略，0 过滤 | 0 |
| `native_supervision.log` | 3 通过，0 失败，0 忽略，0 过滤 | 0 |
| `native_tasks.log` | 10 通过，0 失败，0 忽略，0 过滤 | 0 |
| `workflow.log` | 131 通过，0 失败，5 忽略，1 过滤 | 0 |

本次缺少门禁回执修复的增改生产行实测 2/2，见 [本次改动计数](evidence/project-pipeline-coverage-2026-12-14/current-change-coverage.json)；该局部通过不关闭历史缺口。

Core 全目标严格 Clippy 通过，见 [clippy.log](evidence/project-pipeline-coverage-2026-12-14/clippy.log)。`git diff --check` 通过。

文件大小上限测试在插桩程序中未得到预期的第三轮回执；原失败保存在 [first-mixed-tests.log](evidence/project-pipeline-coverage-2026-12-14/first-mixed-tests.log)。最终插桩执行通过命令行 `--skip` 单独避开这一项，代码中没有新增 ignore 或放宽文件限制；该项已用非插桩原入口实际复验通过，见 [file-limit-uninstrumented.log](evidence/project-pipeline-coverage-2026-12-14/file-limit-uninstrumented.log)。未将非插桩通过算作 LLVM 命中。

## 测量范围与待补行

比较基线仍为 `92aaf28b3ba77318e674ba3a4ea78820a786c4c9`，终点为本次源码。范围覆盖 Rust 核心及 CLI 的增改生产行，只计 LLVM 的 DA 行记录，排除测试模块和测试文件。旧回执为 1494 行，本次还包含后续角色交接的 95 行及缺少门禁回执修复增加的 1 行，因此分母为 1590，不能直接比较旧、新百分比。没有删除有效断言、增加忽略范围或移除未命中行。

[逐行命中及未命中清单](evidence/project-pipeline-coverage-2026-12-14/diff-coverage.json) 保存每行计数及 LLVM 诊断，[manifest.json](evidence/project-pipeline-coverage-2026-12-14/manifest.json) 记录原始 profile、profdata、LCOV 的路径和摘要。原始数据保留在本次独立目录，没有把临时数据的持久保存等同于代码测试通过。

| 生产源码 | 未命中行 |
| --- | --- |
| `crates/auto-monitor-core/src/agent_delivery.rs` | 395 |
| `crates/auto-monitor-core/src/agent_turn.rs` | 1317 |
| `crates/auto-monitor-core/src/agent_verification.rs` | 762 |
| `crates/auto-monitor-core/src/agent_workflow.rs` | 632, 1331, 1332, 1333, 1961, 2070, 2195 |
| `crates/auto-monitor-core/src/native_evolution.rs` | 415 |
| `crates/auto-monitor-core/src/project_pipeline.rs` | 72, 150, 383 |
| `crates/auto-monitor-core/src/source_publication.rs` | 117 |

这些路径仍需按实际失败条件补充观察，包括文件在检查和读取间变化、Git/文件锁异常、发布和恢复错误传播等。相应错误分支存在不代表已经实际触发；测试通过和本次 panic 修复均不能替代剩余行的命中证据。整体验收继续保持待补证。

## 原始失败保留

新增缺少门禁回执的断言首先发现真实 panic，见 [first-missing-gate-panic.log](evidence/project-pipeline-coverage-2026-12-14/first-missing-gate-panic.log)。检查配置的首轮测试准备被已有模块验收守卫提前拒绝，随后改用独立严格文档任务核对项目策略，见 [first-check-update-preparation.log](evidence/project-pipeline-coverage-2026-12-14/first-check-update-preparation.log)。没有降低实际守卫或断言。

首轮混合采集含一个损坏的子进程 profile 和函数数据不匹配，未用于最终测量。最终独立目录另有一份子进程 profile 头损坏，LLVM 合并时排除了该文件的命中数据；其路径、大小和摘要保存在 manifest，诊断保存在 diff-coverage。最终导出没有函数数据不匹配警告，损坏数据及 100% 门槛均未记为通过。辅助运行器曾误把 CLI 主程序当作测试程序传入测试参数，返回用法错误和退出码 2，保留在 [extra-tests-and-wrong-cli-invocation.log](evidence/project-pipeline-coverage-2026-12-14/extra-tests-and-wrong-cli-invocation.log)；最终固定运行器只将它用作 CLI 测试的受检程序，没有把该次错误调用当作产品验收失败或通过。
