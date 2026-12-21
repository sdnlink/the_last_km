# 原生执行器设置

## 任务角色的接入方式

应用设置已保存 API Key 模式时，Worker、Reviewer、Referee 显示“已配置 API 接入（通过 CLI 执行）”，并提供“改用 CLI”。这里只说明配置存在，不代表接口已经实测连通；模型调用仍由既有 CLI 桥接执行，不是新增的 HTTP 模型执行器。

每个角色独立保存 `connection_mode`：缺省、空字符串或 `settings` 沿用应用执行器配置；`cli` 只使用该角色程序及本机 CLI 登录、配置与环境，不注入本应用保存的 API Key、服务地址或默认模型。显式角色模型仍保留。可以“改用应用 API”切回，不修改全局设置或其他角色。API 目录不能作为 CLI 模型可用性证据；切换时保留手填模型，目录和推理强度按实际来源更新。仅 API 的 GLM/DeepSeek 及 MCP/adapter 不接受 `cli` 方式。

侧栏「执行器」沿用共享设置窗口，Web 和 Tauri 使用同一读取与保存服务。选择执行器后，回填已保存的可执行文件路径、模型、认证方式与服务地址；Kimi 额外回填 `kimi`、`openai` 或 `anthropic` 接口类型。下拉列表来自后端执行器目录，包含 Paseo；也可展开「执行器状态」后按名称选择，支持键盘操作。

## 编辑和保存

切换执行器时，窗口内按执行器分别保留尚未保存的草稿；模型、接口地址和密钥输入不会带入另一个执行器。点击「重新读取」会用该执行器最新配置替换本地草稿。检测版本和安装操作重新加载发现状态，但不覆盖正在编辑的设置；没有对应安装或认证能力的选项禁用，不隐式改用其他执行器。

保存只提交相对于读取值发生变化的字段，未修改的字段、其他执行器、未知扩展字段及原有启用标记保持不变。空白的可执行文件配置表示继续使用自动发现，页面以占位文字显示已发现路径，不把它静默写成固定路径。保存失败保留草稿；保存后重新读取实际落盘值。关闭窗口会清理窗口内草稿及密钥输入。

读取时返回该执行器的版本摘要，保存时在设置文件锁内再次核对。如果另一个窗口或进程修改了同一个执行器，包括替换密钥，会拒绝旧版本覆盖，并保留当前草稿。修改其他执行器不会阻止本执行器保存。「重新读取」后可核对新值再修改保存。旧接口不提供版本摘要的调用仍保留兼容。

## 凭据

`config` / `agents` / `doctor` 中的 `settings` 摘要仍只返回启用及凭据是否存在等标记，不增加已保存的模型、接口地址和密钥原文；原有执行器发现路径和模型目录继续保留。设置窗口通过显式 `agents-profile` 请求，只读取指定执行器的非密钥配置字段。未知执行器被拒绝；未知扩展字段不回传，未选执行器的内容不混入结果。

保存的 API Key 不回填，只显示已保存标记。密钥输入留空表示保留已有值；勾选「清除已保存密钥」才删除。认证方式切回已有登录不隐式删除密钥。手工编辑的旧配置若在服务地址中嵌入账号密码、查询参数或片段，编辑读取会拒绝并说明修复方式，不回显该地址。

Paseo、Cursor、Antigravity 只提供已有登录；服务地址只在后端支持自定义地址的执行器上显示；Kimi 接口类型只在 Kimi 显示。Paseo daemon 的模型账户配置仍由对应服务管理，此处不会保存 daemon 的私有凭据或把 CLI 认证能力当作 daemon 认证能力。

## 接口与验证

`agents-profile` 沿现有 HTTP `/api/service/agents-profile` 和 Tauri `service_operation`：

```json
{"provider":"kimi"}
```

返回 `id`、`profile`、`api_key_set`、`revision` 和可选能力；`profile` 只包含 `executable`、`model`、`endpoint`、`auth_mode`、`provider_type`、`enabled`。`agents-save` 的单执行器更新可携带 `revision`，与现有的字段合并、空密钥保留及 `clear_api_key` 共用校验和原子保存。

`provider_settings` 测试验证字段回填所需的读取、普通摘要保持脱敏、未知字段保留、旧版本拒绝、不同执行器独立更新，以及保存的 Kimi 接口/模型/地址/凭据实际传入子进程。`provider_credentials` 继续验证凭据隔离与日志脱敏。

`web/tests/settings.spec.mjs` 用真实 Chrome、HTTP 和本地版本检查程序，验证 1100px、390px 下的切换、草稿、保存、检测、重开、外部修改冲突、异步旧响应、读取失败恢复及显式清除密钥。测试不调用模型或执行依赖安装。Linux 最终发行程序验收与 Windows/macOS 核心编译结果分别记录；其他平台真实桌面仍待现场核对。

## 角色路径自动识别

新建 AI 任务时，Worker、Reviewer、Referee 按所选执行器自动填入可执行路径。没有默认 Codex、也尚未填写模型或选择执行器时，选择已发现且启用的可用类型。用户填写的模型与自定义路径保持原值；异步识别返回后也不会覆盖期间的新输入。切换类型只更新自动填入的路径。可点“自动识别执行器”重新扫描，未发现时说明缺项，MCP 角色隐藏 CLI 路径并使用已保存的服务。

## 后台安装

点击「安装」会创建后台任务，立即返回编号；设置窗口显示状态、开始或结束时间及最近 16 KiB 输出。安装期间可切换执行器、关闭设置或刷新页面，再次打开后继续读取同一任务。相同执行器的活动安装复用原编号；Claude、GLM、DeepSeek 共用同一个 Claude Code 安装任务。最多同时安装两个执行器，保留最近 30 条记录，不自动重复安装已发现的 CLI。

npm 执行器继续安装到数据目录 `agent-tools/npm`。Grok、Hermes、Antigravity 补齐官方脚本入口：[Grok](https://x.ai/cli/install.sh)、[Hermes](https://hermes-agent.nousresearch.com/docs/getting-started/installation)、[Antigravity](https://antigravity.google/docs/getting-started/?tab=cli)。Unix 使用 Bash；Windows 的 Hermes、Antigravity 使用 PowerShell，Grok 需要 Git Bash。Hermes 使用非交互参数，不自动配置模型账户。官方脚本的实际安装位置和外部依赖由上游维护，程序结束后重新发现 CLI；未发现时保留输出并提示检测路径。补充识别 Hermes 与 Windows Antigravity 的默认目录。

单次安装总时限 10 分钟、无输出时限 90 秒、输出采集上限 2 MiB。进度落盘前遮蔽已配置 API Key 及继承环境中的密钥、令牌、密码值，并通过共用诊断规则过滤未登记的 Bearer、密码键值及 HTTP/SOCKS 地址凭据；旧安装记录读取时同样过滤。临时下载脚本在结束后删除，安装好的程序保留。退出程序时请求停止受管安装进程；异常退出遗留的活动记录标为中断，保留现场，不自动重放官方脚本。重试由用户显式发起，不覆盖模型和登录设置。

HTTP `/api/service/agents-install` 与 Tauri `service_operation` 接收 `{"provider":"codex"}`，返回安装任务；`agents-installations` 查询任务，可按 provider 筛选。CLI `agents-install --data-dir <目录> --file <请求.json>` 持续输出状态变化，成功返回 0，安装失败返回 1；`agents-installations --data-dir <目录>` 只读查询，控制台持锁时也可使用。

本地及 CI 回归使用受控 npm 子进程和本地脚本，不在开发机自动下载安装第三方执行器，也不调用收费模型。它们覆盖实际输出、脱敏、并发限制、失败重试、页面刷新和进程重开；不能代表每个官方安装器、网络或模型账户都已实测可用。

`agents-discover` HTTP/IPC 服务只读取执行器设置、私有安装目录、PATH 和常见本机安装位置，不运行版本命令或模型。桌面启动未加载 shell 配置时，也检查 npm、Volta、pnpm、NVM 等常见目录；目录枚举有界，不执行 shell 初始化文件。NVM 多版本按版本号选择。显式设置的执行器路径仍优先，路径失效不会偷偷换成另一份同类程序。

启动直接角色时，在未指定 PATH 的情况下加入程序及其真实目标所在目录、已知本机工具目录，避免找到 CLI 后却因 GUI 的 PATH 缺少 Node 解释器而失败。显式构建 PATH 和 MCP 环境 PATH 保持优先。

MCP 离线诊断按服务配置和传输类型检查，显示“已配置”，不将空 CLI 路径报成缺少执行器，不把配置存在表述为已连接或模型可调用。普通命令任务仍要求真实的绝对程序与工作目录。


## 精简任务表单

新建任务默认展示 Worker/Reviewer 的执行器与模型，自动识别路径；不再常驻三个角色的技术表单。裁判、路径覆盖、Paseo 后端、推理强度和 MCP 参数模板收进“高级角色配置”；累计预算、进程资源、超时及输出上限收进“运行设置”，沿用已保存或项目默认值。用户无需展开即可创建普通开发任务或已配置的 MCP 任务。缺少执行器时在创建错误中说明准备方式；高级参数存在无效值时自动展开所属配置定位字段。

高级配置可保留原有手动覆盖能力。用户明确清空可选 Referee 后不会在创建前的再次识别中被重新启用。重复打开表单会恢复折叠状态和默认配置，不沿用上一份任务的临时输入。测试通过正常展开操作验证预算、执行限制、历史续接等能力，不使用 DOM 强制解锁字段替代用户操作。

安装记录的重复编号、非规范编号、计数回退或未知状态会在启动前报错，保留原始文件，不创建安装目录或重放任务。该错误仅涉及安装管理，普通开发任务及其检查点不因此修改。

## Windows 商店版 Codex

### 模型目录

Codex 模型候选会合并当前 CLI 的 `app-server` → `model/list` 结果、本机 `models_cache.json` 和 Auto Monitor 已保存的模型 ID。初始化后读取全部 `nextCursor` 分页，模型 ID 使用可传给 CLI 的 `model` 字段，显示名称使用 `displayName`。协议参考 [Codex App Server 的 model/list](https://developers.openai.com/codex/app-server/)。不内置固定模型名单，默认沿用 Codex 的可见模型范围；候选不代表账户实际调用已验收。

目录查询沿用当前已识别的 Codex CLI（含商店包内 CLI）、已有登录和所选执行器的服务地址/凭据配置，补齐桌面启动环境的 PATH。只发送 `initialize`、`initialized`、`model/list`，不创建会话或执行模型任务；8 秒内未读完、旧版不支持接口、输出无效或分页重复时，整次实时结果作废，保留缓存和已配置模型，并返回未完成的说明。离线“自动识别执行器”仍不启动进程。

本机缓存支持 Windows UTF-8 BOM，文件读取上限从 2 MiB 调整为 16 MiB，避免模型长说明使整份缓存被忽略。只有模型 ID、显示名称及来源进入页面，密钥和模型内部指令不回传。重新打开新建任务或角色配置会再次读取目录，手动输入模型 ID 保持可用。

### 执行器路径

自动识别补充 `%LOCALAPPDATA%\OpenAI\Codex\bin\<运行库编号>\codex.exe`，排除未完成的 `.staging-*` 副本；未发现独立 CLI 时，通过 Windows 当前用户包查询 API 读取 `OpenAI.Codex_2p2nqsd0c76g0` 的实际安装位置，再寻找 `app\resources\codex.exe` 或 `app\resources\bin\codex.exe`。不依赖商店别名是否加入 PATH，不遍历受保护的整个 WindowsApps，不运行 PowerShell 查询，也不修改商店包 ACL。安装位置不写死盘符或版本号。

用户明确选择商店桌面 `Codex.exe` / `ChatGPT.exe` 时解析到相邻的 CLI，不启动桌面 GUI。WindowsApps 应用执行别名不作为 CLI；仍按原有顺序优先使用用户指定路径、项目私有安装和 PATH 中的独立 CLI。既有任务引用商店旧版本或已删除的运行库路径时，启动前重新识别当前 CLI，保留模型、工作副本与登录设置，执行回执记录实际程序路径。若商店包内 CLI 本身被系统拒绝执行，识别不等于可运行，需要检查版本检测原始错误；不会修改 WindowsApps 权限或复制整套商店安装。

排查依据：[Windows 包查询 API](https://learn.microsoft.com/en-us/windows/win32/appxpkg/functions)、[OpenAI 上游商店版路径问题](https://github.com/openai/codex/issues/28392)。包内路径来自实际问题记录，未将其当作所有商店版本都保证不变的公开接口；[官方 Windows 说明](https://learn.chatgpt.com/docs/windows/windows-app)确认原生 Windows 的配置与登录使用 `%USERPROFILE%\.codex`。本修正仅改程序发现和启动路径，不修改账户数据。

## Codex 授权与接口连接

设置 → 执行器与模型 → `codex` 提供「刷新授权状态」「登录 Codex」「退出 Codex 登录」和「测试连接（可能产生费用）」。先保存接口、模型和认证方式；未保存的草稿不参与这些操作。同一个执行器版本变化时，旧窗口请求会拒绝，重新读取后再操作。

- 「使用已有登录」通过 `codex login --device-auth` 发起设备码登录。窗口只展示官方设备授权地址和验证码，按提示在浏览器完成授权；CLI 或账户不支持设备授权时会失败，可改用外部 `codex login` 后刷新状态。退出通过 `codex logout` 清除同一系统用户和 `CODEX_HOME` 下 CLI 共享的登录，不删除 Auto Monitor 保存的 API Key。
- 在 Linux 和 macOS 上从指定环境启动 Auto Monitor 时，原生 Codex 角色沿用显式 `CODEX_HOME`。路径须是已存在的绝对目录，由当前运行用户所有，且独立于项目源码、工作树及 Auto Monitor 数据目录。角色可在该目录保存 Codex 状态，项目写入权限仍由当前角色和派单决定。
- 「API Key」保存后，在子进程环境传递 `OPENAI_API_KEY`。任务、模型目录和连接测试共用调用参数：`model_provider="auto_monitor"`，定义 `env_key="OPENAI_API_KEY"`、`requires_openai_auth=false` 和 `wire_api="responses"`。服务地址留空使用 `https://api.openai.com/v1`，第三方网关须支持 Responses 协议。密钥不出现在命令参数中，已有 ChatGPT 登录不参与此 provider 的鉴权。
- 「刷新授权状态」仅运行 `codex login status`，显示 CLI 凭据是否得到确认和本应用 API Key 是否保存，不返回账户详情或密钥片段。已保存、已有凭据、模型调用成功是不同状态。「检测版本」仍只验证 CLI 可运行。
- 「测试连接」显式执行一次最小模型请求，可能产生费用。使用已保存的接口/凭据/模型；模型留空使用 Codex 内置默认值。测试使用 `exec --ephemeral --ignore-user-config`、只读沙箱、禁止审批及关闭 shell/web 搜索的参数，在独立诊断目录运行，忽略本机用户配置中的 MCP、插件和其他覆盖项。它验证桌面保存配置，不验证未填写在桌面中的自定义 provider 或任务角色的模型覆盖；沿用外部自定义 provider 时应在实际任务中另行验收。旧 CLI 不支持这些参数时会失败，不降低隔离或静默重试。仅退出码成功且出现模型回复与 `turn.completed` 才报告连接成功；仅返回模型目录不算成功。

登录、退出和连接测试在后台执行，同一时间只允许一个 Codex 操作。可以取消；切换执行器、关闭设置、页面刷新后重新打开可继续查看。登录/退出最长 10 分钟，连接测试最长 60 秒，授权状态检查最长 8 秒，输出上限 64 KiB。关闭应用请求停止子进程。设备码和操作输出只保存在当前进程内存，完成、取消后清除；进程重开不重放登录或模型请求，再次刷新授权状态即可核对 CLI 持久化结果。

API Key 继续使用本应用现有私有配置文件保存，不迁移到系统密钥库；Unix 文件权限为 `0600`。切回「使用已有登录」保留已保存密钥，需要删除时勾选「清除已保存密钥」。

HTTP `/api/service/<action>` 和 Tauri `service_operation` 共用以下接口：

| action | 请求 | 结果 |
| --- | --- | --- |
| `agents-auth-status` | `{"provider":"codex","revision":"agents-profile 返回的 revision"}` | `credentials_present`、`mode`、`api_key_set`、`message` |
| `agents-login` / `agents-logout` / `agents-test` | 同上 | 后台操作 `operation`、`revision`、`status`、`message`、`output` |
| `agents-auth-job` | `{"provider":"codex"}` | `{"job":null}` 或最近操作；仅登录进行中包含设备地址/验证码 |
| `agents-auth-cancel` | `{"provider":"codex"}` | `{"cancel_requested":true}`；随后查询操作直到结束 |

操作状态为 `running`、`succeeded`、`failed`、`interrupted`。并发操作、未知执行器、旧配置版本、缺失 CLI、无效接口或缺少密钥返回错误，不自动安装或重试。API Key 模式不提供登录/退出按钮，先保存为「使用已有登录」才能管理共享账户。授权状态检查及连接失败不会修改配置或主动退出已有登录。

协议与参数依据：[Codex 认证](https://developers.openai.com/codex/auth)、[CLI 命令](https://developers.openai.com/codex/cli/reference)、[配置参考](https://developers.openai.com/codex/config-reference)。回归入口：`cargo test -p auto-monitor-core --test codex_auth --test provider_model_catalog`、`node --test web/tests/codex-auth.spec.mjs`；真实 Tauri WebView 使用启用 `desktop-acceptance` 的构建运行 `node tools/verify-codex-auth-native.mjs`。测试使用受控 CLI 和模拟凭据，不替代真实账户、网关和费用的现场验收。

历史交付的原始记录包括[核心回归](evidence/codex-authorization/rust-targeted.log)、[浏览器验收](evidence/codex-authorization/browser.log)、[Linux WebView](evidence/codex-authorization/native-auth.json)及[源码与制品回执](evidence/codex-authorization/receipt.json)。

### 自定义网关模型列表

Codex 配置为 API Key 且保存了自定义服务地址时，模型目录改为使用该地址的 `GET /models`，例如基础地址 `http://gateway:8080/v1` 对应 `http://gateway:8080/v1/models`。请求携带已保存的 Bearer Key，不发起推理；不跟随重定向，时限 8 秒、响应上限 2 MiB、最多读取 5000 个模型 ID。HTTP 错误、无效 JSON 或缺少 `data` 时保留已填模型输入但清空可用目录，不混入其他账户的 Codex 缓存。

设置页在模型框旁显示「可用模型」选择框，同时支持手工输入。打开设置、保存网关或密钥，以及点击「重新读取」会更新目录；选择模型后须保存，异步读取不会自动替用户改变模型。任务模型留空仍可能使用 CLI 默认型号，网关不一定提供该型号；自定义网关的连接测试要求先选择模型并保存，避免请求不受支持的默认型号。连接测试失败现在展示脱敏后的模型/HTTP 错误，包含“该分组不可用”时明确要求选择网关提供的模型。

### 更换 Key 后替换目录与失败状态

直连 Codex 网关的模型目录只来自当前保存的地址和 Key。保存新 Key 后重新请求 `/models`，用新响应完整替换下拉候选，不再合并旧 Key 的模型、Codex 本机缓存或 Paseo daemon 的账号模型；Paseo 自己的目录保留在其后端中。读取失败时可用列表为空，不能把旧列表当作新 Key 的可用目录。已填模型保留为用户输入，若不在当前目录中显示“当前密钥的模型目录不包含此模型，请重新选择并保存”，不擅自选择或持久化替代型号。旧窗口/旧读取响应不会覆盖重新打开窗口中的新目录。

配置保存后，先前版本的已完成授权/测试结果隐藏，提示重新测试连接。连接失败优先显示最后的 `turn.failed`，没有最终失败事件才使用最后一条错误；不将第一条 `Reconnecting...` 当作最终原因。HTTP 503 明确显示网关暂时不可用、稍后重试，不误导用户重新填写密钥。详情在窄窗口自动换行，保留凭据脱敏。

换 Key 的历史验证保留了 [模型目录对照](evidence/codex-key-rotation/current-key-models.json)、[核心回归](evidence/codex-key-rotation/core-tests.log)、[Chrome](evidence/codex-key-rotation/browser.log)、[Linux WebView](evidence/codex-key-rotation/native.json)及[源码与制品回执](evidence/codex-key-rotation/receipt.json)。完整交付记录可通过 `git show 196f80d:docs/codex-key-rotation.md` 查阅。

### 界面区分本机 CLI 与应用 API 配置

“接入方式”明确区分两种来源：

| 方式 | 界面与实际使用 |
| --- | --- |
| 本机 CLI · 沿用登录和配置 | 使用上方路径指定的 Codex CLI 及其登录、配置、环境，不显示应用 Key 和 API 连接测试。显示“本机 Codex CLI 登录”，提供刷新状态、登录和退出。模型/地址收进“覆盖 CLI 默认配置（可选）”；已有覆盖自动展开并说明其优先级，清空覆盖才完全沿用 CLI 默认值。 |
| API 接口 · 在应用中配置 | 显示“API 接口配置”中的模型、地址与 Key，以及“API 接口连接”。“查看 API Key 状态”只说明本应用密钥是否保存；“测试连接”验证应用保存的接口，不把 CLI 共享登录混入该状态。 |

两种方式都通过本机 CLI 执行，路径始终可见。切换方式保留已输入模型、地址和已存密钥，不自动删除或改写配置；保存后才生效。本次仅调整界面组织与状态说明，后台认证字段仍使用 `auth_mode=existing/api_key`，旧设置保持兼容。非 Codex 执行器继续展示原配置能力。

接入方式的历史验证包括 [Chrome](evidence/codex-connection-modes/browser.log)、[Linux WebView](evidence/codex-connection-modes/native.json)及[源码与制品回执](evidence/codex-connection-modes/receipt.json)。历史截图可查看 [本机 CLI 模式](evidence/codex-connection-modes/local-cli-390.png)和[API 接口模式](evidence/codex-connection-modes/api-390.png)。完整交付记录可通过 `git show 196f80d:docs/codex-connection-modes.md` 查阅。

### 角色模型与推理强度

新建任务和任务配置中的 Worker、Reviewer、Referee 均显示可用模型选择框，同时保留手填模型 ID。目录使用当前保存的执行器配置：直连 API Key 模式读取网关 `/models`，本机 CLI 读取其模型目录，Paseo 读取对应 daemon 后端。任务角色的模型留空时，在输入框占位中显示全局默认模型，运行时仍由角色覆盖优先、执行器配置其次。

角色页增加“刷新模型与推理强度”。打开角色页、重新打开已加载的角色页、应用设置保存后，以及窗口重新获得焦点时更新目录；更新只替换候选与能力，不覆盖用户正在编辑的模型、路径或强度。失败显示原因，不继续提供旧目录候选。模型不在当前权威网关目录时要求刷新或重新选择，避免旧 Key 型号继续被当作可用模型。

推理强度只采信模型目录明确返回的 `supported_reasoning_efforts` 或 Codex `supportedReasoningEfforts`，过滤为后端允许的 low/medium/high/xhigh/max，并去重。不依据模型名称猜测能力。网关通常只提供模型 ID，没有能力字段时，页面标注“模型目录未提供推理强度能力；显式档位尚未验证”，默认沿用执行器设置，手动档位标为未验证。有明确能力时按该模型筛选；已保存的旧档位不静默清除，但若不再支持，会要求重新选择后才能保存。
