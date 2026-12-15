# Codex 桌面授权与接口配置交付

设置 → 执行器与模型 → `codex` 已补齐设备码登录、取消、退出共享登录、凭据状态和显式连接测试。先保存模型、地址和认证方式，再执行授权或测试。API Key 模式由独立 Responses provider 明确选择密钥，任务执行、模型目录与连接测试共用参数生成逻辑。

本机程序：[auto-monitor-desktop](../dist/native/linux-x86_64/auto-monitor-desktop)。与同目录私有运行库一起使用。构建未使用 Docker，也没有替换宿主 glibc；最终普通构建已在 glibc 2.28 上完成创建任务、执行子进程和读取日志的窗口操作。真实 Tauri WebView 另验证了 13 项授权与接口操作。

[使用与接口说明](native-provider-settings.md#codex-授权与接口连接)；[源码、制品摘要及验收回执](evidence/codex-authorization/receipt.json)。

## 验证

| 范围 | 结果和原始记录 |
| --- | --- |
| 核心配置、设备码、取消、退出、失败重试、真实子进程 | [24 项通过，4 个辅助子进程入口由父测试显式调用](evidence/codex-authorization/rust-targeted.log) |
| 输出脱敏与完整模型回应断言 | [3 项通过](evidence/codex-authorization/rust-unit.log) |
| Worker / Reviewer 实际网关和凭据配置、只读源代码 | [1 项任务闭环通过](evidence/codex-authorization/rust-task.log) |
| Chrome 1100px / 390px，设置持久化与授权流程 | [4 项通过](evidence/codex-authorization/browser.log)；[刷新与错误恢复补测 2 项通过](evidence/codex-authorization/browser-refresh.log) |
| 真实 Linux Tauri 授权流程 | [13 项操作通过](evidence/codex-authorization/native-auth.json) |
| 最终普通原生构建 | [创建、执行、读取输出通过](evidence/codex-authorization/native-window.txt) |
| 本机真实 Codex CLI 0.177.4 → 本地模拟 Responses 服务 | [网关收到指定模型和测试密钥，流式模型完成回应通过](evidence/codex-authorization/live-codex.json) |
| 静态检查 | [Core/Web 的 lib、bins 通过 Clippy `-D warnings`](evidence/codex-authorization/clippy.log)；共享桌面资源和 `git diff --check` 通过 |

Rust 使用 `-C instrument-coverage` 与匹配 LLVM 22.1.6 工具采集，本次核心及 HTTP 增改生产行 **272/272** 命中，排除测试模块与 Tauri 验收钩子。[逐文件结果](evidence/codex-authorization/rust-diff-coverage.json)。前端使用 Chrome V8 真实页面覆盖范围，本次新模块及设置接入增改源码行 **30/30** 命中；部分行仍含未执行分支，逐行记录保留，不将行命中表述为分支全覆盖。[前端结果](evidence/codex-authorization/js-diff-coverage.json)。CSS 通过两种宽度的布局检查和截图核对，不计入可执行行分母。

![390px 设置窗口](evidence/codex-authorization/settings-390.png)

## 验证边界与恢复

本次未操作真实账户、未调用收费模型。设备码账号授权用受控 CLI 验证，真实 CLI 的请求协议使用本地模拟网关验证；上游账号策略、实际网关与账单仍须用目标账户现场检查。Windows/macOS 的真实桌面未在本次验收。密钥保持原有私有文件存储，Unix `0600`，未迁移至系统密钥库。

连接测试忽略 Codex 用户配置中的 MCP、插件和其他覆盖值，只检查桌面保存配置或内置默认模型。任务仍沿用本机外部配置中的其他既有行为。版本不支持诊断参数时返回失败，不降低权限或静默换协议。

登录、退出、测试同一时间只运行一个；窗口重开和页面刷新读取内存中的操作，应用退出请求停止进程，进程重开不重放授权或模型调用。失败后重新读取设置、检查授权状态再显式重试；设备码和账户诊断不落盘。已有设置文件字段和历史密钥保留；切回已有登录不会隐式删密钥。
