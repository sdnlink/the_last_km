# 任务工作区与项目浏览器

任务使用「执行、浏览器、交付、需求、设置」标签。当前角色、阶段和停止原因在标签上方常驻。默认展示执行进度、指标与真实日志；交付证据、需求调整和设置各有入口。切换标签保留原表单与状态，不重新创建任务或调用模型；刷新保留当前任务的标签。运行、暂停和停止仍在任务工具栏，标签支持方向键、Home/End 和可访问名称。Web 与 Tauri 继续共用 HTML/CSS/JS，不引入另一套 UI 框架。

## 项目预览交互

在「浏览器」中展开「项目预览」，选择项目内目录并启动已有静态/Vite 预览，然后点击「打开浏览器」。系统发现本机 Chrome/Edge，使用新的临时用户配置和回环调试端口启动真实无头浏览器。画面由 DevTools 截图返回，鼠标坐标转换到浏览器视口；可点击、滚动、直接按键，或用「浏览器输入」提交整段文本。提供刷新页面、返回项目首页及停止会话，不提供任意脚本执行入口。

仅允许从当前任务已登记的 `127.0.0.1` 项目预览启动，不接管用户已有浏览器、个人配置或远端调试地址。Web 和 Tauri 均通过共享 HTTP/IPC 操作；没有把 iframe 或静态截图冒充实际浏览器操作。浏览器参数与权限独立于 Worker/Reviewer，不消耗模型预算，也不将浏览器可打开当作 Reviewer 接收结论。图形显示与无头浏览器为两种独立进程，运行时不要求 Node、Python 或 Playwright。

Linux 发现系统 Chrome/Chromium，macOS 发现 Applications 中的 Chrome/Edge，Windows 查询 Program Files 和 LOCALAPPDATA 下的常用安装位置。可用 `AUTO_MONITOR_BROWSER` 指定浏览器程序绝对路径；缺少程序时页面明确提示安装。正常用户保留 Chrome 原有沙箱，Linux root 验证环境才使用 root 所需的启动参数。不自动下载浏览器。

每个任务一份会话，最多同时开启两个任务浏览器。切换标签暂停画面轮询，刷新工作区复用同一服务端会话；停止浏览器、停止/替换预览、归档任务或正常退出时终止受管浏览器并删除该临时配置。浏览器画面和输入仅用于当前会话，不自动保存到检查证据或复用个人登录。进程异常退出不会自动重放用户操作；平台完整隔离与远程执行限制仍按既有边界记录。

实现参考 [DevTools Page](https://chromedevtools.github.io/devtools-protocol/tot/Page/) 与 [Input](https://chromedevtools.github.io/devtools-protocol/tot/Input/)。原生服务只开放固定的截图、点击、滚动、文本及少量按键操作；调试连接、返回大小与操作等待均有上限，下载默认拒绝。用户通过预览页面主动进行的网络请求仍按浏览器环境执行。

## 验证

`web/tests/workspace.spec.mjs` 在 1100px、390px 通过真实 HTTP 与 Chrome，核对画面点击和文本输入后出现 `Hello Auto Monitor`、刷新与标签切换、工作区重载复用、停止后临时目录清理及无横向溢出。四次真实桌面验收脚本复用相同的预览交互，并在 Windows/macOS/Linux 的 Tauri WebView 执行。受控角色只承担模型替身，实际源码、Git 和浏览器操作仍真实执行。

归档清理见 [任务管理](native-task-management.md#任务完整清理)。商店版 Codex 发现修正见 [执行器设置](native-provider-settings.md#windows-商店版-codex)。

提交 `15d6e6e` 的 [三平台原生与真实 WebView](https://github.com/sdnlink/the_last_km/actions/runs/47660874706) 已通过，包含从项目预览启动真实无头 Chrome/Edge、点击输入后读取预期页面文本、停止清理及重启后的交付追溯。[Windows/macOS 安装升级](https://github.com/sdnlink/the_last_km/actions/runs/47660874493) 同样通过。
