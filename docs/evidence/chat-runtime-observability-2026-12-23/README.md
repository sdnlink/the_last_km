# 持续对话、弹窗与原生绘制验收（2026-12-23）

## 范围与候选

实现具体错误回传、运行时续发、单任务持久队列与跨任务并行、实际工具步骤、统一执行和人工对话页面、右对齐菜单、移除独立 AI 标识与人工报告修正表单、方形复选框、动态弹窗点击外部关闭，以及移除持续装饰动画。未修改 task-4 的业务候选、次数、预算或宿主 GTK 设置。

源码文件摘要见 candidate-files.json，分阶段设计和契约见 ../../design/chat-runtime-observability/。独立审核保留原始回执，包括未通过记录及后续补证；不存在通过重置失败记录推进任务的操作。

## 行为证据

| 检查 | 实际结果 | 回执 |
| --- | --- | --- |
| Rust core 单元测试 | 184 通过、11 忽略 | units-delivery.log |
| 对话、MCP、重试及故障恢复集成 | 12 通过、158 过滤 | integration-delivery.log |
| 刷新及布局单元测试 | 7 通过 | frontend-units.log |
| Chrome 1100px / 390px 运行时交互 | 2 通过 | browser-runtime-matching3.log |
| Chrome 增量渲染 1100px / 390px | 2 通过 | browser-matching.log 中 rendering 两项 |
| 原生 WebKit 创建任务、快捷运行、持久化及输出 | /bin/pwd 退出 0，任务与模块 Succeeded，输出 /tmp | native-valid-task.json、native-valid-stdout.log、finished.png |
| 单文件复制到项目外独立缓存启动、同样创建执行 | 同上 | native-standalone-task.json、native-standalone-stdout.log、standalone-finished.png |

browser-matching.log 整批为 2 通过、2 失败：新增测试把 executionDashboard 返回对象当作 DOM，修正为 dashboard.panel 后由 matching3 两项复测通过。此前 native-window.log 创建失败保留；补测调整键盘输入节奏、避免 shell 吞 JSON 引号后使用无参数 /bin/pwd 完成实际入口验证，不能把原失败直接归因产品。

原生检查脚本 native-ui-valid.sh / native-ui-standalone.sh 操作真实 GUI，不使用 HTTP 代替原生创建。单文件从 /tmp 启动的 shell 调用记录保存在会话，脚本未单独记录启动 cwd；任务 cwd 明确为 /tmp，不能用其输出推断应用 cwd。门户/FUSE/dconf 警告仍保留，但未阻止这两个操作成功。

## 覆盖率与边界

Rust 以 instrument-coverage 编译，相同最终二进制在独立 profiles-delivery 目录采集，LLVM 合并与导出无 profile 不匹配警告。coverage-binaries.json 绑定测试二进制；delivery.lcov.gz 为原始导出。export-delivery.py 将 Git 增改行与 LLVM 可执行行交集测量，仅排除 cfg(test) 的测试模块；此前脚本只识别名为 tests 的模块，错误包含了 prompt_tests，已修正口径，未排除生产分支。

生产增改行实测：agent_turn 26/26、chat_output 37/37、console_session 137/137、input_review 14/14、monitor_diagnosis 42/42，共 256/256。JS 使用 V8 实际 source 与当前文件完全一致的样本，覆盖开始于导航前并在重载前保存；app 14/14、layout 30/30、supervision 35/35、workspace 5/5、task-management 1/1，共 85/85。脚本、摘要及完整 LCOV 保留；这不是全仓覆盖率，也不宣称 100% 分支覆盖或全业务迁移通过。

取消保存失败的权限注入仅在当前 Linux 非 root 环境有效；其他权限模型仍需对应测试准备。状态存储损坏用例只证明读取失败回执保留，未生成实际 task_operations，不代表任意业务动作的故障注入。重开测试是已落盘 queued 的干净重开恢复，未强杀模型或未知副作用。

## 原生制品与性能

Linux x86_64 原生包为 dist/native/linux-x86_64/AutoMonitor-x86_64.run，SHA-256 587bb4595095ffa3e4f4a624314c260c3bfb999038e1254cfe73b82a669c8fb3。构建记录 desktop-build.log；复制包的摘要与原包相同。原生包构建后仅新增测试及文档，生产可执行文本没有变化。

便携入口要求 GLIBC_2.2.5，core 使用应用私有 glibc 2.34，未替换宿主 glibc；当前检查环境 getconf 为 glibc 2.28（standalone-glibc.txt）。包复制到 /tmp、独立缓存、PATH=/usr/bin:/bin 的原生 GUI 冒烟通过，支持本机不依赖 Python/Conda 工具或项目构建目录启动；不能推广为所有发行版或全量迁移验收。运行库内部历史目录名称不代表依赖宿主 Conda。

本机 Xvfb 1280×900、sleep 任务、每次约 10 秒采样，默认 GTK 配置的原版两次 Xvfb 为 31.87%/29.26%，候选为 0.00%/0.00%；候选 WebKitWebProcess 为 1.10%/0.70%，应用为 2.00%/1.50%。见 x11-*.json，脚本和采样方法随附。此前禁 GTK 动画仅为对照，最终采样已撤销该设置。0.00% 受时长和精度限制，不能理解为永远零开销。未取得候选在宿主 Xorg 同负载前后采样，保留此项，不宣称全面修复。

## 复测与恢复

构建：AUTO_MONITOR_BUILD_GIT 指向兼容基线 Git，再执行 tools/build-desktop-portable.sh。测试：RUSTFLAGS='-C instrument-coverage' 经 tools/cargo.py test --locked --offline -p auto-monitor-core --lib --test agent_workflow --no-run；执行最终 lib 全部非忽略测试，以及 integration 的 chat_、mcp_roles_complete、bounded_transport_recovery、transport_retry_limit 过滤集合。前端使用 node --test web/tests/chat-runtime.spec.mjs web/tests/chat-rendering.spec.mjs，PLAYWRIGHT_MODULE 指向本机 Playwright，AUTO_MONITOR_UI_COVERAGE 指向独立输出目录。

现有业务任务未重启或迁移。应用更新后从原数据目录打开，先查看原失败、日志与队列状态，再通过正式任务菜单或对话续接。排队消息保留，未完成分析需以新消息 ID 重试；未知任务操作保留 pending，核对实际结果后再操作。
