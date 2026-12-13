# 第二轮审计问题修复与验证

对应[第二轮复核](structured-pipeline-gap-audit.md)中的 CHK-01–CHK-08。本文描述当前工作区改动，不表示已经提交、安装或发布桌面程序。既有无关未提交改动保留。

## 修复范围

| 编号 | 当前处理 | 验证入口 |
| --- | --- | --- |
| CHK-01 | 检查只获 `scratch` 的写权限，控制器日志与冻结脚本留在父目录；日志在启动子进程前独占创建并持有句柄，保存后核对文件身份、链接数和实际字节摘要；拒绝被替换的回执 | `checks_cannot_redirect_coordinator_logs_through_writable_scratch`：实际隔离检查预置日志链接，外部合成哨兵保持不变 |
| CHK-02 | fix 和 Referee 的修复命令进入 `fix_planned`；重新实施并通过门禁后进入 `fix_submitted`；Reviewer 必须显式关闭当前候选的问题，未重列不结案。旧 `fixed` 记录也须重新过门后才能关闭 | `workflow_contract` 单元测试、`readonly_fix_response_requires_implementation_reverification_and_explicit_closure` |
| CHK-03 | 冻结变更前核对已接收标准的复验归属；归档旧台账，受影响问题 superseded、裁决与门禁失效；保留原接收和预算，已接收依赖的下游一并登记待验。阻止未覆盖失效标准的节点沿旧接收继续、重规划删除复验、带未决复验完成交付 | spec 迁移、原子拒绝、依赖阻断及重规划回归 |
| CHK-04 | 核对现有用量按实际调用编号结算，不按业务操作或相同输出去重；增加两个相同物理请求均计费、恢复不重复入账的回归。未来人工重发的设计已区分业务操作与实际请求 | `identical_physical_requests_are_both_charged_and_recovery_does_not_charge_twice`；现有计量与恢复回归 |
| CHK-05 | 当前没有跨任务模型结果缓存；保持同一调用的持久化结果恢复和原绑定校验，未引入改写旧报告绑定的捷径；跨调用复用在方案中默认关闭 | `protocol_reports` 的三类绑定拒绝、既有完整报告恢复测试 |
| CHK-06 | 方案明确 20 个初始样本，修正和传输重发另计，未完成样本保留分母；当前未新增评测平台，也没有执行收费模型评测 | 方案 D-02/D-03 与指标口径检查 |
| CHK-07 | 原分支发布改为带预期旧值的 Git 引用事务；prepare 后持有 Git ref 锁完成 checkout，再提交引用。保存独立发布意图，恢复已完成/中断 checkout；接入启动、管理、审计维护与保留策略，保护用户修改 | `source_publication` 的旧批准拒绝、实际引用锁及中断 checkout 恢复；完整 agent_workflow 发布/冲突/恢复回归 |
| CHK-08 | 自报 stdout LCOV 不再作为覆盖率数据。检查生成实际插桩数据，控制器用冻结身份的 LLVM 工具合并、导出；记录二进制、profile、工具与报告摘要；无受控配置时覆盖率门失败。支持本机工具配置及更改检查后的重新冻结 | 伪造 LCOV 负例、采集器模拟、真实 LLVM 13 插桩定向验收 |

CHK-04、CHK-05、CHK-06 中部分问题属于尚未实现功能的方案矛盾，本轮修订约束、核对现有行为并添加适用回归，没有声称已经建设全局预算、通用模型缓存或真实模型评测平台。

## 角色报告兼容与问题关闭

Reviewer 在 `issues` 保留未决问题；新增可选 `issue_closures`，每项包含 `id`、`evidence`、`candidate_tree`。只有 issue 已提交修复、当前冻结需求与候选的客观门通过、关闭引用准确时才接收。

Worker 的 `responses` 仍为 fix/dispute；fix 的 `execution_status` 可以省略或填 planned。只读 REBUTTAL 不允许 applied。Referee 的 fix 也只是要求实施修复。历史 fixed 不会因 Reviewer 漏列就变成 resolved。

需求变更不撤销历史 Git 提交或已授权消费。受影响历史接收通过 `/contract/revalidation` 标记为新版待验，独立保存旧台账快照；剩余验证须覆盖对应 criterion，才可重新认为相关依赖有效。新 input_revision 会迁移未决问题及已消耗轮数，不能靠追加文本清零。没有复验归属时保留原 spec 并拒绝推进，不静默清空历史。

## 受控覆盖率配置

原生任务新增 `coverage_collectors`，以已登记 check ID 为键。每项指定 `profdata`、`cov` 两个本机工具的绝对路径，以及相对 `AUTO_MONITOR_EXECUTION_ROOT` 的插桩二进制列表。字段由用户配置/管理入口提供，不接受 Worker 自行指定工具。

实际检查仍从 `checks` 取命令。系统设置 `LLVM_PROFILE_FILE` 到当前检查的独立 profile 目录；命令编译并运行插桩程序。命令 stdout 可以是诊断日志，不能当 LCOV 标准答案。系统根据冻结的工具摘要，实际执行 profile merge 与 coverage export，核对数据与二进制在采集期间未变化，再计算原有增量阈值。

已有任务若设置 `diff_coverage` 却没有采集器，门禁明确失败并保存原因；可通过 `checks` 管理操作补充 `coverage_collectors`，沿新输入版本重新冻结。不会继续把旧脚本打印的覆盖率默认为可信。

新增或调整的代码任务 `diff_coverage` 规则要求 `minimum_percent` 为 `100`，省略时也使用 `100`。覆盖率计算使用冻结路径内由采集器记录的新增和修改可执行行，保留缺失文件与未命中行的证据。已冻结的历史规则按原阈值读取，原样重用历史规则无须改写既有验收。其他工具链由 Reviewer 将项目覆盖率命令与原始行报告纳入验收，并检查本次改动范围。

真实 LLVM 验收使用本机 LLVM 13；普通离线回归使用明确批准的受控采集器测试工具，验证编排、路径、阈值和失败处理。两种证据分别记录。该实现提高采集来源可追溯性，不能证明任意恶意二进制或原始 profile 都无法伪造；冻结验收和代码审查仍必需，覆盖率仅为辅助指标。

## 执行边界与验证记录

未修改业务项目或外部服务，未调用收费模型、未使用 Docker，未更新已运行任务或原生安装。新增与既有回归均使用临时仓库、受控角色和本机工具。

受限执行环境首次全库单元回归的三项套接字测试出现 `Operation not permitted`；同一组检查在允许本地套接字及 Bubblewrap 网络命名空间的执行环境复验通过，没有修改断言或跳过这些测试。

验证结果：

- Rust 核心完整离线回归通过，其中 `agent_workflow` 119 项通过，覆盖发布、真实冲突、暂停恢复、预算、输入更新与多仓库。此后新增的输入迁移与显式关闭断言另跑最终定向回归。
- 最终定向回归 86 项通过、0 失败：库内 55 项、结构化闭环 17 项、协议 8 项、检查点 4 项、用量 2 项；3 个默认 ignored 入口分别是两个由父测试显式启动的辅助子进程与需本机 LLVM 的专项验收。
- 真实 LLVM 13 专项通过，使用实际候选 C 源码、插桩二进制和 profile，先阻断低覆盖，再接受修复后的覆盖结果。该专项以 `--ignored --exact` 显式执行，不能把默认 ignored 当作没有运行。
- `cargo clippy -p auto-monitor-core --offline --all-targets -- -D warnings` 通过；`git diff --check` 通过。

可复现命令沿项目构建入口：

```sh
python3 tools/cargo.py test -p auto-monitor-core --offline -- --test-threads=4
python3 tools/cargo.py test -p auto-monitor-core --offline --lib --test structured_workflow --test run_checkpoint --test protocol_reports --test provider_usage -- --test-threads=4
python3 tools/cargo.py test -p auto-monitor-core --offline --test structured_workflow native_llvm_profiles_produce_candidate_bound_incremental_coverage -- --ignored --exact --nocapture
python3 tools/cargo.py clippy -p auto-monitor-core --offline --all-targets -- -D warnings
```

本次原文保存在 `/tmp/auto-monitor-audit-fixes-targeted.log`、`/tmp/auto-monitor-audit-fixes-clippy.log`；桌面构建原文为 `/tmp/auto-monitor-audit-fixes-desktop.log`。旧审计的 44 项通过记录属于修复前证据，不能替代本次验证。

原生桌面由 `tools/build-desktop.sh` 本机离线构建，产物为 `dist/native/linux-x86_64/auto-monitor-desktop` 及同目录私有运行库。宿主 glibc 2.28，原生入口的最高 GLIBC 符号要求为 2.2.5；图形程序通过现有私有运行库入口启动，不替换宿主库。

随后以新产物执行 `tools/verify-desktop-agent.sh`，在 Xvfb/DBus 隔离窗口中使用临时数据与受控角色，实际核对窗口任务启动、Tauri IPC、Worker/Reviewer 流程、Git 交付及完成状态。脚本退出 0，原始结果与截图位于 `/tmp/auto-monitor-audit-fixes-native/`，原文 `/tmp/auto-monitor-audit-fixes-native.log`。这同时验证当前宿主上的 GTK/WebKit 实际加载；不把它描述为 Windows/macOS 现场验收或全部旧功能重新对照完成。

入口 SHA-256：`d1c15a64a6c4534599ed2e08677006d0785f6bbfd3669d1c22f5ba584be0c2ad`；核心可执行文件 SHA-256：`6083cb894864146a5c4fbf6fc7a8b8030eeeedb7f89e155647aff3ec24be85a7`。核心包含本轮最后一次源码迁移修改，构建时间晚于该修改。产物保持在本地构建输出，没有安装到用户运行目录、推送或提交。
