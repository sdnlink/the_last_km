# T-3 拆解报告恢复与 trival_world 发布核对

本轮修复 Auto Monitor 控制器，使用既有 `retry-report` 续办原任务，没有第二次 `replan-recovery`，没有直接编辑真实检查点、Git 引用、验收脚本或预算。

## 修复

- 共享阶段合同明确准备派单 `delivery_scope=function`、JSON产物路径、实施/验证空产物字段及直接函数契约依赖。开发阶段错误指出任务、字段、预期和实际值。
- 修正报告保存前执行完整开发阶段和派单校验；拒绝时不写事务。合法修正审计保留旧报告、错误及phase-progress，仅释放当前输入的格式阻塞，不清空循环计数或预算。
- 原生 scaffold/function_contracts 可列出200个显式文件，其他阶段仍20；16KiB、路径和只读保护不变。此次现场仍为原提案23个文件，没有增添授权路径。
- 独立Reviewer批准新准备阶段后，原累计9轮不再直接消耗该阶段的首次额度。`preparation_rounds`另按输入、冻结版本、仓库、阶段计数；原`rounds`继续累计，同阶段换候选或产物路径不能重开额度，重复失败上限保留。

所有阶段准备记录保存在本目录，扩展范围分别有addendum和rounds四阶段记录。本会话完成代码审查和本地测试，不冒充独立模型Reviewer。真实000090为原任务实际独立Reviewer调用，其结论只接收拆解提案。

## 为什么原仓库看不到App代码

现场绑定正确：`source_root=/home/skn/code/trival_world`、`source_branch=main`、`auto_merge=true`，工作副本位于原任务 `checkout`，任务分支为 `auto-monitor/cac2fbdc00d7449d-task-3`。

主分支0504950已有T-1的docs/design.md。任务分支5d43fee另有docs/implementation-decisions.md和docs/verification-plan.md，尚无Swift、Xcode或App源码。旧提交标题中出现「接收T-3」不能替代控制器接收与合入回执：本轮检查时accepted仅T-1、T-2。原T-3曾在合入门失败，新准备阶段尚未接收时不得人工快进。

准备源码骨架按原规则暂存任务分支，实际实施通过独立验收和合入检查后，受控发布才更新目标主分支。本轮没有更改这条发布门，也没有把App入口失败改成通过。`each_accepted_assignment_reaches_main_before_the_next_assignment_runs`用真实临时Git仓库核对正常发布路径通过。

## 现场恢复

先在隔离运行目录回放当前报告，发现阶段字段之外还存在Then中文间隔、23文件容量等错误，记录原始失败。随后使用带当前revision的`retry-report`修正字段、补直接依赖和断言格式，保留原始000089。

000090实际Reviewer已accept覆盖计划；控制器保存T-3的`design_document`、`integration_check_ids=[A-10,A-21,git-diff]`、`after_accept=coverage`。之后旧累计验证轮数阻塞被定位并修复；按保存的execute阶段继续，000091实际Worker开始处理当前设计准备。最终现场阶段、调用、接收及发布状态以`receipt.json`记录为准，不能把运行中视为已接收或已合入。

业务checks和五目录collector仍须T-3接收后的coverage实际批准、解析并持久化；报告中的提案不是执行授权。没有Apple工具及设备实测不能宣称App通过。

## 验证

原始检查日志、覆盖回执及原生窗口观察见本目录和receipt.json。覆盖只统计本次四个Rust生产文件增改LLVM DA行，不是分支覆盖、全仓覆盖或App业务验收。原生发行程序沿私有图形库在宿主glibc2.28运行，不使用Docker或替换宿主glibc。没有自动关闭或重启用户的旧窗口。

```sh
cargo test -p auto-monitor-core --lib --test development_sequence --test plan_validation --offline
cargo test -p auto-monitor-core --test plan_coverage --test protocol_reports --offline
cargo test -p auto-monitor-core --test agent_workflow each_accepted_assignment_reaches_main_before_the_next_assignment_runs --offline
cargo clippy -p auto-monitor-core -p auto-monitor-cli -p auto-monitor-web --all-targets --offline -- -D warnings
```

LLVM工具包经本机Rust发行清单的SHA256校验。覆盖采集脚本使用本地实际插桩测试程序、原始profile、LLVM22.1.6导出及当前基线5e1dc44增改范围。源码、测试对象、日志和制品摘要保存在回执中。
