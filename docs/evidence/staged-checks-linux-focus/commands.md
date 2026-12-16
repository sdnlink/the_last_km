# 分阶段检查、保存候选恢复与后台窗口

基线：87d5f7d。仅修改 Auto Monitor，不写入大富翁运动项目或其真实任务记录。

## 流水线验证

- `python3 tools/cargo.py test --offline -p auto-monitor-core --lib` 及插桩复验：100 通过、1 个子进程辅助入口跳过。保存候选场景从旧 Execute 检查失败恢复，实际重新运行本阶段断言，进入 Review 前停止，断言没有新增模型调用。最终验收仍会因缺 App 源码失败，添加测试源码后通过；阶段外的覆盖检查仍会因缺受控采集器阻断。
- `python3 tools/cargo.py test --offline -p auto-monitor-core --test role_routing`：3 通过、1 个子进程辅助入口跳过。结构化 Worker 的 replan 转入 Plan，原 spec、任务、已接收状态和预算保留。
- `python3 tools/cargo.py test --offline -p auto-monitor-core --test structured_workflow -- --test-threads=2`：19 通过、3 跳过。跳过项分别为角色子进程入口、要求真实 LLVM 13 的原生覆盖检查和项目策略检查；没有把它们算作通过。
- 初轮把 function 派单也按声明检查缩小，破坏了既有单步重构与合入回归测试。修正为仅对声明非空检查的 module 里程碑分阶段，保留 function 和显式全局回归规则，原有断言未放宽。原始失败保留。新增测试准备中错误使用 sh 和非 A- 编号，修正为项目已有 posix/A- 结构；原始失败保留。
- 覆盖构建第一次并行执行在编译时以 SIGTERM（143）终止，日志未给出进一步原因。改为单构建作业后完成全套插桩检查，不将中断算作测试通过。

## 前端与原生窗口

- `AUTO_MONITOR_UI_COVERAGE=/tmp/staged-focus-ui node --test --test-concurrency=1 web/tests/refresh-efficiency.spec.mjs`：5 通过。真实后端进程；原生传输桥在 Chrome 中经 HTTP 模拟，document.hidden 保持 false，仅改变焦点，断言遮挡期间无任务 DOM 改动、无任务/日志轮询，后台任务仍完成，返回后立即补齐且输出不重复。此项不冒充真实 WebView 观察。
- `node --test web/tests/task-refresh.spec.mjs`：3 通过，包括焦点轮询的失败重试、失焦暂停和停止后移除监听。
- `tools/build-desktop.sh`：Linux x86_64 原生 0.4.7 debug 目录制品，保留私有运行库，不使用 Docker。原有 .run 安装包未重打包。
- `/tmp/staged-focus-native-long/occlusion.sh`：真实发行程序在隔离 Xvfb 中运行本地 Node 命令；另一个 X11 窗口完全遮挡，45 秒、450 帧的画面摘要全部相同，遮挡窗口前后保持焦点，后台命令确实写出 finished，返回后显示完成。录像保存在 artifacts/staged-checks-linux-focus/covered.mkv（不纳入 Git），摘要与帧记录随本回执保存。窗口日志包含隔离环境的 portal/FUSE、dconf 提示，未影响本轮观察。
- 宿主 glibc 2.28，私有 loader 对 GTK/WebKit 等核心动态依赖解析成功。适用范围为当前 Linux 原生目录制品，不宣称所有真实 GPU/合成器或 Wayland 均已验证。

源码/制品绑定、覆盖报告与检查日志分别保存；行命中不代表分支全覆盖。

## 最终覆盖及静态检查

Rust 测量使用 `CARGO_BUILD_JOBS=1 RUSTFLAGS='-C instrument-coverage' LLVM_PROFILE_FILE='/tmp/staged-focus-coverage/profiles/%p-%m.profraw' python3 tools/cargo.py test --offline --target-dir /tmp/auto-monitor-codex-coverage/target -p auto-monitor-core --lib --test structured_workflow --test role_routing -- --test-threads=1`。针对保留历史空检查范围的分支补跑 staged_checks_preserve_final；原始三个测试程序通过 LLVM 合并/导出，仅统计相对基线改动的生产源码 DA 行。agent_turn.rs 仅改提示字符串，没有新增独立 DA 行，真实结构化角色流程执行了生成提示入口。

前端用 Chrome V8 对源码完全一致的 app.js/transport.js 记录合并，增改源码行命中 11/11，不计测试文件。`node --check`、`node tools/verify-desktop-assets.mjs`、`node tools/verify-app-version.mjs --release-tag desktop-v0.4.7`、`python3 tools/cargo.py clippy --offline -p auto-monitor-core -p auto-monitor-web --lib --bins -- -D warnings` 和源码 `git diff --check` 通过。

Rust 增改生产源码可执行 DA 行最终命中 61/61，缺失 0；前端增改源码行命中 11/11。5 个跳过项由 3 个角色/子进程辅助入口与 2 个需 LLVM 13 的原生覆盖场景组成。
