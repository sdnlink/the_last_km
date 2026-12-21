# 合入复验的冻结需求覆盖回执

2026 年 12 月 21 日在 Auto Monitor 临时 Git 仓库复现。已审核候选的普通检查 `test -f app.cjs` 退出 0，需求 `R1` 冻结了 `app.cjs` 的增量行覆盖要求。修复前，缺少覆盖采集器时合入复验仍返回 `passed: true`。修复后，复验按待合入树和集成基线重新计算适用的需求规则，并在采集回执缺失时返回失败。冻结需求与项目覆盖规则引用同一条检查时，共用该检查的采集结果。

`integration_requires_frozen_requirement_coverage_on_the_merged_tree` 行为回归覆盖受管筛选后恢复命令、冻结命令缺失，以及项目策略与需求复用同一检查。`native_llvm_profiles_produce_candidate_bound_incremental_coverage` 结构化工作流回归使用真实编译、LLVM 采集和 Git 合入，在最终发布回执中核对候选树、提交号和 LCOV 路径，实测 5/5 条业务候选行通过。插桩核心套件 153 项通过、11 项忽略。普通检查把原生程序自动生成的 profile 写入自己的 `TMPDIR`，回执仅登记已冻结采集器对应的 profile 目录。

修复前的行为失败、首次测试准备失败、中间兼容性失败和此前核心套件失败均保留在本机对应日志。命令输出与摘要见 [receipt.json](receipt.json)。

同一生产源码的两项恢复回归也通过。合入回执缺失或被改写时，重启会对同一提交和候选树重新执行检查。Referee 要求的复检失败时，Worker 修复后须重新通过客观检查，随后才回到 Reviewer。

在 `f259ffdba85b` 与 `a19461867800` 两份冻结快照采集，按原文件字节一致合并行记录。相对上次项目检查快照 `da5bc2a5305b`，`agent_verification.rs` 命中 36/36 条变更生产可执行行，结构化工作流的新增断言命中 13/13 条。较早冻结快照的补充插桩测得 2,605 / 3,291 条变更生产 Rust 行、3,133 / 4,127 条 `crates` 下变更 Rust 行。真实浏览器补充测得 `web/acceptance-ui.js` 的 8 / 8 条改动和 `web/agent-ui.js` 的 27 / 27 条改动，并核对文档任务待确认及已确认的呈现。完整增改生产行覆盖、正式项目策略和真实模型闭环仍待验收。
