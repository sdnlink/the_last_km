# 派单接收与 coverage 交接修复

> 历史命令涉及的 `measure-coverage.py`、`run-checks.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

基线 `8339883`。用户要求流水线简单、交接平顺。本轮沿既有发布、接收、coverage 和恢复重规划入口修复，没有增加执行配置审批或新的控制接口。

## 实现

- Reviewer 的 `review/accept` 报告可填写 `after_accept=coverage`，派单也可声明相同默认值。报告的非 null 值优先；省略或 `continue` 保持原执行行为。发布前拒绝未知路由及没有剩余派单的 coverage。
- 发布成功后，原接收事务同时保存 accepted、coverage 阶段、绑定的交接回执及剩余计划提案。提案保留未接收派单的编号和依赖、冻结规格及原验收脚本；不重跑已接收 Worker，不改预算。coverage 仍经独立 Reviewer 接收或退回，不绕过开发阶段与业务验收。
- 普通任务在裁判要求重排后，若规划修正耗尽并保存当前输入版本的明确停滞，也可使用原 `replan-recovery` 入口。活动任务、旧版本、无阻塞及其他阶段不因此开放。原事务继续保存修正要求、审计和累计用量。
- 已冻结的同输入、同规格重规划，先经过原完整规格和脚本校验，再保存 `freeze_draft` 准备的 `PlanAssignments` 状态，不把已完成的候选送回初始红灯。首次或新版本保留原 SpecCheck。`live-frozen-baseline-loop.json` 保存真实任务的 A-10 已成功却被重新要求失败的原始回执；新增真实运行测试覆盖该恢复路径及版本、预算保持。

`stages/` 保存主修复的四阶段产物；`recovery-stages/`、`frozen-plan-stages/` 分别保存现场发现恢复入口和同版本基线续接缺口后的四阶段补充产物。`stage-reviews.json` 记录实际独立 Reviewer 接收与摘要。

## 候选与验证

最终候选使用 `/tmp/acceptance-coverage-handoff-candidate`，源码、测试与文档摘要见 `candidate-files.json`。两处预存解析修改保留在原工作区；本轮只纳入 `after_accept` 所需片段，未纳入预存 `execution_configuration` 和 `integration_check_ids` 片段。`preexisting.json`、`preexisting.patch` 保存原始边界。

真实 Session 集成测试分别验证报告选择和派单默认值：第4次角色调用后，BUILD 已实际发布并保存 coverage；关闭并重开任务后，依次执行 coverage、最终只读验证 Worker 和 Reviewer，第7次完成，BUILD 没有重做或重复接收。另一项测试确认最终派单误选 coverage 时，发布前拒绝且保留上一项交付。恢复入口测试覆盖三种规划阶段、旧输入、活动任务、无阻塞、原计数和审计事务。原生开发阶段回归验证严格准备顺序未被放宽。

`run-checks.py` 使用 Cargo JSON 中的实际测试程序；`measure-coverage.py` 将 LLVM 原始行命中映射到本轮七个 Rust 生产文件相对基线的增改行，不计测试、文档、JSON 或无关预存片段。实际数量、退出状态、源码与测试程序摘要、原始 profile 摘要见 `coverage-inputs.json`、`coverage.json` 和各日志。ignored 项是父测试单独启动的辅助进程入口，不作为业务通过数。

早期集成失败日志保留：测试交付文本却沿用默认代码任务类型，被真实开发阶段门拒绝；随后测试误将持久化交接回执视为角色筛选后的 receipt。测试准备和断言已按实际入口修正，仍分别核对真实磁盘回执、剩余提案与已发布交付，未放宽产品门禁。

## 原生入口与现场

桌面核心从同一候选构建，沿已有发布工具原子更新 `dist/native/linux-x86_64/libexec/auto-monitor-desktop-core`，保留私有运行库及启动器。构建不使用 Docker；宿主 glibc 2.28，实际目录入口 `--help` 和私有 loader 依赖解析日志一并保留。此项没有声称完成图形交互或 iOS App 验收。

原“大富翁运动”任务 `task-3` 使用同候选 CLI 恢复。第63次 Reviewer 已识别支持的交接路由，不再等待额外配置；历史 Plan 报告遗漏原冻结规格或验收脚本后，按原门禁拒绝。现场后续通过原恢复入口处理，最新结果另存 `live-result.json`；原始角色报告仍留在任务自己的 turns 目录。保留 T-1、T-2、原候选、失败历史和累计预算，不手工改写 accepted 或伪造 App 完成。

重现入口：

```sh
RUSTFLAGS='-C instrument-coverage' python3 tools/cargo.py test --offline --target-dir /tmp/auto-monitor-codex-coverage/target -p auto-monitor-core --lib --test agent_workflow --test role_routing --test protocol_reports --test plan_validation --test plan_coverage --test development_sequence --no-run --message-format=json > /tmp/acceptance-handoff-build.jsonl
python3.12 docs/evidence/acceptance-coverage-handoff-2026-12-17/run-checks.py
python3.12 docs/evidence/acceptance-coverage-handoff-2026-12-17/measure-coverage.py
```

脚本中的 LLVM、构建目录和候选目录属于本次验证环境，不是应用运行配置。最终回执以实际日志及摘要为准。

续接会话已重新汇总同一候选的实际 LLVM profile，七个生产文件的增改可执行行命中 61/61。八组检查共 188 项通过、3 项辅助进程入口 ignored；`final-review.json` 保存独立 Reviewer 结论及逐组计数。最后一次修正测试准备后，`candidate-files.json` 的测试源码摘要已同步，生产源码和实际测试程序摘要核对一致。
