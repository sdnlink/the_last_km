# 项目流水线覆盖率补齐验收

2026-12-14，原流水线遗留的覆盖率缺口已补齐。以 `92aaf28b3ba77318e674ba3a4ea78820a786c4c9` 为比较基线，当前 Rust 核心与 CLI 增改生产可执行行实测 **1634/1634，100%**；当前工作区相对 `6fc6007` 的增改生产行实测 **58/58**。仅关闭该范围的覆盖率待补证，不代表其他平台、全部迁移或远端真实模型验收完成。

## 实际行为与修复

补证发现并修复两项错误处理问题：严格接收完全缺少客观检查回执时从 panic 改为返回缺少检查的错误；设计或其他方案管理任务生成人工签收快照时遇到 Git 索引错误，保留已捕获 Reviewer 报告和候选，进入配置等待。操作员修复索引后直接续接原报告，不重复调用 Reviewer，不提前签收。

以下检查补齐上一轮 15 行所在行为，原始失败与修复后结果分别保留：

| 行为 | 实际输入和断言 | 验证方式 |
| --- | --- | --- |
| 文件检查与读取间变化 | 在取得策略 metadata 后把文件增长到 64 KiB 以上，实际读取拒绝；在取得统计 metadata 后把统计文件替换为目录，拒绝生成回执，恢复普通文件后可重新验收 | 内部 I/O 参数注入，文件变化本身是真实文件操作，无随机竞态 |
| Git 数字统计失败 | 正常完成路径检查，再注入 `--numstat` 失败，错误向外传递，不生成范围通过回执；恢复 Git 后正常完成 | 内部 Git 调用参数注入，不声称真实 Git 服务故障 |
| 发布锁 I/O 失败 | 注入 TryLockError::Error，保留原分支；重新获取真实文件锁成功，失败不会占用锁 | 内部锁操作参数注入；真实锁并发由既有回归保留 |
| 发布引用被占用 | 在合入前实际创建 `main.lock`，Git 拒绝提交引用，候选和发布事务保留；移除锁后沿原审核完成，累计角色调用未重置 | 真实 Git 子进程和持久化事务 |
| 补证期间源码变化 | 补证前实际保存额外用户文件，拒绝接收变化后的树，原项目未发布，用户文件保留 | 真实隔离角色和候选快照 |
| 设计角色隔离失败 | 使用已跟踪的悬空保护路径，隔离准备失败，未生成角色报告或业务交付 | 真实隔离准备入口 |
| 自动接收延后 | 保存的设计验收检查点加入缺失原始检查引用，自动接收延后，accepted 不变且不调用新角色；恢复原合同后继续 | 明确构造历史检查点，真实状态机和发布门禁 |
| 自动发布结果处理 | Published 才推进，Deferred 保持等待，SourceBlocked 原因原样返回 | 提取结果解释函数的单元断言；不把单元注入声称为真实阻塞的设计发布 |
| 人工签收快照 I/O 失败 | 把 manual-acceptance-index 替换为目录，实际 Git 快照失败；修复目录后按原候选和原 Reviewer 报告签收，调用次数不增加 | 真实设计任务和 Git 子进程 |
| 等待恢复耗尽与仲裁错误 | 耗尽的环境等待标为人工恢复，存储和会话清理仍显示可处理等待；对规划失败返回 retry_worker 时拒绝错误恢复路径 | 持久化状态和明确断言 |
| 合入后激活等待 | 验收的原生产物实际通过启动核验并合入，Guardian 目录缺失时保留已合入版本、不替换目标；重复运行不重新调用模型或合入 | 原生 `/usr/bin/true` 产物、真实前置启动及本机演进入口，不启动真实 Guardian 服务 |

I/O 注入入口保持私有，正常运行沿用原来的 File::open、OpenOptions::open、git_output 和 File::try_lock。没有增加运行时故障开关、依赖、覆盖率豁免或源码 ignore。自动发布结果处理函数复用原三种结果，未改变接收门禁。

## 固定候选与原始回执

源码仍为 `6fc6007` 加当前未提交差异。[source.patch](evidence/project-pipeline-coverage-completion-2026-12-14/source.patch)、[receipt.json](evidence/project-pipeline-coverage-completion-2026-12-14/receipt.json) 的生产源码摘要及 [manifest.json](evidence/project-pipeline-coverage-completion-2026-12-14/manifest.json) 的候选、程序摘要共同绑定本次结果。测试运行前后 `sources_unchanged=true`、`binaries_unchanged=true`。没有把当前改动写成已经提交或发布的版本。

原始日志和实际命令保存在 [证据目录](evidence/project-pipeline-coverage-completion-2026-12-14)。运行器 [run-checks.py](evidence/project-pipeline-coverage-completion-2026-12-14/run-checks.py) 固定程序再执行，采集器 [measure-coverage.py](evidence/project-pipeline-coverage-completion-2026-12-14/measure-coverage.py) 比较同一基线的实际增改行；脚本绝对路径对应此次本机现场。构建参数为 `RUSTFLAGS='-C instrument-coverage'`、Cargo offline、`target/project-pipeline-coverage`，完整构建输出见 [build.log](evidence/project-pipeline-coverage-completion-2026-12-14/build.log)。

| 原始日志 | 实际结果 | 退出码 |
| --- | --- | --- |
| [unit.log](evidence/project-pipeline-coverage-completion-2026-12-14/unit.log) | 90 通过，0 失败，1 忽略，0 过滤 | 0 |
| [design.log](evidence/project-pipeline-coverage-completion-2026-12-14/design.log) | 2 通过，0 失败，1 忽略，0 过滤 | 0 |
| [structured.log](evidence/project-pipeline-coverage-completion-2026-12-14/structured.log) | 19 通过，0 失败，3 忽略，0 过滤 | 0 |
| [native_llvm_profiles_produce_candidate_bound_incremental_coverage.log](evidence/project-pipeline-coverage-completion-2026-12-14/native_llvm_profiles_produce_candidate_bound_incremental_coverage.log) | 1 通过，0 失败，0 忽略，21 过滤 | 0 |
| [project_policy_measures_changed_code_without_a_reviewer_coverage_rule.log](evidence/project-pipeline-coverage-completion-2026-12-14/project_policy_measures_changed_code_without_a_reviewer_coverage_rule.log) | 1 通过，0 失败，0 忽略，21 过滤 | 0 |
| [plan_coverage.log](evidence/project-pipeline-coverage-completion-2026-12-14/plan_coverage.log) | 5 通过，0 失败，0 忽略，0 过滤 | 0 |
| [referee_routing.log](evidence/project-pipeline-coverage-completion-2026-12-14/referee_routing.log) | 8 通过，0 失败，0 忽略，0 过滤 | 0 |
| [retry_budget.log](evidence/project-pipeline-coverage-completion-2026-12-14/retry_budget.log) | 4 通过，0 失败，1 忽略，0 过滤 | 0 |
| [native_supervision.log](evidence/project-pipeline-coverage-completion-2026-12-14/native_supervision.log) | 3 通过，0 失败，0 忽略，0 过滤 | 0 |
| [native_tasks.log](evidence/project-pipeline-coverage-completion-2026-12-14/native_tasks.log) | 10 通过，0 失败，0 忽略，0 过滤 | 0 |
| [workflow.log](evidence/project-pipeline-coverage-completion-2026-12-14/workflow.log) | 134 通过，0 失败，5 忽略，1 过滤 | 0 |

文件大小上限测试仍单独使用非插桩入口复验，1 项通过，见 [file-limit-uninstrumented.log](evidence/project-pipeline-coverage-completion-2026-12-14/file-limit-uninstrumented.log)；固定插桩运行用命令行 --skip 过滤同一项，没有改测试的 ignore 或降低大小限制，也没有把非插桩结果当作 LLVM 命中。Core 全目标 `clippy -- -D warnings` 通过，见 [clippy.log](evidence/project-pipeline-coverage-completion-2026-12-14/clippy.log)。`git diff --check` 和本地文档引用核对通过。

## 实测范围与采集诊断

生产可执行行以 LLVM DA 行记录为准，范围为核心与 CLI 自原流水线基线以来的增改行，排除测试文件及源码内测试模块。旧分母 1590，本次 I/O 接口拆分和错误恢复改变了可执行行数，当前为 1634，不能把分母变化当作删除缺口；没有移除未命中生产代码或扩大豁免。逐行计数见 [diff-coverage.json](evidence/project-pipeline-coverage-completion-2026-12-14/diff-coverage.json)，本次工作区差异计数见 [current-change-coverage.json](evidence/project-pipeline-coverage-completion-2026-12-14/current-change-coverage.json)。

使用新的独立采集目录 `/tmp/am-gap-coverage/fixed/profiles`，没有与旧程序数据混合。初次合并诊断出一份子进程 profile 头损坏，已移到独立 `invalid-profiles` 目录，保留原路径、隔离路径、大小和 SHA-256，见 [profile-diagnostics.json](evidence/project-pipeline-coverage-completion-2026-12-14/profile-diagnostics.json)。严格重合并剩余 **128** 份 profile 时不使用 `--failure-mode=all`，成功后仍为 **1634/1634**，合并与导出均无诊断。损坏文件没有贡献命中。有效 profile、profdata 和 LCOV 的原始位置与摘要保存在 manifest，报告不声称临时目录本身是发行制品。

[首轮定向失败](evidence/project-pipeline-coverage-completion-2026-12-14/first-targeted-failures.log) 保留了设计签收报告被标为无效并升级的问题及补证测试读取旧检查点导致的 BindingMismatch。生产问题通过保留签收报告修复；测试准备改为读取 WorkflowState.checkpoint_directory 指向的真实候选检查点。没有降低断言。修复后的 [定向结果](evidence/project-pipeline-coverage-completion-2026-12-14/targeted-after-fix.log) 和最终固定程序回归均通过。

本次完成源代码及本机测试证据的覆盖率验收。未重新打包或部署桌面程序，未启动收费远端模型，未修改 task-3 的现场状态。
