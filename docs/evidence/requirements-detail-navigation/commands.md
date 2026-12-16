# 需求详情导航与交付列表入口

基线为 404f20b，修改只涉及前端、关联浏览器检查及说明。需求入口进入独立工作区页面并提供返回，保留草稿、真实内容和操作；交付数字应用对应状态、清空其他筛选并聚焦列表；审计与版本默认仅摘要，原始记录按需查看。

- `python3 tools/cargo.py build --offline -p auto-monitor-web`：构建共享 HTTP 页面验收入口。
- `AUTO_MONITOR_UI_SCREENSHOTS=/tmp/requirements-pages-ui node --test --test-concurrency=1 web/tests/input-review.spec.mjs web/tests/live-inputs.spec.mjs web/tests/business-history.spec.mjs web/tests/plan-approval-state.spec.mjs web/tests/wait-recovery.spec.mjs`：16 项通过，无跳过。真实后端和本地受控角色，含宽窄窗口的分析重试、队列调整、运行中追加、审批版本、等待恢复及审计归档/恢复/过期拒绝。
- 最后补充分析记录轮询保留和键盘返回焦点后，重建 HTTP 程序，再运行 `input-review.spec.mjs` 与 `delivery-overview.spec.mjs`：4 项通过；后者还检查计数清空组合筛选、焦点落到列表、版本读取失败及刷新、返回入口焦点和原始记录按需读取。
- 初轮原测试仍试图在详情页点击总览中的刷新按钮，或在需求总览直接读取待处理列表，出现选择器等待失败。已按真实页面路径补齐返回/进入步骤，没有放宽业务断言；保留初轮日志。
- Chrome V8 只合并源码与最终文件完全匹配的记录。相对 404f20b 的四个前端模块增改非空源码行命中 61/61；不计测试或 CSS，不代表分支全覆盖，原始部分未命中分支见报告。
- `node tools/verify-desktop-assets.mjs`、`node tools/verify-app-version.mjs --release-tag desktop-v0.4.7`、增改 JS 的 `node --check` 及源码 `git diff --check` 通过。
- `tools/build-desktop.sh`：0.4.7 Linux x86_64 原生目录制品，debug 构建，不使用 Docker；入口配套 libexec 和私有 runtime 使用。原有 AutoMonitor-x86_64.run 未重打包。

原生窗口使用独立 /tmp/requirements-pages-native 状态，由此前本地受控角色测试的两项交付及后续队列复制而来，未触及真实用户任务；截图证明真实桌面视觉入口，业务操作证据来自上述浏览器检查。源码和制品摘要保存在 candidate.json。

原生窗口实际点击“待处理与后续需求”进入队列详情，再点击“返回需求总览”返回，截图分别为 native-queue-detail.png 与 native-requirements-return.png。宿主 glibc 2.28；私有 loader 列出全部核心 GTK/WebKit 动态依赖，退出状态 0 且无缺失库。窗口日志仍含隔离环境的 portal/FUSE、dconf 提示，未影响此次切页观察，未将文件选择器或 portal 功能计入本轮原生观察。

最后整理队列详情时去除未分析补充的重复原文和无点击行为的“查看完整补充”标题，保留单份完整纯文本。重建共享 HTTP 页面后再次运行 input-review.spec.mjs：2 项通过，截图与 V8 覆盖均已更新为最终源码。其余已通过的检查入口、审批、审计事务和筛选代码未改变，沿用匹配范围内的回执。
