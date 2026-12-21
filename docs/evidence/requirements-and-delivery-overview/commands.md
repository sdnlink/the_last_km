# 执行命令与范围

> 历史命令涉及的 `measure-js.mjs` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

## 后端和增改行

- `python3 tools/cargo.py test --offline -p auto-monitor-core --test agent_workflow business_`：4 通过，覆盖交付状态、只读结果、产物去重/成功状态/工作副本边界，以及原 Git 结论与审计事务。
- 相同命令用 `RUSTFLAGS='-C instrument-coverage' LLVM_PROFILE_FILE='/tmp/delivery-layout-coverage/profiles/%p-%m.profraw'`，目标 `/tmp/auto-monitor-codex-coverage/target`。LLVM 从当前 agent_workflow 测试程序导出 DA 数据，本次 Rust 生产增改行 10/10；不计测试代码。
- `python3 tools/cargo.py clippy --offline -p auto-monitor-core -p auto-monitor-web --lib --bins -- -D warnings`。

## 页面行为

- `AUTO_MONITOR_UI_SCREENSHOTS=/tmp/delivery-layout-ui node --test --test-concurrency=1 web/tests/business-history.spec.mjs web/tests/delivery-overview.spec.mjs`：最终 4 通过。
- 附加回归 `assignment-records.spec.mjs`、`workspace.spec.mjs`、`live-inputs.spec.mjs` 分批通过，保留相应日志；交付 Git 详情、审计归档/恢复/过期拒绝、输入收起草稿保留、其他工作区预览保持原行为。
- `AUTO_MONITOR_UI_SCREENSHOTS=/tmp/requirements-layout-ui node --test --test-concurrency=1 web/tests/input-review.spec.mjs web/tests/live-inputs.spec.mjs web/tests/wait-recovery.spec.mjs`：最终 12 通过。
- 方案状态与版本绑定复用 `plan-approval-state.spec.mjs` 的双宽度结果；改动只涉及其外观分组，未改变审批接口。
- 最后原文摘要样式收紧后，再运行 `input-review.spec.mjs`：2 通过，截图为最后样式。
- 初始卡片测试选择器同时命中正文与隐藏详情中的“计划交付”标题，改为在 delivery-output 内断言，未删除行为断言；原始失败保留。
- Chrome V8 按实际操作采集当前四个模块的增改源码行，130/130 非空白字符行命中，排除测试和 CSS；部分行保留未命中分支，不宣称分支全覆盖。measure-js.mjs 只合并与当前文件内容一致的脚本。

## 原生制品与静态检查

- `tools/build-desktop.sh` 生成 0.4.7 最终 Linux 原生发行程序，不使用 Docker；运行库为应用私有。
- 窗口检查使用独立 `/tmp/delivery-layout-native`：受控本地 Node 角色通过实际工作流交付两项设计任务，随后排入两条未来需求，不调用远程模型。普通发行程序在 dbus-run-session/Xvfb 中打开，xdotool 切换交付和需求页、调整窗口，ffmpeg 保存实景截图；只有视觉入口核对，不把截图当成原生 UI 全流程验收。
- `node tools/verify-desktop-assets.mjs`；`node tools/verify-app-version.mjs --release-tag desktop-v0.4.7`；增改生产和测试 JS 使用 `node --check`。
- 源码/文档 `git diff --check`。原始日志保留框架空白，不计入源码空白检查通过范围。

## 中断后的收尾核对

原会话在保存证据时因上游上下文压缩请求失败停止；最后一次窗口检查随后以退出状态 0 完成。恢复时未改动生产代码，重新执行当前源码匹配的 V8 合并与 LLVM 覆盖统计，仍分别为 130/130、10/10；资源清单、版本及源码空白检查通过。

最终原生截图为 `native-delivery.png`、`native-requirements.png`，窗口编号和宿主 glibc 2.28 分别保存于 `native-window-result.txt`、`host-glibc.txt`。使用应用私有 loader 的 `--library-path ... --list libexec/auto-monitor-desktop-core` 核对 GTK、WebKit 及全部核心动态依赖，退出状态 0，无缺失库，见 `native-libraries.log`。原生窗口日志包含隔离环境的 portal/FUSE 和 dconf 提示，未影响这次窗口与切页观察；文件选择器及 portal 功能不在本轮观察范围。

`candidate.json` 绑定基线、最终修改文件及制品 SHA-256。本次交付入口为 `dist/native/linux-x86_64/auto-monitor-desktop`，配套 `libexec/` 与 `runtime/` 一起使用，构建配置为 debug。目录中原有的 `AutoMonitor-x86_64.run` 未重打包，不属于本次制品。未修改真实用户任务记录，未推送远程。
