# 需求输入、附件与任务状态的提交核对

日期：2026-12-10。本次核对此前保留的需求输入、Linux 剪贴板、开发类型和日志时间显示改动；不改变已授权的任务范围，不启动已有业务任务或收费模型。

## 行为与修正

- 需求输入框中的图片和文档可累加选择、粘贴、逐项删除；图片有缩略图和可键盘操作的预览，关闭后恢复焦点。发送失败保留草稿与附件，重试使用相同请求编号；发送期间修改的草稿不会被旧提交清空。
- Linux 原生窗口通过受限 Tauri 命令补足旧 WebKitGTK 粘贴事件缺失图片的情况，只有主窗口有焦点时读取；PNG 不超过 10 MiB。其他平台保留浏览器提供的原有粘贴和文件选择能力，没有声称实现 GTK 补充入口。
- 分析结束时协调状态发布、请求锁释放和活动记录清理，避免看到已完成状态却仍被旧请求阻塞。已入队请求重复提交直接返回原状态，不新增模型调用或队列项。
- 本轮补上审查发现的附件一致性缺口：请求编号同时绑定文字与附件内容/扩展名及顺序。替换、移除附件后不能继续用原编号；仅提供编号的“重试分析”沿已保存请求继续。新请求保存附件摘要标识，旧请求按已保存副本核对，保留历史兼容。
- 代码任务显示 Feature/Bugfix/Refactor 对应选择；需求文本可提供初始建议，人工选择后不被后续输入覆盖；文档等非代码任务隐藏该选择。界面补齐前次提交引入的结构化流水线阶段名称。
- 执行结论和执行过程显示完整本地日期时间。宽屏为时间保留位置，窄屏换行，原有日志跟随和手动阅读位置保持。

附件内容由后端继续校验，重复上传按内容摘要存储；没有把前端扩展名或预览成功作为后端接受依据。Linux 新增的 GTK 是 Tauri 已使用运行库的直接依赖，`Cargo.lock` 未引入其他版本更新。

## 验证范围与证据

Rust 需求分析定向回归 6 项通过，包括分析后入队、幂等、失败与预算恢复、运行中补充输入、取消，以及本轮新增的“同编号换附件/删附件必须拒绝”。未变更的核心完整回归沿用前次审计修复记录，未把它重复计算成本轮新增测试。

真实 Chrome 在 1100px、390px 验证：任务类型建议与人工覆盖、图片与文档粘贴、缩略图、键盘预览与焦点、两种删除方式、累加文件选择、网络失败后的快捷键重试、刷新后继续分析、重复重试不重复入队，以及短窗口下输入框与内容分别滚动。执行记录测试同时核对完整日期时间、跟随新增内容和保留手动滚动位置。首轮 4 项均通过。

首次测试尚未进入页面便被本机 Playwright 1.57 工具包残留的临时 adapter 引用阻断；改用本机已有且入口完整的 Playwright 1.50.1，没有修改工具缓存或产品断言。

复现入口：

```sh
python3 tools/cargo.py test -p auto-monitor-core --offline --test agent_workflow reviewer_intake -- --test-threads=4
python3 tools/cargo.py build -p auto-monitor-web -p auto-monitor-cli --offline --locked
PLAYWRIGHT_MODULE=/absolute/playwright/index.mjs node --test web/tests/input-review.spec.mjs web/tests/execution-log-tabs.spec.mjs
python3 tools/cargo.py clippy -p auto-monitor-core --offline --all-targets -- -D warnings
tools/build-desktop.sh
```

最终复验：补充附件一致性检查后，最新后端的真实 Chrome 回归 4 项全部通过，包含从 HTTP 入口拒绝“同编号删除附件”，且模型调用数保持不变。Clippy、前端模块语法、能力配置 JSON 与差异检查通过。

原生桌面由当前系统离线重新构建，宿主 glibc 2.28，入口最高 GLIBC 符号要求为 2.2.5。随后在独立 Xvfb/DBus 窗口实际提供系统图片与文件剪贴板，使用主窗口的 Ctrl+V、Ctrl+Enter 完成发送；受控 Reviewer 读取文档、保持源码只读，分析状态达到 queued。保存的 PNG 像素与原图一致（允许 GTK 正常重编码），文档内容一致，原仓库基线不变，远端模型调用为 0。实际启动同时核对 GTK/WebKit 私有运行库在本机可用，没有替换宿主 glibc、使用 Docker 或修改用户已有任务。

原文：`/tmp/auto-monitor-remaining-intake-tests.log`、`/tmp/auto-monitor-remaining-browser-tests.log`、`/tmp/auto-monitor-remaining-clippy.log`、`/tmp/auto-monitor-remaining-desktop-build.log`。原生剪贴板脚本、受控角色、状态与截图位于 `/tmp/auto-monitor-submit-clipboard-_ihsvvxu/`，其 `result.txt` 记录图片粘贴、文档粘贴、只读 Reviewer 与入队持久化通过。产物位于 `dist/native/linux-x86_64/`，没有安装到用户运行目录；Windows/macOS 原生剪贴板未实测。
