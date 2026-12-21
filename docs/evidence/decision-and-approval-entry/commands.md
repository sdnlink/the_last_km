# 执行入口与测量范围

> 历史命令涉及的 `measure-js.mjs`、`native-check.sh` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

- `python3 tools/cargo.py build --offline -p auto-monitor-web`。
- `AUTO_MONITOR_UI_SCREENSHOTS=/tmp/decision-entry-ui node --test --test-concurrency=1 web/tests/wait-recovery.spec.mjs web/tests/plan-approval-state.spec.mjs web/tests/live-inputs.spec.mjs web/tests/input-review.spec.mjs`：14 通过。
- 将决定等待说明替换为长 D01–D12 与环境条件后，`AUTO_MONITOR_UI_SCREENSHOTS=/tmp/decision-entry-ui node --test --test-concurrency=1 --test-name-pattern=decision web/tests/wait-recovery.spec.mjs`：2 通过。
- 新增中英文切换检查后，`AUTO_MONITOR_UI_SCREENSHOTS=/tmp/decision-entry-ui node --test --test-concurrency=1 web/tests/plan-approval-state.spec.mjs`：2 通过。首轮缺少测试路由 console/static/translations.js，保留失败，补齐测试准备后通过。
- V8 在以上定向真实 Chrome 操作期间采集；measure-js.mjs 导出四个增改前端模块的 25/25 非空白字符行命中，排除测试、样式和不匹配当前源码的旧脚本；保留部分行未命中的分支。
- `node --check` 检查四个生产 JS 模块和新增/修改的测试；`node tools/verify-desktop-assets.mjs`；`node tools/verify-app-version.mjs --release-tag desktop-v0.4.7`。
- `tools/build-desktop.sh`；native-check.sh 使用独立 /tmp 项目和状态，通过原生 CLI 准备不运行角色的任务，在 dbus-run-session / Xvfb 中打开最终发行程序，xdotool 选择需求页，ffmpeg 保存实际窗口。窗口图片由人工读取核对，只证明原生页面入口可见，不代替 Chrome 的提交与恢复流程验证。
- 本次不改后端可执行逻辑，未运行 Rust 全量回归。生产源码/文档 git diff --check；原始日志中的框架空白保持原文，不计入源码空白检查通过范围。
