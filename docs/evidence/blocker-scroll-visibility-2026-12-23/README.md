# 错误提示与消息区滚动修复（2026-12-23）

用户要求：恢复失败任务顶部错误说明，并修复执行记录与人工对话页面的上下滚轮。基线为 3f2b4fa；当前候选文件与发行包摘要见 candidate-files.json。

## 原因与实现

独立测试任务复现共享 feed 为 flex、错误区默认允许收缩，35 条历史时错误区 clientHeight 20、scrollHeight 176，按钮位于可见边界之外。复现日志 reproduce.log、before.png；完整入口高度链 wheel4.log/wheel5.log。普通结论区在基线也能上下滚动，不将用户问题夸大为所有滚轮失效；旧过程/raw 坐标在视口外的测量仅作布局证据。

共享 feed 内 header/blocker 不收缩，长错误保留限高局部滚动；过程和 raw-body 改自然高度和静态定位，保留一个主滚动区。followLatest 的可选 scrollTarget 默认原 target；聊天 history 挂载后仅当前选择的跟随器可写 feed。入队及帧执行均重新解析，非当前跟随器和旧帧不能抢写。原内容观察、显式暂停、checkbox、dispose 均保留，不增轮询或依赖。

四阶段产物见 docs/design/blocker-scroll-visibility，各阶段独立审核回执保存在本目录。修改范围仅 web/log-ui.js、web/workspace-ui.js、web/style.css 和新增回归测试；不修改后台业务、任务预算或用户现场数据。

## 验证范围与限制

本次测试使用原生 HTTP 服务和真实页面，创建隔离任务后拦截 GET 注入错误/历史用于布局测试；历史不代表角色真实交付。Chrome wheel 前核对目标/feed/viewport 交集及 elementFromPoint 归属。宽 1100×850、窄 390×650、矮 1100×560，覆盖结论、人工回复、过程、raw 双向 wheel，错误局部滚动及上下边界、日志入口与焦点、长短错误、错误解除/重现、无横溢。窄屏短错误也可能需局部滚动，未承诺一次显示全部错误。Chrome 对一个手势的滚动链会锁定内层，错误到边界后测试用后续独立 wheel 核对主区继续滚动，最多两次；原失败日志保留在临时执行目录。

共享控制权测试涵盖注册后挂 history、显式暂停/恢复、手动 scroll 状态、结论与过程反向新增、旧 rAF 与切换交错、null 目标重解析及 dispose。不相关普通容器事件隔离不扩大为两个完整任务并发验证。非共享命令任务通过实际 Ctrl+Enter 启动，三视图保留 grid 与内层双向 wheel。旧 followLatest 默认选项、嵌套 checkbox 仍有回归。

草稿和阅读位置验证限同任务页面操作及既有会话行为；完整浏览器 reload 原先即不持久化未发送草稿，本修复不增加该能力。刷新检查任务/错误恢复，聊天消息刷新沿 chat-runtime 回归；不宣称所有阅读位置跨浏览器重载持久化。切换会话语义未新增或改变。

原生测试在本机私有 WebKitGTK/Tauri、Xvfb 1040×720 窗口、默认 GTK 配置下执行。native-top/down/up.png 对照证明主区实际双向滚轮；native-error-local.png 证明错误区内部能滚到日志按钮；native-follow-bottom.png 显示跟随定位尾部，native-manual-top.png 显示手动返回。固定坐标原生截图不能替代 Chrome 的 DOM 命中/全部断言，不宣称覆盖所有宿主桌面环境。

旧冻结测试 execution-log-tabs.spec.mjs 两个尺寸均在不存在的“运行任务”按钮处超时，未到后续流式跟随断言；原失败保留 regression.log。按钮此前已移入菜单，后续互斥 pane 断言与此前统一消息流需求也有静态冲突。本次不删除/弱化旧测试；该旧集合仍未通过，新命令 grid/默认跟随回归不冒充其完整流式追加与菜单键盘序列通过。此项按测试异议保留，不能宣称全仓回归绿色。

## 构建与复现

- Web：python3 tools/cargo.py build --locked --offline -p auto-monitor-web。
- 前端：PLAYWRIGHT_MODULE 指向本机 playwright-core，AUTO_MONITOR_UI_COVERAGE 指向独立目录，分批 node --test --test-concurrency=1 web/tests/blocker-scroll.spec.mjs；node --test --test-concurrency=1 web/tests/chat-runtime.spec.mjs web/tests/chat-rendering.spec.mjs。合并尝试 all-final 在四个已通过用例之后被进程时限终止（退出143），完整结束回执以分批执行为准。
- 原生：AUTO_MONITOR_BUILD_GIT 指向兼容基线的 Git，tools/build-desktop-portable.sh；构建完成发行包 dist/native/linux-x86_64/AutoMonitor-x86_64.run。
- 发行包 SHA-256：b6039b87b7eb8058241498b8ba84e7f9223ded27044c0ec914c491501850bed1。
- 宿主 glibc 2.28，启动器最高符号 GLIBC_2.2.5；沿原私有运行库，不更换宿主库。原生脚本使用隔离 XDG 目录与独立任务数据，不接触现场 task-4。

脚本覆盖率按当前源码逐字相等、JS UTF-16 偏移与最小 V8 区间映射新增/修改非注释行，不宣称全分支或全仓覆盖；CSS 以实际布局/滚轮断言核验。最终测试结束状态、覆盖率及审查补证见随附回执。

最终滚动专项 delivery-test.log：5通过、0失败/跳过，含真实焦点PageUp差值及页面切换保留验证。JS增改映射行 log-ui 9/9、workspace 1/1命中；原始V8在v8-samples.json.gz，归档js-coverage.mjs直接读取该压缩数组，仓库根目录运行即可重算。本轮无Rust生产改动。

聊天最终 chat-final.log：4通过、0失败/跳过。embedded-assets.json核对Tauri的Brotli压缩资产解压后逐字等于当前三个源码，压缩字节存在于已测core中；原始源码直接检索失败原因是资产压缩，该失败未用于候选通过判断。未重启或操作用户正在运行的应用。
