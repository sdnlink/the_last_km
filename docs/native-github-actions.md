# GitHub Actions 原生验收与安装包

`.github/workflows/native.yml` 在 push、pull_request 和手动触发时运行 Linux、Windows、macOS 原生测试。桌面任务使用真实 Tauri WebView：创建两个命令模块，执行第一步并暂停，关闭进程，再沿同一数据目录重开，恢复第二步，核对持久化状态和调用次数，再操作保留策略、概览进程树和归档入口。`tools/verify-desktop-ci.mjs` 保存逐阶段 JSON、原始进程日志、程序摘要和时间。失败会使 job 失败，不以窗口打开替代通过。

验收采用 `desktop-acceptance` Cargo feature，运行专用页面脚本和报告命令。正式 release 随后单独构建，不启用此 feature，不包含脚本注入、测试权限或报告命令。Linux 在 Xvfb 下真实执行 WebKit，没有 Docker；其他系统使用托管 runner 的原生桌面。共享 Chrome 用例补充需求、角色循环、Git 交付、预览及宽窄屏回归。Rust 缓存复用依赖，测试失败时仍上传证据。

`.github/workflows/desktop-packages.yml` 可以手动运行，也响应 main 上相关源码变更和 `desktop-v*` / `v*` tag。默认生成未签名 Windows NSIS、macOS app/dmg 和 Linux DEB。Windows/macOS 在临时安装目录安装并重复安装；Linux 解包当前及旧版 DEB，运行旧版 doctor、两次新版 doctor，并在 Xvfb 中打开真实窗口。main 构建只保存 Actions 产物；版本 tag 构建在三个平台的构建及升级检查全部通过后，自动创建对应的 GitHub Release，上传 Windows EXE/NSIS、Linux DEB/原生可执行程序、macOS DMG 与 `SHA256SUMS`。Release 正文按平台列出下载入口，检查日志仍作为 Actions 产物保存。

发布时先同步 workspace 和 Tauri 版本，提交到 main，再创建并推送相同版本的 tag，例如当前版本使用 `git tag desktop-v0.1.1`、`git push origin desktop-v0.1.1`（也支持 `v0.1.1`）。tag 必须与源码版本完全一致，否则在构建前失败。手动运行时选择该 tag 也会发布，可同时开启 sign；选择 main 只构建。流程使用仓库自带的 `GITHUB_TOKEN`，仅发布 job 有 `contents: write` 权限，无需额外 PAT。首次创建为草稿，资产上传成功后才公开；重跑同一 tag 会更新同名资产。仓库或组织策略必须允许工作流写入 Releases。

资产名称包含应用版本、操作系统和实际构建架构，例如 `AutoMonitor-0.1.1-windows-x64.exe`、`AutoMonitor-0.1.1-windows-x64-setup.exe`、`AutoMonitor-0.1.1-linux-x64.deb`，macOS 架构使用运行器实际产出。Linux CI 程序按 Ubuntu 24.04 的 glibc 和 WebKitGTK 构建，核对共享库解析、glibc 符号和真实窗口；它不保证可在 glibc 2.28 上运行，旧系统仍使用本机原生构建的私有运行库便携程序。同版本重复安装不作为跨版本数据迁移或签名验收。

手动开启 sign 时需要以下仓库 secrets：

| 平台 | secrets |
| --- | --- |
| Windows | `WINDOWS_CERTIFICATE`（PFX 的 Base64）、`WINDOWS_CERTIFICATE_PASSWORD` |
| macOS | `APPLE_CERTIFICATE`、`APPLE_CERTIFICATE_PASSWORD`、`APPLE_SIGNING_IDENTITY`、`APPLE_ID`、`APPLE_PASSWORD`、`APPLE_TEAM_ID` |

Windows 临时导入证书，使用 SHA-256 和时间戳签名，完成后删除导入证书。macOS 默认打包时清除 Apple 签名与公证变量。手动开启 sign 时，Tauri 使用 Developer ID 签名并公证。`APPLE_CERTIFICATE` 保存含私钥的 PKCS#12 文件的 Base64 编码，`APPLE_CERTIFICATE_PASSWORD` 使用该文件的导出密码。Actions 分别保留安装流程和桌面业务验收的证据。

本机 Linux 在 glibc 2.28 上的便携发行继续使用 `tools/build-desktop-portable.sh` 的私有运行库，不依赖 GitHub Ubuntu 的 glibc 版本，不替换宿主机 glibc。Windows/macOS 真实结果以相应 GitHub Actions run 为准。

## Guardian 运行参数

`auto-monitor-cli guard --state-dir /absolute/guard --max-restarts 3 --restart-delay-ms 500 --stop-timeout-ms 30000 -- /absolute/auto-monitor-web --data-dir /absolute/native-data`。退避上限 60 秒，停止宽限上限 10 分钟，均可设为 0。状态记录保存本次配置与累计重启次数。写入 `guardian-control.json` 的 `{"action":"stop"}` 后，先请求子进程退出，宽限内允许它保存检查点；超时回收进程树，用户停止不触发重启。Unix 使用 SIGTERM，Windows 使用独立进程组 CTRL_BREAK；未连接控制台的程序可能无法接收控制事件，仍受宽限后 Job 回收约束。

Windows NTSTATUS 异常退出进入有界重启；普通业务失败保留现场退出。启动检查比较 PID 与启动标识，避免 PID 被复用或原进程仍运行时重复拉起。旧无启动标识的检查点采用保守的存活检查。

## AI 开发闭环的原生桌面验收

桌面验收扩展为四次真实启动。前两次保留原命令执行、暂停和恢复；第三次在设置页面粘贴并导入 MCP 定义，通过新建任务表单选择三个角色，执行规划、覆盖复核、Worker 修改和真实文件断言、Reviewer 独立审查及合并原分支，再在页面打开 Git 交付、不可变审查结论和时间。第四次重开同一数据目录，核对接收状态、原分支提交和模型调用累计数均不重复。

MCP 服务使用 `web/tests/native-model.cjs`，由本机 Node 运行受控角色，实际修改独立测试 Git 仓库并生成原始断言日志，不调用收费模型。Linux/macOS 同时核对 Reviewer 写源码被系统拒绝；Windows 只记录业务交付，不宣称已提供等效文件隔离。原生 driver 保存 `ai-delivery.json` 及四阶段日志和回执。受控服务不嵌入正式发行包。

`web/tests/native-desktop-flow.spec.mjs` 在 Chrome 与真实 HTTP 后端复用同一验收脚本，便于本机定位共享页面问题；它不代替 Actions 的原生 WebView 证据。启动等待创建表单初始化，避免把静态按钮出现当作页面已准备完成。MCP 逻辑模块恢复不套用普通命令的 CLI 路径规则，普通命令的路径校验保持生效。

受控 MCP 模型按当前任务协议返回报告：新功能任务先由 Reviewer 提交 spec 和可执行验收，基线断言失败后由 Worker 在 `plan_assignments` 拆解，实施返回逐条 claim，Reviewer 核对实际客观门结果。旧基线未提供 `development_kind` 时仍走其原有报告格式，便于真实旧程序升级验收。缺少 spec 会在规划阶段失败，后续的 `Unexpected acceptance stage: recover` 只是恢复请求被旧测试模型拒绝，不能据此修改产品恢复流程。


Linux 桌面 job 和核心 job 均准备 Bubblewrap，并开放 runner 的非特权用户命名空间，否则 MCP 角色隔离会在模型启动前报告 uid map 权限错误。受控交付仓库声明 `app.txt text eol=lf`，用仓库规则固定需要逐字断言的文件；保留原字节与 HEAD 的内容核对，不把 Windows 换行差异误判成未交付。第一次扩展验收的 macOS 已通过，上述 Linux/Windows 环境差异按真实 stderr 和交付字节修正后重跑。

Windows 保存 JSON 检查点时，对拒绝删除共享或锁冲突导致的原子替换失败进行最多约 750 毫秒的有界重试，沿用已经刷盘的临时文件；不删除旧文件，不重做 Worker 或模型调用。永久权限问题和持续占用仍返回原始错误，旧检查点保持可读。Windows 专用回归实际持有不允许删除共享的读取句柄，分别验证短暂占用释放后保存成功、长期占用时有界失败及旧内容不变。

Windows 核心 job 增加 `native_windows_isolation` 的真实子进程回归，并通过 `tools/verify-windows-protection.mjs` 用正式 CLI 与受控 stdio MCP 执行完整交付。第一项验证 Worker 无法修改 README、Reviewer 无法改写已有候选，但正常源码交付、缓存与 Git 合并可完成；第二项让 Reviewer 新建文件，确认候选变化导致报告拒收、原分支不推进，原始候选和日志保留。`windows-file-protection` 产物包含真实 JSON 回执与失败现场。保护句柄释放、持续/短暂写入冲突、硬链接及共享 Git 元数据可用性均单独核对；不将已有文件保护称为完整 Windows 文件系统沙箱。

上述行为已在 `ea05d9e` 的 [47635381049](https://github.com/sdnlink/the_last_km/actions/runs/47635381049) Windows 实机通过，三平台核心、桌面、浏览器同轮全部通过；[47635381029](https://github.com/sdnlink/the_last_km/actions/runs/47635381029) 的 Windows NSIS 与 macOS app/DMG 安装、覆盖升级和候选续跑通过。Windows 原始 `protection.json` 记录正常交付 6 次调用/2 项接收，违规反例 4 次调用/0 项接收，分别对应候选不变与变化被拒收。

## 0.1.0 → 0.1.1 跨版本升级

`tools/upgrade-baseline.json` 固定已经验收的 `de1fd5f`、原生 CI `47628443817` 和安装包 CI `47628443864`。Actions 在下载前校验来源为该提交、main 分支且成功完成，使用当前仓库 token 只读下载该次真实产物；不把当前程序改版本号冒充旧版。基线产物过期或不可读时报告失败，需选定另一次真实成功基线后更新文件，不能跳过验收。

`tools/verify-native-upgrade.mjs` 用旧版创建并运行命令任务、保存 MCP 设置，然后用 4 次角色调用规划、实现、独立审查并合并第一项交付，在调用预算边界停下。新版打开同一数据目录，先核对旧日志、MCP 设置摘要、累计用量和原始证据，再追加调用预算，完成最终只读验证和审核。实际断言累计调用为 4 → 6、第一项接收时间和提交不变、原分支没有新业务提交、原命令只运行一次，以及 20 份原始角色证据摘要不变。升级前后的程序版本及 SHA-256、Git 提交、累计用量和接收交付写入独立回执。

核心矩阵的 Linux、macOS、Windows 均运行上述真实双程序流程。Windows/macOS 安装 job 另外下载真实旧 NSIS/DMG，在临时安装位置先安装 0.1.0，再覆盖升级到 0.1.1 并重复安装新版；从已安装程序运行 doctor 核对前后版本，同一份旧数据在升级后由新版实际续跑。安装数据与应用目录分离，安装过程不移除项目、用户凭据或历史检查点。正式安装包不启用测试 IPC feature。

本轮只验证该明确版本对。它不代表任意历史版本都兼容，也不代表完成签名、公证或安装回滚。Rust 包统一继承 workspace 的 0.1.1，Tauri 安装元数据由 `tools/verify-app-version.mjs` 核对一致性。

实际结果：提交 `d8dae5b` 的 [三平台升级与桌面验收](https://github.com/sdnlink/the_last_km/actions/runs/47630648836) 和 [Windows/macOS 安装升级](https://github.com/sdnlink/the_last_km/actions/runs/47630648796) 全部通过。三平台 `upgrade.json` 均为 `passed: true`、`calls_before: 4`、`calls_after: 6`、`evidence_files: 20`、`command_executions: 1`，且保留原接收时间和提交。Windows 安装产物校验为 GUI 子系统，并实际发现 Auto Monitor 窗口；不弹出独立控制台。安装版本断言从工作区版本与固定旧基线读取，后续更新版本不会残留硬编码判断。

手动执行 `native.yml` 可使用 `native_only_os=macos-latest`、`windows-latest` 或 `ubuntu-24.04`，只运行指定系统的原生核心、演进闭环和真实版本升级。默认 `all` 以及 push/PR 仍运行完整原生、桌面和浏览器矩阵；该入口用于复验单一平台问题，不代替其余平台已有回执。示例：`gh workflow run native.yml -f native_only_os=macos-latest`。

`native_only_os=native-all` 运行三平台原生核心、缓存租约、演进和升级检查，同时复用与改动无关的桌面、共享页面及安装包回执。`all` 仍执行完整矩阵，push/PR 的默认范围保持不变。

多仓库独立演进在原生矩阵中运行 `tools/verify-native-multi-evolution.mjs`，`multi-evolution-<系统>` 产物保存原始验证尝试及结果回执，覆盖附加仓库检查失败、部分合并恢复、8 次角色调用不增加、原失败日志保留和两个工作副本清理。

原生矩阵增加 `tools/verify-native-service-upgrade.mjs`：真实 Guardian 管理 Web 子进程，在独立数据目录验证已接收产物替换、HTTP 实例健康、启用失败恢复、保留历史的源码回退、并发用户修改保护和演进调用中断续接。`service-upgrade-<系统>` 保存场景回执、原始失败及各仓演进检查点。成功场景使用当前原生产物验证重新启动，失败场景用能运行 `--help` 的 CLI 产物模拟不兼容的服务启动参数；不冒充另一个发行版本，跨版本仍由固定真实基线的升级流程独立验证。

桌面矩阵增加实际 Tauri 升级四场景：正式 Guardian 关闭旧窗口、接收原生产物、核对主窗口就绪 IPC 与健康身份、失败恢复旧窗口，以及外层调用中断后沿保存请求续接。`desktop-upgrade-<系统>` 保存前后 WebView 操作报告与 Guardian 原始诊断；普通四次桌面业务回归继续保留，测试报告命令不进入发行程序。
