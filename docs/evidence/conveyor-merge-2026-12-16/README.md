# 第五轮：合并验证的受阻、等待和格式停止

> 历史命令涉及的 `measure-python.py` 和 `final/measure-python.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

本轮基于 `84fb83e`，仅修改 Python `main_merge_flow.py`、`protocol_pipeline.py` 和对应回归、说明。预存 Rust 修改继续保留。测试使用受控角色子进程、临时 Git 仓库及本地 worktree，没有调用真实模型、恢复用户已停止任务、更新远程分支或发布应用。

冻结验收范围：

- AC1：合并 Worker 的 replan 必须先交 Referee，没有 Referee 时保存等待，重启不回到 Worker 或规划。调用期间收到用户补充也不能绕过仲裁。
- AC2：合并 Worker 的 wait 不进入 Reviewer，不更新目标分支；submit 才能进入审核。
- AC3：Referee retry_worker 返回同一个合并候选；retry_reviewer 不能用旧实施 submit 掩盖当前合并 Worker 的 replan。Referee wait 保存 recover 恢复阶段，重启继续仲裁。
- AC4：合并报告最多修正两次，耗尽后重启不获得新机会。旧检查点缺少 format_stage 时按原合并恢复阶段识别，丢失原阶段则保持人工处理。已捕获的同阶段、同轮次合法报告可以恢复；非法报告仍拒收。
- AC5：精确合并、正常返工、审查累计、预算与暂停恢复、主分支变更、源工作区未提交修改和已有发布事务保持原约束。
- AC6：用户补充不被旧成果验收覆盖；旧成果合并登记后，新要求仍返回规划，不直接标记整份任务完成。

新增测试保留原有目标 ref、代码内容、源码只读、调用次数及发布幂等断言。`test_readonly_merge_worker_can_request_implementation_repair_and_remerge` 改为显式配置 Referee，并在实际源码修复前接收 replan 裁决；旧测试原先直接从 Worker 跳规划。

`amendment-routing.initial.log` 记录了并发补充时绕过仲裁：模拟只提供原规划和源码审核两份 Reviewer 回应，非法进入规划会耗尽回应队列，表现为 IndexError。修正路由优先级后，`amendment-expectation.initial.log` 又揭示测试错误期待“旧成果交付即可 done”；现在明确提供新增要求的规划/裁决等待，断言旧派单已接收且整份任务 action_required，没有放宽原分支代码或调用边界。最终单项通过见 `amendment-final.log`。

最终覆盖率只采用 `final/python-coverage.json`：8 项实际定向回归均通过，两个生产文件的本轮增改可执行行命中 **33/33**（main_merge_flow.py 10/10，protocol_pipeline.py 23/23），采集前后源码摘要一致。没有将测试文件或字符串中的非执行行计入，不声明全仓覆盖率。复现：`python3.12 docs/evidence/conveyor-merge-2026-12-16/final/measure-python.py`。

根目录的首次完整采集和 final 中 before-amendment 记录保留历史现场：采集过程中完善了阶段丢失与并发输入行为，旧采集的源码已变化或断言尚未完成，不能作为最终候选通过证据。最终源码及差异位于 final/python-inputs.json、final/python-source.patch。

严格入口、统一 submit_result、全部后端的工具/凭据隔离、全程写路径 allowlist、封闭状态表与 Python 控制器独立检查仍未完成；本轮不是完整严格传送带交付。

最终未插桩的四模块回归 **120 项通过，0 失败、0 跳过**，原始输出见 `final/regression.log`。8 项 trace 测试属于这 120 项的子集，不叠加成 128 项。Rust 本轮未改动，未重复执行 Rust 构建或覆盖率采集。
