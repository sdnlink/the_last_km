# 实际检查入口

- `python3 tools/cargo.py test --offline -p auto-monitor-core --test agent_workflow removed_master`。
- 首轮测试准备尝试启动已成功任务，Session 正确返回“任务没有待执行模块”；改为直接恢复原 done 检查点，保留返回 Complete、调用计数和报告不变的断言。原始失败保留。
- 覆盖采集：同一命令添加 `RUSTFLAGS='-C instrument-coverage' LLVM_PROFILE_FILE='/tmp/removed-master-coverage/profiles/%p-%m.profraw'`，`--target-dir /tmp/auto-monitor-codex-coverage/target`。LLVM 导出当前 agent_workflow 可执行文件，按本次 git diff 新增生产行 DA 命中计算，排除测试代码；31/31，不代表分支全覆盖。
- 相关发布回归：当前集成测试可执行文件分别运行 each_accepted_assignment_reaches_main_before_the_next_assignment_runs、main_publication_preserves_other_branches_and_waits_for_dirty_or_occupied_checkouts、pre_repository_checkpoints_resume_without_resetting_calls_or_recreating_tasks、git_ref_lock_failure_preserves_the_publish_intent_and_resumes_the_same_review。
- `python3 tools/cargo.py clippy --offline -p auto-monitor-core --lib -- -D warnings`、`node tools/verify-app-version.mjs --release-tag desktop-v0.4.7`、生产源码和文档 `git diff --check`；日志保留框架原始空白。
- `tools/build-desktop.sh`，`AUTO_MONITOR_NATIVE_EVIDENCE_DIR=/tmp/removed-master-native tools/verify-desktop-native.sh`；原生窗口检查仅验证命令任务创建、运行和日志，不代替恢复业务回归。
- 现场只读对照后，停止态备份 workflow，再原子替换两处分支登记；通过 `target/debug/auto-monitor-cli continue --data-dir /home/skn/.local/share/auto-monitor/native --task task-3` 发出恢复请求。当前旧进程消费请求，现场 actual main、phase plan、calls 28，后续需求继续规划，历史交付保留。
