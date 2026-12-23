# Python 到 Rust/Web 的迁移状态

范围是 Python 版的全部能力。迁移尚未完成；Python CLI、控制台、安装脚本和旧任务目录继续保留。原生入口不调用 Python，已接通实际 Agent 规划、独立审查、返修、恢复和 Git 交付。尚未完全覆盖的能力见 [迁移核对](migration-gap-audit.md)。不得把原生命令成功显示成独立审核通过或业务交付。

## 代码与入口

| 目录 | 职责 |
| --- | --- |
| `crates/auto-monitor-core` | 共享模型、进程执行、状态存储、协议与调度规则、任务生命周期、Agent 配置 |
| `crates/auto-monitor-cli` | 原生命令行、AI 角色循环、任务管理、跨进程控制与守护 |
| `crates/auto-monitor-web` | 回环 HTTP API、SSE、内嵌静态资源 |
| `crates/auto-monitor-desktop` | Tauri 桌面入口与原生 IPC |
| `web` | Web 与桌面共用的页面、交互和传输适配 |

原生界面设计参考 [Meta Astryx](https://github.com/meta/astryx) 的主题与无障碍实践，并参考 [CC Switch](https://github.com/farion1231/cc-switch) 的侧栏分区和内容分组、[OpenCode](https://github.com/anomalyco/opencode) 的紧凑工作流与日志层级。浅色/深色主题、任务搜索、阶段与真实指标共用现有 HTML/CSS/JS 页面，保留稳定的操作名称与选择器，不引入 React/StyleX 或引用产品的品牌资源。

Windows WebView2、macOS WKWebView、Linux WebKitGTK 与新版 HTTP 页面使用同一套 `web/` 资源、主题令牌、表单控件和折叠标记。下拉箭头、复选框、文件选择按钮和禁用文字显式设置样式；高对比度模式保留系统控件。系统标题栏、文件选择对话框和字体字形按操作系统呈现。资源检查禁止平台配置覆盖前端入口；三平台原生 CI 实际核对控件、浅深主题、侧栏调宽、结论页和完整需求页，验收回执保存在各平台构建产物中。

新建任务默认使用 AI 开发流程，只需选择目录、填写需求与选择模型；不填名称时从需求自动生成。系统在角色调用前只读发现当前候选中的已有检查，将命令、依赖和扫描范围交给 Reviewer 选择并安排 Worker 实际执行；扫描失败或没有现成测试不阻断任务，由角色自行读取项目并设计验证，不要求用户手工扫描、配置命令或准备依赖。显式扫描与逐条验收覆盖仍可在折叠的“高级验收设置”中使用，不改变旧配置。执行工作区将可展开的结论作为主区域，普通执行过程和技术详情默认收起；结论使用完整语句，分别呈现具体情况与后续处理，右侧集中显示当前派单、角色阶段、累计时间、模型调用和已接收交付，原始日志与审查记录收进底部抽屉。窄屏默认折叠执行信息，可按需展开；实际输出按来源进入本次页面会话的记录流，刷新后从真实检查点和日志恢复当前状态。顶部“正在运行”列出活跃任务，点击直接回到对应执行现场。运行状态使用静态标识，不再循环播放装饰动画；实际输出、时长及任务状态仍更新，不将预算消耗显示为完成比例。

任务齿轮设置集中管理 Worker、Reviewer、Referee 的模型、推理强度、执行器与 MCP 参数，以及运行预算、检查、巡检、日志清理和任务维护。设置使用分类导航，一次只显示一个分类；切换分类不销毁表单或清空未保存的输入。运行中的“暂停并保存角色”在当前角色结束后暂停并保存，保留候选与累计用量，不会自动重启任务；等待超时或保存失败时保留输入并显示具体错误。侧栏齿轮打开应用设置中心，统一管理执行器默认值、MCP、环境诊断、全局巡检、日志策略、主题、布局、语言和历史任务导入。

构建需要 Rust 1.92+。默认 Cargo 成员是 core、cli、web，服务器构建不要求桌面系统库。桌面单独构建；Linux 还需要 GTK/WebKitGTK 开发包。Windows、macOS 和 Linux 的 CI 已配置，CI 成功前不能声称三平台均已验证。

```sh
cargo build --locked
cargo run -p auto-monitor-web -- --bind 127.0.0.1:8080 --data-dir .auto-monitor-native
cargo run -p auto-monitor-desktop -- --data-dir .auto-monitor-native
```

图形程序需要显式构建；默认的 `cargo build` 只生成 CLI 和 Web 服务。可使用以下入口：

```sh
tools/build-desktop.sh
tools/run-desktop.sh
```

本机 Deepin 20.9 使用 glibc 2.28。图形程序现已改为宿主机原生编译，并随程序提供 GTK、WebKitGTK 和应用私有 libc/加载器；没有替换系统库。旧容器构建和运行入口已移除。

Linux 私有 GTK 运行库使用随程序提供的输入法模块索引。在 X11 会话中，如果用户选择 Fcitx/IBus 而私有运行库没有对应插件，则通过系统输入法的 XIM 前端输入；已有私有插件和 Wayland 配置保持原选择。Worker 子进程恢复用户原来的输入法环境，避免继承 GUI 私有索引。安装 Fcitx 拼音后，可运行 `tools/verify-desktop-ime.sh` 在隔离的 D-Bus 与虚拟显示中验证真实拼音候选、中文任务名称持久化和命令执行。

Linux 直接启动的 AI 角色各自使用独立的 `/tmp`，支持 Codex 嵌套沙箱初始化挂载索引与锁文件。工作副本、执行目录、缓存、脚本和显示连接依赖的宿主临时路径会只读映射回原路径，再按派单授予指定目录写入权限；源码只读和 Git 保护继续生效。角色退出后清除私有临时文件，工具遵守 `TMPDIR` 时仍将需保留的产物写入本轮执行目录。修复前，Codex 可能在启动第一条命令时报告 `/tmp/codex-bwrap-synthetic-mount-targets-<uid>/lock: Read-only file system` 并进入环境等待；更新桌面程序后可从原任务恢复，不需要重建任务。

```sh
tools/prepare-desktop-runtime.sh
tools/build-desktop-portable.sh
./dist/native/linux-x86_64/AutoMonitor-x86_64.run
```

`AutoMonitor-x86_64.run` 是 Linux 原生 ELF 单文件程序，不是容器或 Python 启动脚本。首次启动用系统 `tar`/`gzip` 将运行库展开到 `$XDG_CACHE_HOME/auto-monitor/native/<产物摘要>`，未设置 XDG 路径时使用 `~/.cache`；后续直接复用。程序可移到含空格的其他目录执行，缓存内的资源与 WebKit 子进程路径会重新绑定。任务数据仍保存到独立的数据目录，不与运行库缓存混用。当前文件约 190 MiB，展开后的运行库约 534 MiB。

原生入口以 glibc 2.28 为兼容基线，C 入口所需版本为 2.2.5；GTK/WebKit 使用随包提供的私有 glibc 2.34。构建脚本检查便携入口的 ABI，超过基线会停止打包。私有依赖按版本与 SHA-256 固定在 `tools/desktop-runtime.lock`；仅作为构建工具使用 micromamba，发行程序不包含 Python、Conda 或 micromamba 可执行文件。常规本机开发产物仍可通过 `tools/build-desktop.sh` / `tools/run-desktop.sh` 使用。

项目内 `target/native-runtime` 是开发依赖，发行包只包含所需原生库、资源、许可证和加载入口。已验证隐藏开发依赖和未打包的发行运行库后，复制到 `/tmp` 的单文件程序仍能创建任务、执行宿主机 `/usr/bin/printf`、保存状态与日志。其他发行版、Windows/macOS 及签名安装包仍需各自验收。

Web、桌面和 CLI 使用同一个数据目录时，先退出另一入口；文件锁禁止同时打开可写会话。不指定 `--data-dir` 的 Web 入口保留原来的内存加载模式，只能运行 `--task-file` / `--module-config` 提供的任务。桌面和 CLI 的默认目录遵循 `AUTO_MONITOR_DATA_DIR`，否则使用 Linux 的 XDG data、macOS 的 Application Support 或 Windows 的 LOCALAPPDATA，再追加 `auto-monitor/native`。

命令任务定义示例（替换为本机绝对路径；Windows 使用 JSON 转义的反斜杠或正斜杠）：

```json
{
  "name": "原生版本检查",
  "modules": [{
    "name": "查看版本",
    "program": "/absolute/path/auto-monitor-cli",
    "args": ["--version"],
    "cwd": "/absolute/path/project"
  }]
}
```

```sh
cargo run -p auto-monitor-cli -- tasks create --data-dir .auto-monitor-native --file task.json
cargo run -p auto-monitor-cli -- tasks list --data-dir .auto-monitor-native
cargo run -p auto-monitor-cli -- tasks run --data-dir .auto-monitor-native --task task-1
cargo run -p auto-monitor-cli -- tasks logs --data-dir .auto-monitor-native --task task-1 --module module-1
cargo run -p auto-monitor-cli -- providers
```

CLI 的 `tasks run` 输出原始 stdout/stderr，以任务执行结果返回退出码；`tasks logs` 返回含原始字节数组的 JSON。`providers` 只确认本机发现情况，不证明登录、额度或模型可用。

## 已接通的命令任务行为

- 从页面或 CLI 创建多模块任务，命令和参数分别保存，无隐式 shell 解释。
- 顺序执行模块，失败后不启动后续模块；任务恢复跳过已成功模块。单独点击模块的运行按钮可显式重跑该模块。
- 暂停在模块边界生效：当前命令继续完成，后续模块保持未执行。所有模块已经完成时保留完成结果。
- 停止终止直接子进程，再次运行会从未成功模块重新执行。当前执行器不保证终止子进程派生的整个进程树；它与 Python 版的完整进程管理仍有差距。
- 双路原始字节日志按尝试次数保存，刷新或重开后读取最新一次日志，每路页面最多显示最近 256 KiB，完整日志保留在磁盘。
- 通过临时文件、文件同步和平台原子替换保存快照，通过操作系统文件锁保持一个写入进程。异常退出的运行状态恢复为 `Interrupted`，不自动重跑；重新执行前应核对命令已经产生的副作用。
- HTTP 服务只绑定回环地址，对主机头、POST 来源和 JSON 类型执行现有校验。

原生文件位于 `<data-dir>/native-tasks` 和 `<data-dir>/native-logs`，不读取或覆写 Python 的 `tasks`、`runs`、`state.json`。这提供并存条件，不等于旧任务已经迁移。任务定义包含本机绝对路径，跨机器移动后需要重新核对执行文件及工作目录。

## 全量迁移差距

逐项源码核对、CLI/API 兼容差距及遗漏细节见[全量迁移缺口核对](migration-gap-audit.md)。

下表记录当前已进入产品入口的业务能力及尚存缺口，细项以[全量迁移缺口核对](migration-gap-audit.md)为准。

| 行为 | Python 来源 | 当前 Rust/Web 状态及剩余工作 |
| --- | --- | --- |
| 创建、运行、日志、暂停、恢复 | `console/tasks.py`、`launch.py`、`logs.py`、`auto_monitor/processes.py`、`storage.py` | 原生命令和 AI 任务可从 CLI、HTTP、Tauri 管理；检查点恢复、日志历史、进程超时和停止已接通。完整 Windows/macOS 进程树终止仍需验收 |
| Agent 安装、认证、配置、模型目录 | `console/agents.py`、`agent_catalog.py`、`auto_monitor/providers.py`、`agent_settings.py` | 原生设置页面管理执行器、凭据和推理强度；配置接口发现本机缓存及 Paseo/Grok/Cursor 实时模型目录。Paseo daemon 角色启动、轮询、停止和归档已接入原生循环；受控 CLI 生命周期及真实 daemon 连接/目录查询通过，真实模型角色会话仍待验收 |
| 需求、附件和增量需求 | `requirement_*.py`、`requirements_review.py`、`directions.py`、`console/attachments.py` | 原生任务支持创建、追加、调整及后续队列，支持图片、文本、PDF、Office；PDF 提取依赖本机 `pdftotext` |
| 规划、覆盖审查和派单 | `protocol_plans.py`、`function_plan.py`、`dispatch_*.py`、`plan_changes.py` | 原生 Reviewer 规划、独立需求覆盖审查、依赖排序、范围校验和派单路由已接通 |
| Worker → Reviewer 独立验收 | `protocol_pipeline.py`、`protocol_execution.py`、`supervisor*.py`、`pipeline_protocol.py` | 原生角色循环、只读审查、返修、检查证据绑定和候选接收已接通；Paseo daemon 会话控制已接入；受控会话完成归档失败恢复回归，真实模型角色会话仍待验收 |
| Referee 与有限恢复 | `protocol_pipeline.py`、`business_recovery.py`、`recovery_wait.py`、`review_guard.py` | 原生 Referee 诊断与恢复路由、有限格式修复和重复路径阻断已接通；现场恢复依赖已登记的本机执行能力 |
| 执行预算、额度和运行时间 | `limits.py`、`quota.py`、`metering.py`、`run_timing.py` | 原生流水线累计保存运行时间、模型调用与存储预算，支持追加上限后沿检查点恢复 |
| 工作副本、Git 发布与回滚 | `workspace.py`、`project_workspace.py`、`publication*.py`、`main_merge*.py`、`pending_publication.py` | 多仓库隔离工作副本、逐派单提交与合并、冲突返工和交付清单已接通；不同仓库的 Git 引用不具备瞬时原子更新 |
| 原生检查、函数范围、浏览器证据 | `local_test*.py`、`native_test*.py`、`function_*.py`、`test_observation.py`、`worker_artifacts.py` | 原生任务支持检查命令、允许修改范围、现场回执与候选证据复用；浏览器操作仍须由实际浏览器执行并回传对应候选证据 |
| 历史、进度、诊断和验收回执 | `history.py`、`approved_history.py`、`assignment_delivery.py`、`console/business_progress.py`、`diagnostics.py` | 原生任务页面展示阶段、角色报告、检查、日志、提交与合并时间；旧跨仓任务按声明的运行目录及仓库前缀自动关联回执，供续接 Reviewer 核对候选和适用范围 |
| 缓存、保留与清理 | `worker_cache.py`、`run_storage.py`、`retention.py`、`runtime_cleanup.py` | 编译缓存共享、MB 存储上限、轮后临时产物清理及完成后工作副本清理已接通；活动缓存增长不承诺硬磁盘限额 |
| Guardian、服务与巡检 | `guardian.py`、`service.py`、`console_watch.py`、`health.py` | 原生 `guard`、累计重启、退避和用户级 systemd 模板已接通；原生 watch/status 已显示 Paseo 会话、观察时间和预算并支持按任务筛选；跨平台服务安装及 Windows/macOS 实测仍待完成 |
| 自进化 | `evolution.py`、`evolution_checkpoint.py` | 原生 `evolve --cycles` 复用规划、独立审核、发布、断点续接和累计预算；只在明确配置的项目范围内执行 |
| 旧数据迁移、安装和发行 | `migration.py`、`console/migration.py`、`install.sh`、`deploy/` | 原生只读导入旧检查点与证据，支持显式续接；Linux 原生桌面便携发行已验收，Windows/macOS 隔离、签名、升级和现场验收待完成 |

后续需要完成 Paseo 真实模型角色会话与 daemon OS 隔离、Windows 的 OS 隔离、macOS 隔离实测以及 Windows/macOS 的签名发行和升级验收。Python CLI、控制台、安装脚本及旧任务目录继续保留，直至所有业务行为完成对照验收。
## 验证

```sh
cargo test --locked
node web/tests/layout-preset.spec.mjs
cargo check --locked -p auto-monitor-desktop
```

真实浏览器测试需要 Playwright 和 Chromium（可用 `PLAYWRIGHT_MODULE` 指定包路径，`CHROME_BIN` 指定本机 Chrome）：

```sh
node web/tests/task-lifecycle.spec.mjs
```

`native_lifecycle.rs` 验证暂停时未启动后续模块、恢复保留完成项、日志字节与尝试历史、失败短路、直接子进程停止、文件锁及异常状态恢复。CLI 集成验证创建、执行、重开读取和退出状态。浏览器测试在 1100px 和 390px 验证真实创建、双路日志、暂停、刷新、恢复和服务重启，断言第一模块只执行一次。

2026-12-04 本机：原生回归 122 项通过，15 个供子进程启动的测试入口忽略；Clippy（`--all-targets -- -D warnings`）通过；布局 3 项、真实浏览器 2 项通过。浏览器同时验证日志跟随开启后滚动到底部，关闭后保留手动滚动位置。Python 0.4.3 入口保留，指定临时 `AUTO_MONITER_STATE_DIR` 的离线 `selftest` 通过，模型调用为 0。Tauri 本机构建停在 GLib 系统依赖：已安装 2.58.3，依赖要求至少 2.70；未将该检查记作通过。上述日期的记录尚未包含桌面 UI；该缺口已由下述本机原生验证补齐，Windows/macOS 仍待实际验证。三平台构建及测试由 `.github/workflows/native.yml` 提供执行入口。

2026-12-05：桌面交付方式已改为宿主机原生构建和单文件分发，此前的容器预览不再作为运行入口。实际窗口验证由 `tools/verify-desktop-native.sh` 执行，使用本机 Xvfb，未设置禁用 WebKit 沙箱的环境变量。

共享界面参考 [CC Switch 的导航与内容层级](https://github.com/farion1231/cc-switch/blob/main/docs/user-manual/en/1-getting-started/1.3-interface.md) 和 [OpenCode](https://opencode.ai/)，采用紧凑侧栏、固定任务操作区、按模块分隔的输出和深色配色；去掉大卡片边框、空日志面板和重复留白，保留稳定的任务/模块标识与可访问名称。`Ctrl/Cmd K` 可打开真实的新建任务流程。改版后重新通过 1100px、390px 的任务创建、快捷键、双路日志、日志跟随、暂停、刷新、恢复和服务重启测试，布局持久化 3 项通过。Agent 设置等未接通能力没有添加虚假操作控件。Windows/macOS 及安装包仍待验收。

2026-12-05 原生交付补充：在 Deepin 20.9 / glibc 2.28 上，从宿主机原生编译并验证窗口。新增 `tools/verify-desktop-native.sh`，记录实际任务状态 `Succeeded`、退出码 0 和 stdout；没有设置禁用 WebKit 沙箱的环境变量。私有 GTK/GIO 配置在执行目标命令前恢复为用户原环境，显式任务环境覆盖仍保留。新增环境隔离回归、ELF 前缀重定位 4 项检查和 Rust 便携入口 2 项检查。

单文件在含空格的目录、仅有 tar/gzip 的 PATH 下首次展开并执行 `--help`；随后暂时隐藏本项目的开发和发行运行库，以独立的全新任务目录验证新建与运行，退出码为 0。目标命令的私有 GUI 环境恢复回归通过；目录互斥保留，锁释放与并发启动的短暂竞争经有界等待处理，生命周期并发检查重复 20 次通过。证据位于 `/tmp/auto-monitor-direct-final/`、`/tmp/auto-monitor-portable-final/`，新版程序不再依赖此前的容器运行环境。这只完成原生执行与交付方式，前文列出的旧版业务功能缺口仍需逐项迁移。


## 原生 AI 任务

页面选择“AI 开发任务”，填写项目 Git 仓库绝对路径、需求和 Worker/Reviewer 执行器路径。角色模型及推理强度各自保存。验收命令可空；Reviewer 仍须为派单定义可验证结果。附件和后续需求在同一任务中管理。默认累计 600 分钟、1000 次调用；存储单位 MB，最大 20480 MB。

CLI 使用 `auto-monitor-cli tasks create --data-dir /绝对/数据目录 --file /绝对/task.json` 创建，再通过 `tasks run --data-dir ... --task task-1` 执行。最小输入：

```json
{
  "name": "交付完整业务闭环",
  "agent": {
    "requirement": "填写具体需求、操作入口、期望结果和允许修改范围",
    "task_type": "code",
    "cwd": "/absolute/project",
    "worker": {"program": "/absolute/codex", "provider": "codex", "model": "gpt-6.1-sol", "reasoning_effort": "high"},
    "reviewer": {"program": "/absolute/codex", "provider": "codex", "model": "gpt-6.1-sol", "reasoning_effort": "high"},
    "auto_merge": true
  }
}
```

Linux 的角色隔离需要 `/usr/bin/bwrap`。Referee 可按同样格式选配；配置后实际异常会进入仲裁，而不是伪造通过。角色登录和模型服务须事先可用。安装入口不会自动发起模型调用。

工作副本位于数据目录的 `native-runs/<id>/checkout`；Rust 编译缓存位于原项目的 `target/auto-monitor-shared/<工具链摘要>`。缓存采用本地 Git 排除规则，不进入业务提交。每轮清理临时产物，保留报告与哈希证据。已合回原分支并完成的干净工作副本自动删除，任务分支与证据继续保留；未合并或有未提交内容时保留现场。

`tools/install-native.sh` 安装原生 CLI/Web 及已有桌面便携包，不启动服务。`deploy/auto-monitor-native.service` 是默认 `~/.local` 安装位置的用户级 systemd 模板，服务默认仅监听回环地址；自定义安装前缀需要对应调整路径。

验收入口：

```sh
cargo test --workspace --exclude auto-monitor-desktop --locked
cargo clippy -p auto-monitor-core -p auto-monitor-web -p auto-monitor-cli --all-targets -- -D warnings
node --test web/tests/task-lifecycle.spec.mjs web/tests/agent-lifecycle.spec.mjs web/tests/layout-preset.spec.mjs
tools/test-desktop-native.sh
tools/verify-desktop-native.sh
tools/verify-desktop-agent.sh
```

后两个脚本使用虚拟显示和真实桌面窗口；AI 脚本使用编译的本地角色测试程序，不调用远程模型。测试准备脚本可使用 Python，发行程序和任务调度不依赖 Python。


`auto-monitor-cli watch --data-dir ...` 持续读取检查点，内容变化时输出，默认每秒观察一次；自动化验收可用 `--iterations 2 --interval-ms 100` 限定次数。它不持有任务写锁。

`auto-monitor-cli evolve --data-dir ... --file task.json --cycles 3` 在明确授权的项目范围内选择实际缺陷并按同一独立验收流水线推进。多周期需启用 `auto_merge`；时间和模型调用按所有周期累计。预算中断后修改原输入的上限再执行相同命令，沿原演进检查点继续，不会新建一轮绕过已消耗额度。独立验收后没有新源码变化时停止重复演进。程序激活和回滚仍通过显式任务操作完成。

任务详情可启动项目内静态页面预览。预览使用独立回环端口，拒绝路径越界、隐藏文件和错误 Host，不与控制台 API 共用来源。桌面通过系统浏览器打开。页面左侧可切换中英文并在刷新后恢复，日志、报告和用户内容保持原文。

`continue --data-dir ... --task task-1` 与 `tasks continue` 均会真正恢复任务：Web/Tauri 已打开时由原入口接收请求；没有可写入口时，CLI 打开原检查点直接续跑。请求先持久化并只消费一次，启动后不会重复触发已完成模块。恢复请求被领取期间进程崩溃时，下次打开会还原该请求；较新的暂停或停止指令优先。

本次本机验证及产物摘要见 [原生迁移验收记录](native-migration-validation.md)。


## 多仓库业务派单

新建 AI 任务时，可在“附加仓库”填写每行一个 `名称=绝对路径`，例如 `api=/projects/api`。主项目固定命名为 `main`；仓库名称不能重复，也不能仅大小写不同。附加仓库需要已有首次 Git 提交并检出交付分支。CLI JSON 使用同样的配置：

```json
{
  "agent": {
    "cwd": "/projects/client",
    "repositories": {"api": "/projects/api"}
  }
}
```

该片段合并到前文完整任务配置中使用。Reviewer 在派单里增加 `"repository": "api"`；省略时使用 `main`。文件、测试和允许修改的范围均相对于选中仓库。依赖仍使用任务 ID，因此可以先交付接口，再实现客户端集成，最终只读验证两个仓库的业务关系。Worker 只能写当前派单对应的工作副本，其他仓库只读。同名测试文件在不同仓库内独立归属，同一仓库中的既有测试归属保持保护。

所有仓库共享原任务的累计时间和模型调用预算。每项派单接收后，提交到对应任务分支，并按 `auto_merge` 合回该仓库原来的分支，既支持 `main` 也支持 `master`。不同 Git 仓库没有瞬时原子更新：统一交付清单只有在最终审查接收、所有任务分支和源码树仍匹配受审版本后才生成；任一仓库在审查后被改动时，不生成完整清单，也不覆盖该现场。

任务详情中的“交付版本”显示每个仓库的 commit、tree、检查证据、输入版本和完成时间。CLI 可用 `tasks delivery-manifest --data-dir ... --task task-1` 读取同一清单。完成后清理所有已经合并且干净的工作副本，保留任务分支、原始回执和版本清单；追加需求时沿原分支重建所需工作副本。预览可以选择对应仓库，默认使用主仓库。

完成交付时，位于工作副本或外部构建缓存中的已声明产物会先按 SHA-256 封存到任务的 `artifacts/`，再清理工作副本。`artifact-archive.json` 和交付清单保留原始路径、摘要、仓库和封存路径，原始角色报告不改写。相同内容只保存一份。激活入口既接受封存路径，也可在原路径已删除时解析对应的已验收副本；副本摘要不匹配时拒绝激活，不覆盖已安装程序。


## 旧跨仓回执与 Paseo 续接

旧任务导入会读取 `assignment_deliveries` 及已接收记录中的 `external_delivery.run_dir`，只导入其明确关联的运行目录；子任务链接保持一层，循环关联不会递归扩大范围。原始日志与证据单文件上限为 64 MiB，整次导入的文件复制总上限为 512 MiB，缺失或超限均记录原因。

显式原生续接会根据旧派单文件与 `assignment_workspaces` 的最长匹配前缀映射已登记的原生仓库，将独立的 `protocol-pipeline.json`、历史候选、接收报告及证据副本索引传给角色的 `/legacy/evidence`。无法对应仓库的记录保留空映射，供 Reviewer 进一步核对。原生任务继续累计旧用量，历史验收记录由 Reviewer 判断适用性。

`watch --data-dir ... --task task-1` 可在控制台运行时只读观察该任务，包含累计预算、Paseo agent ID 和带观察时间的最近状态；缺少现场观察时返回 null。Paseo 推理强度通过 `--thinking` 传递，构建变量、共享缓存和临时目录通过 daemon 的 `--env` 传递。

Paseo 完成报告先落盘，再停止并归档 agent。清理失败时保留报告与会话标识，恢复先处理清理，不新增模型调用。Linux 的 Bubblewrap 覆盖直接角色子进程，Paseo daemon 的执行进程位于该命名空间之外，其等效 OS 隔离仍在剩余范围内。


## macOS 角色文件隔离

直接角色进程统一经过 `native_isolation.rs`。Linux 使用 Bubblewrap，macOS 使用系统 `/usr/bin/sandbox-exec`。macOS 的策略以独立路径参数传递可写目录，覆盖当前执行目录、共享缓存和角色运行数据目录。实现派单可写当前 worktree，Git 标记和元数据继续受保护。只读审查和验证派单仅获得其执行与缓存目录的写入范围。

策略保护可写目录本身，禁止通过重命名移除边界，并限制能通过只读文件描述符修改文件的 `fcntl` 操作。路径参数处理和过滤语法参考 [OpenAI Codex 的 Seatbelt 实现](https://github.com/openai/codex/blob/main/codex-rs/sandboxing/src/seatbelt.rs)。

`cargo test -p auto-monitor-core --test native_isolation` 在 Linux 和 macOS 上执行实际文件操作，核对源码写入权限、Git 保护、其他仓库、符号链接和硬链接越界、子进程继承以及缓存和报告写入。该测试已进入现有的原生三平台 CI 矩阵，Windows 暂不执行这组 Unix 文件边界用例。

本机只安装并使用 macOS Rust 标准库进行交叉编译检查，真实 Seatbelt 行为仍需 macOS 系统验证。Paseo daemon 的执行进程在 CLI 进程之外，其隔离继续单独列为缺口。


## 旧任务需求与队列续接

“导入旧任务 → 配置原生续接任务”会继承原始需求、`directions.json` 中的追加要求及当前队列要求，并把本次续接指令放在最后。`requirement-queue.json` 中已完成项通过需求周期排除，当前项并入当前需求，其余项保留顺序、原编号和原时间，交付后依次进入下一需求。`protocol-pipeline.json.routing` 中已有的队列进度优先于旧 `state.json`。

初始附件、历史追加附件、当前及待办队列附件都会核对保留副本的 SHA-256。原始文件、UTF-8 提取文件和扫描文档页面图片均保留；旧 UTF-16/GB 文本使用已保存的 UTF-8 提取内容进入原生输入。文件复制到原生任务 `inputs/` 后，后续运行不依赖旧运行目录或上传缓存。新旧输入及衍生文件累计沿用 20 个附件、单文件 10 MiB 的原生限制，缺失、摘要变化或超限在创建工作副本前返回具体错误。

历史追加要求、周期和附件对应关系进入角色的 `/legacy/requirements`，历史接收仍由 Reviewer 判断适用范围。旧预算继续累计；续接不会把旧接收记录直接写成原生验收。更早导入的快照可从已保留的原始输入清单补齐，清单摘要变化时拒绝续接；原文件仍在时可补拷此前未保留的附件。

回归入口为 `cargo test -p auto-monitor-core --test legacy_inputs`、`cargo test -p auto-monitor-core --test agent_workflow legacy_continuation` 和 `node web/tests/legacy-continuation.spec.mjs`。真实 Chrome 已验证 1100px、390px 的导入、续接上传新附件、队列时间、排序、删除与刷新恢复；角色子进程验证旧目录和上传缓存删除后，当前要求及两项后续要求连续交付。使用受控执行器，没有调用收费模型。其余迁移差距继续见 [迁移缺口清单](migration-gap-audit.md)。

本轮最终验证：Rust 回归 177 项通过（20 个子进程入口或显式运行项忽略）、Clippy 通过、macOS ARM64 core 交叉编译通过。Linux glibc 2.28 主机使用新便携程序通过真实 Tauri IPC、角色循环、只读审查及双仓库提交/合并验收，原始结果与截图在 `/tmp/auto-monitor-r01-desktop-20261205/`。该程序 SHA-256 为 `ad526735fa02f54b39f2551b27b3ea53c2d5c1765d4757a68df7d8e7a94a3815`，路径仍为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`；浏览器回执位于 `/tmp/auto-monitor-r01-browser-final.log`，Rust 和 Clippy 回执为 `/tmp/auto-monitor-r01-rust-tests-final.log`、`/tmp/auto-monitor-r01-clippy.log`。


## 原生角色的内置技能

原生程序在编译时直接内嵌 `auto_monitor/skills/` 下现有的五份 SKILL.md，运行时不读取 Python 包或源码目录。技能更新随下一次构建进入发行程序，不热加载安装目录或目标项目中的同名文件。

| 技能 | 应用阶段 |
| --- | --- |
| task-decomposition | 规划与独立需求覆盖审核 |
| review-evidence | 独立候选审查和合并候选审查 |
| task-recovery | Referee；收到修复反馈的 Worker；只读验证与合并候选验证 |
| interface-clarity | 规划范围或当前派单、反馈涉及界面时；保留 UX、DX、AX 及用户要求的原文 |
| browser-acceptance | 当前执行或审查涉及浏览器操作时，包含合并后的只读验证 |

每轮 `turns/<调用序号>/context.json` 的 `skills` 保存技能名称、仓库相对来源、源文件 SHA-256 和去掉 frontmatter 的完整正文；`prompt.md` 含相同内容，直接进入原生 CLI/daemon 提示。显式 adapter 通过同一 context 文件接收正文。`source` 是构建来源标识，不要求执行器寻找安装机上的 SKILL.md。

规划读取需求和附件正文；执行与审查按当前派单和对应反馈选择可选技能，避免把总体界面需求强加给独立后端派单。工作区路径或附件路径中的 frontend/browser 目录名、旧派单的仲裁要求及普通 network interface 不作为界面工作依据。格式修正轮只修原报告，不注入新的技能实施指令。技能不扩大既有派单、权限或验收范围，也不产生额外的模型调用；已捕获报告仍沿原检查点接收。已有任务在下一次实际角色调用时使用新版内置技能。

回归检查包含阶段/权限职责、当前任务范围、历史反馈隔离、附件正文、Windows 换行及用户界面约束原文。真实角色子进程读取技能正文并完成返工、格式修正、只读取证和 Git 交付；真实 Chrome 的原生 CLI 受控执行器从标准输入核对技能，未调用收费模型。


本轮同时修复共享页面的新建任务刷新竞争：后台旧列表尚未返回时，创建后的刷新此前会直接跳过，导致任务已创建却未选中详情。现统一串行刷新，并为等待中的调用合并一份后续快照；创建、追加等操作等待请求时间晚于操作的列表，旧刷新失败不丢失后续更新。真实 Chrome 回归刻意延迟创建前的空列表响应；修复前确认创建对话框提前关闭，修复后确认等待新列表并进入正常交付流程。相关刷新和布局测试已进入原生 CI。

本轮最终验证：Rust 回归 180 项通过（20 个子进程入口忽略），Clippy、macOS ARM64 core 交叉编译通过；刷新 2 项与布局 3 项检查通过，Web HTTP 回归通过，Chrome 1100px、390px 全流程通过。Linux glibc 2.28 的最终 Tauri 便携程序通过真实窗口、只读审查和双仓库交付验收，且实际角色上下文中的技能正文和源文件摘要与仓库逐一匹配。该程序 SHA-256 为 `81dd9c436af7ab4684f29b3dac8a40b7ee2b1e250d6ae4c3f1ab226d213f3770`。

原始回执：`/tmp/auto-monitor-r03-rust-tests.log`、`/tmp/auto-monitor-r03-clippy.log`、`/tmp/auto-monitor-r03-browser-final.log`；刷新竞争修复前的确定性失败保留在 `/tmp/auto-monitor-r03-refresh-before-fix.log`，最终桌面状态、截图、二进制摘要和技能核对在 `/tmp/auto-monitor-r03-desktop-20261205/`。以上验证使用受控本地执行器，远端模型调用为 0；不替代 macOS/Windows 现场验收或真实模型验收。


## 等待条件探测与自动恢复

Web/Tauri 的常驻调度器现在会接管原生任务已登记的等待。`recovery-wait.json` 保存候选和输入绑定、等待前角色、下次探测时间、实际观察、退避及累计恢复次数。单次 CLI `tasks run` 仍在等待时退出并保留记录；启动同一数据目录的 Web/Tauri 后继续探测，不自动安装后台服务。

角色的 `wait_condition` 继续描述责任方与缺少的前提，可附加 `wait_probe` 对象。旧报告无需增加字段，已有协议字段和接收结构保持兼容。

```json
{"kind":"path_exists","repository":"main","location":"source","path":".cache/dependencies-ready"}
{"kind":"tcp_ready","address":"127.0.0.1:8080"}
{"kind":"retry_after","seconds":15}
{"kind":"configuration_changed"}
```

`path_exists` 仅观察已登记仓库内的相对路径，`location` 可选 source 或 workspace，拒绝路径越界和符号链接。TCP 使用数字 IPv4/IPv6 与非零端口，单次连接最多等待 200 毫秒，不做 DNS 查询，也不发送业务请求。`retry_after` 适用于暂时不可用，允许 15–3600 秒。未给出结构化探测时，仅观察角色、构建、检查、预算、执行器设置/程序及已保存报告的变化；不会根据文字自行执行任意命令。

探测默认从 15 秒开始退避，最多 300 秒；角色指定更长的 retry_after 时遵守其最小间隔。同一绑定及等待条件最多自动续跑三次，跨应用重启保留次数；配置修复或显式恢复可以重新继续。预算和存储只在既有上限已满足时恢复，不增加授权上限；Paseo 会话清理按退避继续，不重复提交已捕获报告。Referee 服务自身故障进行有限只读重试；缺少 Referee 的执行异常及报告修正受阻时等待配置或报告的实际变化，不盲目重跑 Worker。

每次恢复先保存启动意图，再推进角色阶段，并再次核对候选、输入、调用数和检查点；并发配置修改使旧观察失效。探测发生在控制台状态锁之外，每轮最多轮转四个等待任务；正式检查、环境准备、业务判断和 Git 接收仍沿 Worker/Reviewer 流程。`/recovery/observation` 绑定当前候选及输入，并标明 `acceptance:false`，不能作为业务通过证据；原等待报告通过 `/recovery/wait-source` 交回对应角色，避免丢失既有取证路径。Referee 等待前的执行失败阶段单独保留，通过 failed_stage 明确交给模型，不再被 Recover 阶段覆盖。

等待页面显示下次探测时间，可以暂停或停止自动恢复，刷新和重启后继续遵守用户指令。“运行任务/恢复任务”和外部 continue 会沿等待前的角色继续，无需先补填验收命令或手动调用 resume-wait。调度记录损坏时保留原文件，显式恢复根据已保存的角色等待回执重建，不能由辅助记录阻断原候选续审。归档、删除和完整报告修正编辑器仍属于后续迁移范围。


本轮验证：完整原生回归 191 项通过（20 个子进程入口忽略）；恢复交接绑定调整后，37 项角色回归再次通过。Clippy、macOS ARM64 core 交叉编译通过；Chrome 的等待恢复与原有生命周期各两个宽度通过，刷新 2 项、布局 3 项检查通过。旧生命周期测试现分别等待 stdout、stderr 到达后再断言，避免把两路独立输出的时序当作产品失败。

`AUTO_MONITOR_NATIVE_WAIT_RECOVERY=1 tools/verify-desktop-agent.sh` 新增真实桌面等待续接场景：先用 CLI 执行到 Plan 等待，再修复角色配置并关闭 CLI；启动最终 Tauri 便携程序后不点击运行，自动沿原 Plan 继续，完成 main/master 双仓库交付。实际调用数从 1 累计到 9，耗时继续累计，观察未冒充验收。Linux glibc 2.28 主机已通过，原始状态、Git 记录、截图、回执和程序摘要保存在 `/tmp/auto-monitor-r02-desktop-final-20261205/`。

最终程序 SHA-256 为 `9ccd520c4bc8600b100cb59be58976ed420fca53d90be302fc4fda4a95faadf9`，仍位于 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`。原生回归为 `/tmp/auto-monitor-r02-rust-tests-final.log`、定向交接回归为 `/tmp/auto-monitor-r02-workflow-final.log`，浏览器回执为 `/tmp/auto-monitor-r02-browser-wait.log` 与 `/tmp/auto-monitor-r02-browser-lifecycle.log`。验收使用受控本地角色，远端模型调用为 0；macOS/Windows 现场验收和 R04–R15 仍保留在迁移缺口清单中。

## 工作区改版与 R04 验收配置

工作区采用分区侧栏、独立内容栏和统一表面令牌。任务详情按阶段、实际指标、模块/逐条验收、交付记录和执行配置组织；日志保持便于阅读的暗色区域。浅色为默认主题，深色选择在刷新后保留；桌面支持任务搜索及 Ctrl/Cmd+Enter 运行或恢复，Ctrl/Cmd+K 新建入口保留。窄屏改为顶部导航和横向任务条，创建弹窗保留原业务字段。没有添加标语、装饰进度或虚构示例任务。

R04 将 `agent.modules`、`agent.requirements` 贯通创建、HTTP/IPC/CLI、配置校验、原生持久化、角色上下文、覆盖审核、模块依赖、正式交付和验收视图。标准沿稳定编号关联真实候选与接收证据；最终需求验收使用只读派单，配置证据须有匹配当前候选的原始成功回执和文件摘要。未开启自动合并时仍校验自定义验收证据。旧配置、断点恢复和追加要求保留已接收模块，需求验收等待当前输入版本的最终验证；旧 Python 定义可继承，但其历史接收记录不直接认定为原生验收。完整字段与示例见 [多模块与逐条需求验收](native-acceptance.md)。

验证记录（2026-12-05）：

- `cargo test --workspace --exclude auto-monitor-desktop --locked --offline`：196 项通过、20 个子进程入口忽略。最终调整后，角色全量 42 项再次通过，规划验证 14 项通过（新增 200 条需求/检查编号容量回归），覆盖审核 5 项通过；包含断点恢复、追加要求保留成果、非法依赖、漏标准/检查、旧定义继承和缺证据不接收。
- `cargo fmt --check`、core/cli/web 的 Clippy `-D warnings`、macOS ARM64 core 交叉编译通过。交叉编译不代表 macOS 桌面运行验收。
- 最终 Web 资源的真实 Chrome 回归 8 项通过，覆盖 1100px 和 390px 下的 AI 多模块双仓交付、命令任务生命周期、等待恢复和旧任务续接；另验证浅色/深色切换与持久化、任务搜索、键盘运行和无页面横向溢出。截图实际核对了任务、概览和创建弹窗；布局/刷新原有检查通过。
- `AUTO_MONITOR_NATIVE_ACCEPTANCE=1 tools/verify-desktop-agent.sh` 在 glibc 2.28 主机启动最终 Tauri 单文件程序，使用真实窗口和 IPC 完成两个业务模块、两条需求、只读独立审查及 main/master 双仓交付，累计 8 次受控角色调用。最终清单中模块和需求均关联有效交付；测试未调用收费远端模型。

最终程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`d3151239a4c278ad302afde22f440b0f33a33ec741004036c6f0ef5aa512f744`。真实桌面状态、Git 记录、截图与程序摘要位于 `/tmp/auto-monitor-r04-desktop-20261205/`；界面截图位于 `/tmp/auto-monitor-r04-ui-evidence/`。回归原文保存在 `/tmp/auto-monitor-r04-workspace-tests.log`、`/tmp/auto-monitor-r04-role-final.log`、`/tmp/auto-monitor-r04-capacity-tests.log`、`/tmp/auto-monitor-r04-browser-final.log`、`/tmp/auto-monitor-r04-desktop-verify.log`。R05–R15 和 Windows/macOS 现场验收仍在迁移清单中，Python 兼容入口继续保留。

## R05：已有检查扫描、选择与预检

原生新建任务接通只读检查发现、显式选择及依赖预检，HTTP、Tauri 和 CLI 使用 `project_checks.rs`。扫描不执行项目代码；选择保留手填命令，创建时重新核对签名及实际 Git 工作副本，避免检查入口变化或未提交文件被静默遗漏。预检缺项不阻断任务创建，控制台保存带时间的初始观察，Watcher 只转交，Worker 准备环境并提供实际检查证据。桌面服务调用改为后台线程，避免文件读取或解释器探测占用窗口线程。使用方法、范围及局限见 [检查扫描说明](native-check-discovery.md)。

本轮完整原生回归 206 项通过、20 个子进程入口忽略；最终将预检快照移到控制台创建阶段后，两个扫描/真实执行/恢复回归再次通过。Clippy、格式检查及 macOS ARM64 core 交叉编译通过。CLI 的 acceptance-scan / acceptance-preflight 实际运行通过；预检 executed=false，未生成扫描测试的副作用文件。

真实 Chrome 的五组业务流程共 10 项通过，覆盖 1100px、390px 的扫描选择与实际测试交付、多模块及双仓交付、命令生命周期、旧任务续接和等待恢复。最终快照调整后，扫描流程两个宽度再次通过。新增检查包含手填命令保留、npm 缺依赖提示、入口变化后拒绝旧选择、重新扫描及实际执行已有 Node 测试。测试服务器清除继承的 NODE_TEST_CONTEXT，避免子项目 Node 测试因处在嵌套测试环境中而跳过；断言核对真实 TAP 输出，不仅检查退出码。

最终 Linux 便携程序在 glibc 2.28 主机通过真实 Tauri 窗口、只读审查及 main/master 双仓交付。`AUTO_MONITOR_NATIVE_SCAN_UI=1 tools/verify-desktop-agent.sh` 还实际打开新建任务，在原生 WebKit 页面填写路径、扫描、选择 Node 检查并预检；已查看截图，确认显示所发现入口、自动加入的命令及「运行前提已具备，尚未执行检查」。扫描项目中的副作用测试没有执行，也没有创建额外任务。原生验收采用固定 1040×720 窗口和真实鼠标操作，浏览器回归继续使用语义选择器。

最终程序仍为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`a416d79641f719a80d4de57e7e2c1b6349c433947bdcc93654469bba5f87a33d`。同一程序的原生状态、Git 记录、窗口截图和摘要在 `/tmp/auto-monitor-r05-desktop-final-20261205/`；浏览器截图在 `/tmp/auto-monitor-r05-ui-evidence/`，CLI 回执在 `/tmp/auto-monitor-r05-cli-20261205/`。原始结果见 `/tmp/auto-monitor-r05-workspace-tests.log`、`/tmp/auto-monitor-r05-final-lifecycle.log`、`/tmp/auto-monitor-r05-browser-final.log`、`/tmp/auto-monitor-r05-browser-scan-final.log` 和 `/tmp/auto-monitor-r05-desktop-final.log`。远端模型调用为 0，不替代真实模型及 Windows/macOS 桌面验收；剩余迁移从 R06 继续，Python 兼容入口保留。


## R06：全局与单任务巡检日程

2026-12-11 起原生日程已接管巡检：Web/桌面常驻进程每 30 秒检查一次，到期读取任务和工作流快照并保存报告，不再依赖 Paseo；关闭程序后不执行。此前的 Paseo 服务验收仅代表旧实现，当前验证边界见 [原生巡检说明](native-supervision.md)。

概览、任务详情及新建任务接通 Paseo 定时巡检，HTTP/IPC/CLI 共用 Cron、IANA 时区、执行器/模型、保存、暂停、恢复和刷新。日程更新保留原 ID 与暂停状态；配置意图和错误持久化，创建任务时可选日程失败仍保留任务并在其面板重试。并发保存及响应丢失不重复创建，服务不可用时明确标记，不以旧状态冒充运行。面板展开时才读取服务，后台线程处理 Tauri 网络操作。字段、操作与边界见 [原生巡检说明](native-supervision.md)。

最终程序新增无 GUI 的 `watch --data-dir ... --iterations 1 [--task ...]` 入口，直接只读任务快照，可在控制台写会话持锁时运行。Linux 便携入口向内层传递原始发行程序路径，日程不引用解压缓存、私有加载器或构建目录。内置 paseo-watch 技能区分原生和旧 Python 入口，明确只读巡检不写记录、不触发发布。

本轮验证：

- `cargo test --workspace --exclude auto-monitor-desktop --locked --offline`：211 项通过、21 个受控子进程入口或显式运行项忽略；最终状态接收调整后，巡检 5 项再次通过。Clippy `-D warnings`、macOS ARM64 core 交叉编译、格式及技能校验通过。
- 真实 Chrome 的六组业务流程 12 项及布局/刷新 5 项，共 17 项通过；覆盖 1100px、390px 的巡检保存、同 ID 更新、暂停、恢复、刷新持久化、新建失败保留和服务故障恢复，以及原有任务、交付、检查、历史续接与等待恢复。截图已实际核对，无页面横向溢出。
- `AUTO_MONITOR_NATIVE_SUPERVISION=1 tools/verify-desktop-agent.sh` 在 glibc 2.28 主机操作最终 Tauri 发行程序，完成真实 IPC、独立审查、main/master 双仓交付及全局日程保存。已查看实际窗口截图；日程提示引用同一 `.run`，无 DISPLAY 的只读巡检成功，持锁任务文件摘要不变。验收窗口定位允许任务切换后的标题，避免漏掉已经打开的窗口。
- 独立 Paseo daemon 实测日程 `4f26e36b` 的创建、暂停、同 ID 更新、恢复、时区及下次触发时间。最终保存后仍为 paused，`runs=[]`、`lastRunAt=null`；保留回执后删除该测试日程并停止独立服务，未操作用户默认 daemon。

最终程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`bfdb3d410331fcd183e21e0bea87b81792145941753cf21f01ae8215b1fe25fc`。同一程序的窗口截图、版本摘要和任务回执位于 `/tmp/auto-monitor-r06-desktop-final-20261205/`；浏览器截图位于 `/tmp/auto-monitor-r06-ui-evidence/`。真实服务回执位于 `/tmp/auto-monitor-r06-real-acceptance-20261205/`，最终状态为 `final-inspect.json`，清理回执为 `deleted.json`、`empty-list.json`、`stopped.txt`。原始验证日志为 `/tmp/auto-monitor-r06-workspace-tests.log`、`/tmp/auto-monitor-r06-tests-final.log`、`/tmp/auto-monitor-r06-clippy.log`、`/tmp/auto-monitor-r06-macos.log`、`/tmp/auto-monitor-r06-browser-regression.log` 和 `/tmp/auto-monitor-r06-native-acceptance-final.log`。

本轮远端模型调用为 0，未验证实际定时模型运行。Paseo 模型用量独立于开发任务预算；Codex auto/Claude plan 及只读提示不等于 OS 隔离，G11 仍保留。Windows/macOS 真实桌面、R07–R15 继续列为缺口，Python 兼容入口保留。


## R07：模型用量、费用与预算恢复

新建 AI 任务及运行上限接通 `max_tokens`、`max_cost_usd`，默认 0 为不限制。HTTP、Tauri 和 CLI 共用校验、累计计量、预算等待及自动恢复。详情展示已报告 Token、费用与各自未知次数，预算表单回填现有值并保留编辑草稿；不足已消耗量的上限会在对应表单报错，成功重试后清除。等待状态明确指出哪项预算达到上限或缺少哪种用量，避免只看到笼统失败。字段与边界见 [原生计量说明](native-metering.md)。

`provider_usage.rs` 只解析原生顶层终结事件，不信任助手、工具或结论中的计费自述；同一调用的完全重复事件去重，Codex 缓存输入不重复累加，费用按上游明确报告值累计。无用量时保留未知次数，不估算价格、不自动补写回执；Paseo 当前角色文本仍按未知处理。已捕获报告先沿原流程接收，达到限额只停止后续新增调用。追加预算或显式关闭对应限额后沿原候选继续，原暂停、停止及时间/调用限制保留。

累计计量绑定已入账调用编号，崩溃恢复只补记尚未入账的日志；原生旧检查点可从保留日志只读补算，旧任务续接继承已知、未知用量及原正数限额；演进各周期共用累计计量和原演进检查点。失败子进程及格式错误报告不会抹掉实际已报告用量。

本轮验证：完整 Rust 回归 217 项通过、21 个受控子进程入口或显式运行项忽略。最终补齐中断恢复的检查点预算同步后，48 项角色回归及 2 项计量回归再次通过，包含按 Token/费用暂停、原候选续接、未知费用、失败调用、实际中断恢复、旧检查点只读兼容及演进跨周期累计。Clippy `-D warnings`、格式检查和 macOS ARM64 core 交叉编译通过。真实 Chrome 业务、布局及刷新共 19 项通过，覆盖 1100px、390px 的创建、数值回填、两种预算等待、非法下调拒绝、刷新持久化、未知费用保留和自动交付，以及原有多仓验收、检查、日程和旧任务续接。界面截图已实际核对，未发生页面横向溢出。

最终便携程序在 glibc 2.28 主机通过 `AUTO_MONITOR_NATIVE_METERING=1 tools/verify-desktop-agent.sh` 的真实 Tauri 窗口、只读审查及 main/master 双仓交付。实际窗口显示 8 次受控调用、96 Token、0.16 美元，与工作流、检查点预算及发行程序只读 watch 结果一致；原始用量记录包含执行时间。持锁任务文件在无显示巡检前后摘要不变。最终截图、状态、Git 记录及同一程序的 SHA-256 位于 `/tmp/auto-monitor-r07-desktop-final-20261205/`，窗口截图已实际核对；原始日志为 `/tmp/auto-monitor-r07-native-final.log`。

回归新增预算流程已进入原生 CI，浏览器文件串行运行以避免多个 Chrome 同时争用验收资源；桌面检查在窗口可见后有界等待初始任务加载，避免把尚未生效的键盘输入当作运行失败。

最终 Linux 程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`a2974f194a755109300e95be28d6ae6617a9cce3fd7320ecca131ce1bbf74333`。Rust 原始日志为 `/tmp/auto-monitor-r07-workspace-tests.log`、`/tmp/auto-monitor-r07-accounting-final.log`；浏览器回执为 `/tmp/auto-monitor-r07-browser-release.log`，截图为 `/tmp/auto-monitor-r07-ui-evidence/`。Clippy、交叉编译及桌面构建回执分别为 `/tmp/auto-monitor-r07-clippy-final.log`、`/tmp/auto-monitor-r07-macos-final.log`、`/tmp/auto-monitor-r07-desktop-final.log`。

本轮使用受控子进程，远端模型调用为 0；用量数字来自实际执行的测试终结事件，不代表真实账户账单。限额在调用边界生效，不能保证单次调用不超出剩余额度；真实模型上报完整性与 Windows/macOS 桌面仍待现场验证。R08–R15 继续保留为缺口，Python 兼容入口保留。


## R08：进程限制与共享存储配额

AI 创建、运行上限、HTTP/IPC/CLI 接通单进程内存、单文件、Git 历史、本机会话库及共享编译缓存的 MB 上限，均默认 0 为不限制。资源面板按类别展示时间、共享根目录、用量及不完整统计；展开和手动刷新复用同一服务，普通列表轮询只读已保存的观察，保留共享目录展开状态。字段和平台语义见 [原生资源限制](native-resource-limits.md)。

直接角色由原生系统调用设置继承的 POSIX 地址空间及文件限制，父进程保持不变。Windows 挂起启动后登记 Job 再恢复，提供单进程提交内存限制、停止与超时的后代结束路径。Windows 单文件硬上限明确拒绝；Paseo daemon 不能继承 CLI 进程上限，配置时拒绝这种组合，不假报限制生效。角色上下文与执行回执保留当前限制；Linux `SIGXFSZ` 及 Bubblewrap 转交的退出码 153 会等待配置变更，不反复消耗裁判调用。

共享统计只读文件元数据，不跟随符号链接、不重复计算重叠根目录；目录发现、遍历时间和条目数均有界。不完整统计不能作为零用量放行。达到共享配额时保留候选和证据，运行中的直接角色约每十秒复核并停止超限调用；释放空间或更新限额后按原探测调度继续。已登记缓存的安全清理规则保留，未知缓存、Git 历史和会话库不会被自动删除。CLI 的 `tasks resource-usage` 可在控制台持有写会话期间读取统计。

本轮验证：

- 完整原生回归 225 项通过、22 个受控子进程入口或显式运行项忽略；补齐活动 Worker 超限和 Bubblewrap 文件限制恢复后，最终 53 项角色回归与 5 项进程/配额回归再次通过（3 个子进程入口忽略）。覆盖超大内存申请拒绝、文件限制继承、父进程不变、停止后代、共享历史零调用等待、配置调整恢复、未知缓存保留、活动调用停止和释放空间后续跑。普通 EFBIG 错误继续由既有角色失败流程处理，不以 stderr 自述代替系统退出状态。
- core/cli/web Clippy `-D warnings`、格式检查、macOS ARM64 core 交叉编译和 Windows GNU core 全目标交叉编译通过。交叉编译不代表相应系统已完成真实运行验收。
- 页面、布局和刷新共 21 项已验证：新资源流程两个宽度通过，其他原有流程 19 项中两项因新增内存标签与旧资源文字断言冲突而修正为状态区域定位，两个宽度复测通过。覆盖 1100px、390px 的配置、共享统计、刷新持久化、额度等待、自动交付和 Paseo 无法继承进程上限时的明确拒绝。截图已实际核对，无横向溢出。

Rust 原文在 `/tmp/auto-monitor-r08-workspace-tests.log`、`/tmp/auto-monitor-r08-role-final.log`；页面原文在 `/tmp/auto-monitor-r08-browser-regression.log`、`/tmp/auto-monitor-r08-browser-agent-final.log`，新资源流程回执为 `/tmp/auto-monitor-r08-browser-resources.log`，截图为 `/tmp/auto-monitor-r08-ui-evidence/`。最终 Clippy 与两个目标编译回执为 `/tmp/auto-monitor-r08-clippy-complete.log`、`/tmp/auto-monitor-r08-macos-complete.log`、`/tmp/auto-monitor-r08-windows-complete.log`，打包回执为 `/tmp/auto-monitor-r08-desktop-complete.log`。

最终程序在 glibc 2.28 主机以 `AUTO_MONITOR_NATIVE_RESOURCES=1 tools/verify-desktop-agent.sh` 完成真实窗口、IPC、只读审查和 main/master 双仓交付；单文件 16 MB、Git 历史 16 MB 及共享缓存 64 MB 进入实际角色上下文与执行回执。已实际打开资源面板并刷新，共享统计具备时间和根目录；控制台持锁时 CLI 查询及无 GUI watch 均成功，任务文件摘要保持不变。相同程序的窗口截图、状态、Git 记录、统计和二进制摘要位于 `/tmp/auto-monitor-r08-desktop-final-20261206/`，原始日志为 `/tmp/auto-monitor-r08-native-complete.log`。

最终程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`c207f43854c5cb335c28781867c54c92b3d8060f5db43fd1c365ab203dfba2ce`。本轮远端模型调用为 0；共享存储是有界观察，扫描间隔内仍可能增长，未承诺文件系统硬配额。macOS/Windows 现场运行、Windows 单文件硬上限、Paseo daemon 等效隔离仍保留为平台缺口；剩余业务迁移从 R09 继续，Python 兼容入口保留。

## R09：开发预览与测试后端

2026-12-06，将旧版 Vite 预览迁入 Rust 会话与共享页面。任务详情的「项目预览」统一选择仓库、静态/Vite 类型、相对目录和可选测试后端，支持启动、停止、刷新与独立窗口。偏好、状态和有界失败日志持久化；缺少后端或依赖时保留具体原因，补齐后沿同一配置重试。预览操作不占用 Worker 的运行权限或模型预算。

Vite 使用项目现有 Node/Vite 依赖，执行真实模块转换并更新已有代理规则的后端目标。源码快照放在原仓库 `target/auto-monitor-shared`，稳定路径复用 Vite 缓存；停止或失败后清理源码和当次运行文件，活动预览通过租约免受缓存清理影响。服务使用回环随机端口，多预览可并行；修正了 Vite 6 对端口 0 的默认端口回退。共享依赖和项目插件不构成操作系统隔离，配置、清理边界及操作说明见 [原生开发预览](native-development-preview.md)。

验证回执：

- Rust 工作区回归 229 项通过，原文 `/tmp/auto-monitor-r09-workspace-tests.log`。新增预览定向测试包含真实 Vite 的并行端口、代理、TypeScript 转换及清理，四项通过，原文 `/tmp/auto-monitor-r09-preview-tests.log`。
- Clippy 与 Windows GNU、macOS ARM64 核心全目标编译通过，分别见 `/tmp/auto-monitor-r09-clippy.log`、`/tmp/auto-monitor-r09-windows.log`、`/tmp/auto-monitor-r09-macos.log`。
- 浏览器回归共 23 项，其中 19 项其他业务的通过结果保存在 `/tmp/auto-monitor-r09-browser-final.log`；该日志还保留了随后已修正的预览控件名称失败。受影响的双仓静态预览与 Vite 宽窄屏四项重跑全部通过，见 `/tmp/auto-monitor-r09-browser-preview-final.log`。状态轮询保持焦点的新增断言与 Vite 全流程再次通过，见 `/tmp/auto-monitor-r09-browser-focus-final.log`。实际截图位于 `/tmp/auto-monitor-r09-ui-evidence/`。
- 最终发行程序在宿主 glibc 2.28 上完成真实 Tauri 窗口验收：双仓交付合并、持锁只读巡检、键盘启动 Vite、实际 TypeScript 响应，以及点击停止后的端口关闭、源码清理和缓存保留。状态、模块响应、截图及程序摘要位于 `/tmp/auto-monitor-r09-desktop-verified-20261206/`，原始日志为 `/tmp/auto-monitor-r09-desktop-verified.log`。

最终程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`a56705e881c034d0988cce1eee98236145f28a3b08d41e70330c5e5ffc590430`，与真实桌面回执记录一致。

本轮远端模型调用为 0。Windows/macOS 仅完成核心编译，真实桌面预览、Node/Vite 环境与发行验收仍待对应平台现场核对；R10–R15 继续列为业务迁移缺口，Python 兼容入口保留。

## R10：运行中追加需求与输入恢复

2026-12-06，接通任务运行期间的追加需求、图片/文档和后续队列，以及可选的「保存后暂停」。Web、Tauri 与 CLI 使用同一持久化输入通道；控制台持锁时 CLI 投递内容，角色仍由原任务执行。输入单独保存，不覆盖执行线程的活动配置或检查点；当前报告接收后应用追加内容，后续队列在当前交付结束后执行。消息编号与输入版本事务支持中断恢复，保留已验收工作和累计预算。

修订规划时，Reviewer 获得完整未验收派单和追加记录，明确保留、修改或撤销旧派单。新输入重新建立保留候选的执行基线，修正此前将已提交代码误判为新只读派单越界的问题。附件由任务独立保存，并发提交统一预留附件和队列容量。若需求已保存但准备工作副本失败，回执明确返回保存成功与应用失败原因，修复后继续原消息。操作和协议说明见 [运行中追加需求](native-live-inputs.md)。

验证记录：

- 工作区回归 234 项通过，原文 `/tmp/auto-monitor-r10-workspace-final.log`；随后补充的工作副本准备失败回归单独通过，原文 `/tmp/auto-monitor-r10-input-failure.log`。输入测试覆盖活动绑定不变、附件独立保存、按序应用、保存后暂停、重开恢复、事务确认前中断、并发容量及最终完成边界；新增 CLI 测试确认持锁投递和空闲监听器接收。
- Clippy、Windows GNU 与 macOS ARM64 核心全目标编译通过，见 `/tmp/auto-monitor-r10-clippy-final.log`、`/tmp/auto-monitor-r10-windows-final.log` 和 `/tmp/auto-monitor-r10-macos-final.log`。
- 真实 Chrome 共 25 项回归全部通过，原文 `/tmp/auto-monitor-r10-browser-final.log`。1100px、390px 下实测运行中追加、上传附件、刷新、暂停、恢复和最终交付；只读补验复用原 Worker 候选，没有为新要求重复实施该候选。其余任务控制、旧任务迁移、扫描、用量、配额、巡检及 Vite 预览同时回归。截图位于 `/tmp/auto-monitor-r10-ui-evidence/`。
- 最终发行程序在 glibc 2.28 上完成真实 Tauri 验收：使用窗口输入并保存活动任务的新需求，核对保存时调用数仍为 3、输入尚未改变活动绑定；角色结束后应用一次，原版本候选保留，双仓交付分别合回 main/master。另核对发行程序持锁时的只读 watch。状态、Git 记录、截图与程序摘要位于 `/tmp/auto-monitor-r10-desktop-verified-20261206/`，原文 `/tmp/auto-monitor-r10-desktop-verified.log`。

最终程序仍为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`a768e0d340fec31064579f803adcac4362ffb7b47fff3b12ef33de64954400a4`，与真实窗口回执一致。本轮远端模型调用为 0；其他系统仅完成核心交叉编译，Windows/macOS 的真实桌面与安装发行仍待现场验证。R11–R15 继续保留为业务迁移缺口，Python 兼容入口保留。

## R11：归档、恢复与报告修正

2026-12-06，补齐原生任务管理的共享页面：任务详情可归档或删除记录，侧栏可查看归档、分页读取原始日志及检查点，并恢复到活动列表。删除沿用保留证据的既有行为，以已移除状态区分；归档停止项目预览并保留暂停控制。恢复不调用模型、不重新验收或重做候选，完成任务保留完成状态，其余任务保持暂停，编号冲突不覆盖现有记录。

角色报告修正入口可读取待处理报告和无效报告，包括等待阶段的原规划报告。共享页面校验 JSON 并绑定读取时的版本摘要，后端校验协议与任务/候选/输入版本；旧页面提交会被拒绝，编辑内容保留。用户可保存或保存后沿原候选续审。每次修正保存原文、替换内容、时间与操作者，原始报告和日志不改动；修正事务可在审计写入中断后恢复。保存修正不代表验收通过，后续仍经过实际检查和接收流程。操作与接口说明见 [原生任务管理](native-task-management.md)。

验证记录：

- 最终工作区回归 242 项通过，原文 `/tmp/auto-monitor-r11-workspace-final.log`。覆盖归档后重开、证据和日志保留、预览退出、恢复不自动运行、编号冲突、损坏记录、旧报告拒绝、原始输出保留、用户修正审计、候选续接、事务中断恢复，以及无效规划报告从等待阶段修正；CLI 同时验证归档、详情和恢复。
- Clippy 与 Windows GNU、macOS ARM64 核心全目标编译通过，见 `/tmp/auto-monitor-r11-clippy-final.log`、`/tmp/auto-monitor-r11-windows-final.log` 和 `/tmp/auto-monitor-r11-macos-final.log`。
- 浏览器回归共 27 个场景都有通过回执：整批运行 `/tmp/auto-monitor-r11-browser-final.log` 记录 24 项通过后进程提前结束，尚未返回的窄屏 Vite 与两项等待恢复在 `/tmp/auto-monitor-r11-browser-remaining.log` 单独补验，三项全部通过。新增真实 Chrome 宽窄屏验收通过，原文 `/tmp/auto-monitor-r11-browser-management.log`。实际操作包括归档、恢复、读取旧日志、删除、刷新、非法 JSON、版本冲突和保存后续审；修正后只新增最终验证的两次调用，未重复执行已交付的 Worker，保留原始报告和唯一用户修正记录。页面截图位于 `/tmp/auto-monitor-r11-ui-evidence/`。
- 最终 `.run` 在宿主 glibc 2.28 上通过真实 Tauri 窗口的归档与恢复操作。双仓 Git 交付、持锁只读 watch 与原有闭环同时通过；归档前后、恢复前后的工作流 SHA-256 一致，调用数和交付记录不变。状态、日志、Git 记录、截图和程序摘要保存在 `/tmp/auto-monitor-r11-desktop-verified-20261206/`，原文 `/tmp/auto-monitor-r11-desktop-verified.log`。报告编辑的页面操作由 Chrome 验收，报告事务与原候选续接由原生核心回归验证。

最终程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`986a3d6c138a7b5bd864005878ec43c3476e3318040a81b8c157e4d42fe3bb69`，与真实桌面回执一致。本轮远端模型调用为 0；Windows/macOS 的真实桌面、安装发行与原有隔离缺口仍待现场验证。R12–R15 继续保留为业务迁移缺口，Python 兼容入口保留。

## R12：执行器设置回填与接口类型

2026-12-06，设置窗口补齐路径、模型、服务地址、认证方式和 Kimi 接口类型的回填，使用后端目录提供包括 Paseo 在内的执行器选项。状态表折叠显示，当前配置先呈现；名称选择按钮和下拉框有明确可访问名称，窄屏操作区按整按钮换行。

新增显式单执行器编辑读取，普通 `settings` 摘要继续脱敏，密钥不回传；只提交变化字段，保留未知扩展、启用标记、其他执行器和空白密钥对应的原值。各执行器的窗口内草稿独立，检测版本不覆盖编辑内容，关闭窗口清理密钥草稿。保存时在文件锁内核对版本摘要，拒绝旧页面覆盖同一执行器的新配置；读取失败禁用保存，保存成功但后续读取失败时仍明确显示已保存。接口能力限制、密钥保留和显式清除说明见 [原生执行器设置](native-provider-settings.md)。

验证记录：

- 工作区 246 项 Rust 回归通过，原文 `/tmp/auto-monitor-r12-workspace-final.log`。设置与凭据定向结果见 `/tmp/auto-monitor-r12-settings-final.log`；验证选定字段读取、普通摘要与编辑结果不回传密钥、未知字段保留、旧版本拒绝、不同执行器独立更新，以及 Kimi 的 `kimi`、`openai`、`anthropic` 配置实际进入受控子进程。
- Clippy 与 Windows GNU、macOS ARM64 核心全目标编译通过，见 `/tmp/auto-monitor-r12-clippy.log`、`/tmp/auto-monitor-r12-windows.log` 和 `/tmp/auto-monitor-r12-macos.log`。初次工作区运行在页面继续修改时发生嵌入 HTML 与源码读取版本不一致，稳定资源后完整重跑通过；未放宽原有页面一致性断言。
- 真实 Chrome 29 项完整回归通过，原文 `/tmp/auto-monitor-r12-browser-final.log`。1100px 和 390px 下实测执行器切换、草稿隔离、字段保存、检测保留草稿、关闭重开、外部修改冲突、异步旧响应、读取失败恢复和显式清除密钥；原有任务创建使用保存模型并完成实际 Git 交付。随后补充的“保存成功但重新读取失败”两项宽窄屏回归再次通过，见 `/tmp/auto-monitor-r12-browser-settings-recovery.log`。截图保存在 `/tmp/auto-monitor-r12-ui-evidence/`。
- 最终 `.run` 在 glibc 2.28 上完成真实 Tauri 操作：读取已有设置，在窗口内修改模型并提交，关闭重开后核对新值；程序实际保存的其他字段、密钥和其他执行器与原配置完全一致。原有双仓提交合并和持锁只读巡检同时通过。状态、截图、Git 记录及程序摘要位于 `/tmp/auto-monitor-r12-desktop-final-20261206/`，原文 `/tmp/auto-monitor-r12-desktop-final.log`。

最终程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`c24b572ec42d7222bddbdccca98643459956aa15e514300ce164aa1790a5e9a2`，与真实桌面回执一致。本轮远端模型调用为 0，没有执行真实依赖安装。Windows/macOS 真实桌面、安装发行与既有隔离缺口继续保留，R13–R15 尚待迁移，Python 兼容入口保留。

## R13：离线诊断与角色执行参数

2026-12-06，新建和已有 AI 任务接通单轮时限、空闲时限、网络重试计时、重试间隔及单轮输出上限。页面以 MB 显示输出上限，支持后台已有的较小字节值；HTTP、IPC 与 CLI 共用校验和持久化。修改参数不重规划、不清除候选或已捕获证据，不重置累计预算，每轮上下文及执行记录保存生效值。单轮时限为 0 时仍受任务总运行预算约束。

传输观察器在直接角色进程中识别重连与上游错误，限制连续网络等待，并沿保存阶段有限恢复；认证和业务失败保持原有路径。角色重连后成功退出，不因日志中的旧重连提示触发传输重试。相同等待最多自动恢复三次，次数、退避与候选绑定可在重开后复用；暂停、停止和配额继续生效。Watcher 仍只负责协议和流转，Worker 执行检查，Reviewer 判断验收。

任务详情与执行器设置提供按需离线诊断，CLI 与便携桌面程序共享 `doctor`，控制台持锁时也可使用。诊断不启动工具、模型、安装或项目脚本，不尝试写项目；显示工具路径及权限线索，明确未验证的登录、网络、版本、写入与平台隔离能力。Paseo daemon 的空闲、输出和网络限制仍只覆盖前台 CLI，不能将其当作后台会话的等效限制。配置、恢复和接口说明见 [执行参数与离线诊断](native-execution-settings.md)。

验证记录：

- 工作区回归 256 项通过，原文 `/tmp/auto-monitor-r13-workspace-final.log`。随后诊断共享命令入口和成功重连判定补齐后，任务工作流 69 项、CLI 管理 7 项及离线诊断 2 项定向回归通过，分别见 `/tmp/auto-monitor-r13-policy-final.log`、`/tmp/auto-monitor-r13-headless.log`、`/tmp/auto-monitor-r13-doctor-final.log`。覆盖真实空闲/输出终止、原候选续审、认证排除、重开后三次上限、暂停保护、配置拒绝不部分保存及诊断不执行已配置工具。
- 最终 Clippy 与 Windows GNU、macOS ARM64 核心全目标编译通过，见 `/tmp/auto-monitor-r13-clippy-delivery.log`、`/tmp/auto-monitor-r13-windows-delivery.log` 和 `/tmp/auto-monitor-r13-macos-delivery.log`。
- 真实 Chrome 31 个场景全部有通过回执。整批进程未正常返回总报告，之后保留已返回的 13 项结果，将其余 16 项逐文件补验，并单独核对 Vite 两项完整结束；原文分别为 `/tmp/auto-monitor-r13-browser-core.log`、`/tmp/auto-monitor-r13-browser-remaining.log` 和 `/tmp/auto-monitor-r13-browser-vite.log`。1100px/390px 实测参数创建、精确输出 MB、保存与刷新、运行中诊断、重连后只续审原候选、设置内全局诊断；原有创建、追加、用量、资源、扫描、归档、设置及预览同时有回执。截图位于 `/tmp/auto-monitor-r13-ui-evidence/`，已查看宽窄屏参数和诊断结果。CI 改为逐文件运行，单独报告每个入口的结束状态。
- 最终 `.run` 在宿主 glibc 2.28 上完成真实 Tauri 操作：设置保存重开、点击环境诊断、通过剪贴板读取页面实际结果，并核对无 GUI doctor 的角色/项目范围及零模型调用。原有双仓交付分别合回 main/master，持锁只读 watch 也通过。状态、选中文本、截图、Git 记录和程序摘要保存在 `/tmp/auto-monitor-r13-desktop-delivery-20261206/`，原文 `/tmp/auto-monitor-r13-desktop-delivery.log`。执行参数表单的创建、保存与刷新由真实 Chrome 验收，共用 IPC/HTTP 的实际执行限制由核心子进程回归覆盖。

最终程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`7bfb5df63c758087b9cf863d8fc99143e97a37895662d50ef4cc895fb0e13d0c`，与真实桌面回执一致。本轮远端模型调用为 0，没有执行依赖安装。Windows/macOS 真实桌面、安装发行与既有隔离缺口继续保留，R14–R15 尚待迁移，Python 兼容入口保留。

## R14：业务进度、Git 详情与审计引用

2026-12-06，任务详情的「业务交付」接通派单、模块、仓库、检查、证据和交付时间，按模块筛选，并沿用既有逐条需求验收。Git 详情实际读取交付提交、候选树、作者、时间、差异及原分支是否仍包含该提交。新增的小型 Git 审计树只保存 Worker/Reviewer 报告与版本、证据绑定，按摘要校验不可变结论；不重复存储源码、构建缓存，不把修改后的本地报告冒充原结论。新旧任务共用页面，保留原始报告语言，界面支持中英文。

审计维护支持先预览后执行、隐藏引用迁移、完整验证的 bundle 归档及恢复，保护状态变化、外部引用修改、活动工作副本、待接收报告和恢复事务；不改业务分支、源码、用户索引或累计用量。引用/索引事务可沿原交付恢复，不重新派单或执行模型。导入的 Python 旧任务可兼容读取 Git 内历史结论并迁移、归档或恢复其审计引用，核对来源、结束报告、原状态和锁；只维护已完成任务，原目录和导入快照不改写，不冒充原生验收。CLI 支持在控制台持锁时读取进度、Git 详情及预览，修改继续受写锁约束。操作与限制见 [业务进度与审计历史](native-business-history.md)。

验证记录：

- 最终全工作区 267 项 Rust 回归通过，原文 `/tmp/auto-monitor-r14-workspace-verified.log`。覆盖真实交付与原有恢复、Git 内结论不受本地报告修改影响、非法交付拒绝、worktree 清理后读取、完整 bundle 校验、摘要损坏拒绝、Git GC 后恢复、旧审计分支的工作副本保护、迁移中断续接、持久化审计事务恢复、未完成任务保护，以及 CLI 持锁读取。旧 Python 真实引用的迁移/归档/恢复、原检查点和索引不变、活动锁和变更来源拒绝、当前分支真实包含关系由 `legacy_audit` 回归覆盖；历史关闭声明被拒绝时不会显示为已接收。
- Clippy 与 Windows GNU、macOS ARM64 核心全目标编译通过，原文 `/tmp/auto-monitor-r14-clippy-verified.log`、`/tmp/auto-monitor-r14-windows-verified.log` 和 `/tmp/auto-monitor-r14-macos-verified.log`。其他平台真实 Git 操作与窗口仍需现场验证。
- 真实 Chrome 按文件完成 33 个场景，原文 `/tmp/auto-monitor-r14-browser-final.log`，每个文件均返回正常结束；新增 1100px/390px 操作涵盖未完成与已可用区分、模块筛选、时间、实际 Git 差异和结论、未完成任务禁用归档、归档后恢复、旧预览拒绝与刷新。随后补齐新控件中英文，并再次通过新增两项宽窄屏场景，核对标题/按钮翻译及角色原文保留，见 `/tmp/auto-monitor-r14-browser-history-verified.log`。截图位于 `/tmp/auto-monitor-r14-ui-evidence/`，已实际查看宽屏列表与窄屏 Git 详情。
- 最终 `.run` 在 glibc 2.28 上完成真实 Tauri 窗口操作：打开业务交付、点击 API 仓库提交，通过实际选中文本核对完整提交号、已校验结论及 Worker/Reviewer 内容。控制台持锁时 CLI 的业务进度和 Git 详情也通过，查看前后工作流 SHA-256 不变；双仓真实交付合回 main/master、只读 watch 同时通过。原文 `/tmp/auto-monitor-r14-desktop-accepted.log`，状态、Git 记录、窗口截图、选中文本和程序摘要位于 `/tmp/auto-monitor-r14-desktop-accepted-20261206/`。

最终程序为 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256：`0850a3f8bb9f573f30e54aede9477983db137e0269919312513bdc65d73878de`，与真实窗口回执一致。本轮远端模型调用为 0，未安装新依赖。R15 的按轮次/时间保留、归档过期及资源展示继续迁移；Windows/macOS 发行与真实桌面、Paseo daemon 等效限制和既有平台隔离缺口仍保留，Python 兼容入口继续保留。

## 日志保留、资源观察和三平台 CI

R15 接通全局/任务日志策略、归档日志预览与事务清理、聚合上限、裁剪分页和下载标识，以及 CPU/磁盘/子进程树。操作见 [日志保留](native-retention.md)。Windows/macOS 真实桌面操作、安装包及可选签名流程已配置到 [GitHub Actions](native-github-actions.md)，真实结果仍须等待 GitHub 推送认证恢复后执行。Python 兼容入口继续保留。

工作区底部常驻需求输入框，支持图片和文档；提交后先调用 Reviewer 独立分析，再追加到队列尾部。分析不修改当前派单，具体流程见下文。独立“需求”页完整展示当前生效需求、待应用输入与后续队列，支持刷新。桌面侧栏通过分隔条拖动或方向键调整宽度并保存，任务列表单独上下滚动。

“打开目录”可浏览并选择普通文件夹或 Git 仓库，再填写需求开始开发。普通目录不需要初始化 Git、首次提交或配置用户信息；内部版本快照保存在任务数据区，Reviewer 接收且证据齐备后写回原目录，界面标为“改动已写回项目目录”。已有 Git 仓库继续使用原分支交付。普通目录写回前核对所有受影响文件，发现外部修改或符号链接时保留候选并报告具体路径；不覆盖用户的新改动。忽略依赖和编译缓存目录，快照受任务存储上限限制。任务数据区必须位于普通项目目录之外，删除任务只清理内部快照与记录，不删除原项目。

底部需求输入框通过“分析并加入队列”启动当前配置的 Reviewer 独立只读分析。分析使用保留版本的快照和当前完整需求、已有交付、队列及附件，不改动运行中的 Worker 候选或派单；报告包含自然语言结论与可执行需求，系统保留原文并作为一个完整条目追加到队列尾部。需求页显示分析中、已入队和失败状态，支持取消与重试；失败或重启中断不把原文直接入队。相同请求重试只入队一次，已保存报告可沿原回执完成入队。分析调用、时长及实际模型用量计入任务累计预算，不自动启动尚未运行、暂停或停止的任务；正式执行时仍由 Reviewer 拆分派单。旧 directions/queue 接口保留兼容性。
