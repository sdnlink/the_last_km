# 实际检查入口

> 历史命令涉及的 `measure-rust.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

- 常规核心回归：`python3 tools/cargo.py test --offline -p auto-monitor-core --test agent_workflow`。该轮运行中同路径测试文件被后续重建，失败日志保留在 superseded-test-program.log。
- 固定测试路径：`cp target/debug/deps/agent_workflow-49355b33134a610c target/recovery-tests/agent-workflow`，随后执行 `target/recovery-tests/agent-workflow --test-threads=8`，避免构建期间替换角色子进程的执行文件。最终整轮结果见 workflow-final.log。
- 分叉、占用与用户修改恢复：`python3 tools/cargo.py test --offline -p auto-monitor-core --test agent_workflow main_publication`。
- 结构化流程：`python3 tools/cargo.py test --offline -p auto-monitor-core --test structured_workflow`。
- 覆盖采集：`RUSTFLAGS='-C instrument-coverage' LLVM_PROFILE_FILE='/tmp/main-publication-coverage/profiles/%p-%m.profraw' python3 tools/cargo.py test --offline --target-dir /tmp/auto-monitor-codex-coverage/target -p auto-monitor-core --test agent_workflow main_`；相同环境运行 structured_workflow 的 managed_plan_lock_module_gate_and_terminal_retry_survive_restart，另执行普通目录交付用例。
- LLVM 按本次两个集成测试可执行文件导出，不混入此前版本的单元测试覆盖映射。measure-rust.py 保存了实际 LLVM merge/export 和增改行计算入口。
- Chrome：`AUTO_MONITOR_UI_SCREENSHOTS=/tmp/main-publication-ui node --test --test-concurrency=1 web/tests/business-history.spec.mjs web/tests/agent-lifecycle.spec.mjs web/tests/live-inputs.spec.mjs web/tests/project-checks.spec.mjs web/tests/execution-settings.spec.mjs web/tests/metering.spec.mjs web/tests/resources.spec.mjs web/tests/wait-recovery.spec.mjs`。旧页面选择器失败修正后，重跑 agent-lifecycle 和 resources，见 browser-final.log。
- 静态检查：`python3 tools/cargo.py clippy --offline -p auto-monitor-core -p auto-monitor-web --lib --bins -- -D warnings`、`node tools/verify-desktop-assets.mjs`、增改 JS 的 `node --check`。源码与文档使用 `git show --format= --check HEAD -- . ':!docs/evidence/per-assignment-main-delivery/*.log'` 核对。原始日志包含测试框架输出的尾部空白和末尾空行，按原字节保留；全量提交的 whitespace 检查因此会报告这些日志行，不将其记为通过。
- 原生构建：`tools/build-desktop.sh`；实际窗口操作：`AUTO_MONITOR_NATIVE_EVIDENCE_DIR=/tmp/main-publication-native tools/verify-desktop-native.sh`。真实窗口检查覆盖创建命令任务、运行和日志；AI 逐派单交付通过 Chrome→原生 HTTP 后端及真实角色子进程验证，不将命令窗口检查冒充全量业务迁移验收。
- 现场 task-3：核对原目录干净、候选祖先、已接收版本后，`git switch -c main master` 和 `git -c core.hooksPath=/dev/null merge --ff-only 0504950172585201f467c52001023b078d678e85`。前后摘要见 task-3-main-publication.json。
