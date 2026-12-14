# 历史任务评测

离线重放已保存角色报告的当前协议校验，并逐个核对交付提交、候选树和原始执行证据。命令不启动 Session，不写原任务，不调用模型，不执行报告中的命令；可在应用持有数据目录锁时读取稳定的历史任务。

```sh
auto-monitor-cli history-evaluate --data-dir /absolute/data --task task-2 > /tmp/task-2-evaluation.json
```

任务编号仅允许 1–64 个 ASCII 字母、数字、下划线和短横线。输入为 `<data-dir>/native-runs/<id>` 内的 `workflow.json`、`turns/*/context.json` 和 `report.json`，以及其中引用的现存 Git 对象及原始产物。Web/桌面还提供 `POST /api/tasks/<id>/history-evaluate`，正文 `{}`；已有 CLI `tasks history-evaluate` 适用于未被控制台占用的数据目录。

| 响应 | 含义 |
| --- | --- |
| `mode`、`fresh_execution` | 固定为 `offline_history_evaluation`、`false`，表示没有重新运行原测试。 |
| `workflow_sha256` | 被评测工作流的原始摘要，用于标识样本。 |
| `measured_turns`、`valid_reports`、`invalid_reports`、`unmeasured_turns` | 已保存轮次、当前协议合法报告、协议拒绝报告、缺少捕获或不支持阶段的轮次。 |
| `turns` | 各轮阶段、格式修正标记、报告及上下文摘要、解析结论。格式不合法是被保留的真实观察，不代表任务最终失败。 |
| `deliveries` | 各项交付的提交与树是否相符、是否已进入原分支、原记录的 `merged` 和 `available`，以及逐项检查证据状态。 |
| `candidate_receipt`、`original_intact`、`evidence_intact` | 是否存在同仓库、同候选、同执行结果的保存回执；全部原始产物是否仍完整；原始产物或合法封存副本能否按保存摘要复核。缺失且没有合法副本的证据不能按通过计入。 |

历史报告通过校验，只能证明其协议和绑定满足当前解析器，不能替代嵌套任务合同、需求正确性或新的业务验收。已封存且原路径清理的证据保留 `original_intact=false`，通过既有封存记录和摘要核对后可返回 `evidence_intact=true`，不据此改写历史验收结论。评测期间工作流发生保存变更时拒绝混合结果，请等待状态稳定后重试。报告不会输出原始提示、业务总结或命令内容，保留协议错误和摘要供定位。

评测结果可以比较修复前后对同一保存样本的协议接收情况，以及“已验收”和“已合入”是否一致。该入口不自动将旧任务升级到新的严格策略，也不为旧候选补写覆盖率或验收引用。样本数量、历史采集范围和未执行的新检查必须随评测回执注明。

## RustDB 现场样本

2026-12-14 使用只读入口评测现存 `/home/skn/.local/share/auto-monitor/native/native-runs/task-2`，对应项目 `/home/skn/code/rust_db`。保存 [完整结构化结果](history-evaluation-rustdb.json)，其中包含每轮报告和上下文摘要，未复制原提示或原命令。

35 轮报告全部有捕获：31 份通过当前协议解析，4 份原始报告为空或不完整，均被拒绝。T1、T2、T3 的提交 `71e0aec6a60439c39175149c6dc42650c2b6e35d` 与候选树 `1ca8ca73cd01ee2288b3ab2d20fdaadca5c75cef` 一致，三项均未进入原 `main`；这与各项保存的 `merged=false` 一致。三项共 22 条检查都有同候选回执，全部原始产物引用和摘要仍完整。

这是一个任务的历史协议及证据评测，不是 35 个独立业务任务，也没有重新运行 RustDB 测试。当前严格策略所要求的增量覆盖率和逐条 `acceptance_evidence` 不追溯补写，不能据此声称该历史任务已经满足新策略。
