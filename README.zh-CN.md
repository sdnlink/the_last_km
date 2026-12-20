# Auto Monitor

当前框架采用职责分离的 protocol 流水线：Worker 实施并提供执行证据，Reviewer 规划与验收，传送带校验协议、独立执行已批准检查、保存检查点并在检查及审核通过后本地提交。可选 Referee 诊断异常，Guardian 看守进程。

所有代码任务（新功能、修复和重构）强制按“设计文档审核 → 代码框架审核 → 逐函数伪代码审核 → 真实函数契约注释审核 → 实现 → 最终验收”执行。前一阶段没有接收记录，控制器不启动下一阶段。小修复可以简写产物，不能跳阶段。详见[强制开发顺序与历史任务升级](docs/mandatory-development-sequence.md)。

[English](README.md) · [流水线](docs/protocol-pipeline.md) · [许可](LICENSE)

项目采用 [Apache-2.0 许可](LICENSE)，第三方材料保留各自的许可条款。

## 多平台迁移

Rust 核心、CLI、HTTP 服务和 Tauri 桌面位于 `crates/`，共享前端位于 `web/`。原生入口已接通需求规划、独立覆盖审核、Worker/Reviewer/Referee 循环、逐项 Git 提交与原分支合并、累计预算恢复、多周期演进、附件和历史任务导入。CLI、HTTP 与 Tauri 共用任务状态、日志和管理操作。Python 入口在全部能力验收完成前保留。启动方式、验证与功能差距见[多平台迁移状态](docs/multi-platform-migration.md)。

图形程序采用宿主机原生构建。Linux 可先运行 `tools/prepare-desktop-runtime.sh` 准备项目内的私有运行库，再运行 `tools/build-desktop-portable.sh`，直接启动 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`。已在本机 glibc 2.28 上验证，不使用 Docker、不替换系统 glibc，运行时不需要 Python 或 Conda。默认 `cargo build` 不包含桌面程序。

新建 AI 任务可选择「界面设计」。原生便携包带应用私有 Git，普通目录的交付版本可以恢复到独立工作副本。任务列表可右键查看所属项目及工作副本。[界面设计与项目历史](docs/native-interface-design.md)

项目可以通过 `.auto-monitor-pipeline.json` 启用严格流水线，要求方案确认、逐项验收证据和项目必验检查。[项目严格流水线](docs/project-pipeline.md)

## 环境要求

| 组件 | 使用条件 |
| --- | --- |
| Linux、Bash、带 `venv` 的 Python 3.11+ | 源码安装必需。安装脚本会创建项目虚拟环境，并用 pip 安装本项目。 |
| Git | 源码安装及普通 CLI 构建使用系统 Git。Linux x86_64 便携包自带 Git。 |
| Agent CLI | 启动任务前安装并认证所选执行器和审查器，确保两者均可独立运行。 |
| Node.js 和 npm | 安装通过 npm 分发的 Agent 时需要。JavaScript 和 HTML 内联 JavaScript 的函数范围检查需要 Node.js 22。 |
| Bubblewrap（`bwrap`） | `strict` 隔离需要，Web 控制台的审查器默认使用该模式。 |
| 目标项目工具链 | 在任务环境中准备目标项目的编译器、依赖和测试工具。 |

基础 Python 包使用标准库，Web 控制台无需构建前端。其他语言的函数解析器通过 `languages` 可选依赖安装。

## 安装

```sh
git clone https://github.com/sdnlink/the_last_km.git
cd the_last_km
cargo build -p auto-monitor-cli -p auto-monitor-web
./install.sh --start
```

脚本会创建或复用 `.venv`，并将项目安装到该环境。打开 `http://127.0.0.1:8765`，首次访问首页会自动进入安装指引。页面会检查运行任务所需的工具，并引导你安装、认证和启用所选 Agent。之后可用 `./start.sh` 启动控制台。

需要检查 TypeScript/TSX、Go、Rust、Java、C/C++、C#、Kotlin、Swift、Ruby、PHP、Lua 或 Bash 的函数范围时，在同一 Python 环境安装解析器：

```sh
./install.sh --languages
```

使用命令行时先激活 `.venv`，然后检查安装和 CLI 可用性：

```sh
. .venv/bin/activate
auto-monitor --version
auto-monitor providers
auto-monitor doctor --cwd /path/to/project
auto-monitor selftest
```

`providers` 检查是否能找到 CLI，`doctor` 检查本地运行条件，两者均不验证账号认证或模型访问权限。`selftest` 使用本地夹具，不调用模型。



`auto-monitor evolve --plan-only --cwd <本系统源码目录> --provider codex --reviewer claude` 可预览下一轮原生演进。实际运行使用 `auto-monitor evolve --native-task evolution.json`，在配置中登记角色、累计预算、独立检查及可选的服务启用。详见[原生演进](docs/native-evolution.md)。

目标仓库尚未配置提交作者时，先设置：

```sh
git -C /path/to/project config user.name "Your Name"
git -C /path/to/project config user.email "you@example.com"
```

## 支持的 Worker 与 Reviewer

下表列出本项目当前适配器的支持范围。第一列标识用于 `--provider`（Worker）或 `--reviewer`（Reviewer）。

| Agent 标识 | CLI 命令 | Worker 默认模式 | Reviewer 支持 |
| --- | --- | --- | --- |
| `codex` — Codex | `codex` | `full-access` | 支持，使用 `read-only`。 |
| `claude` — Claude Code | `claude` | `bypassPermissions` | 支持，使用 `plan`。 |
| `grok` — Grok | `grok` | `bypassPermissions` | 支持，使用 `plan`。 |
| `antigravity` — Antigravity CLI | `agy` | `bypass` | 支持，使用 `plan`。 |
| `gemini` — Gemini CLI | `gemini` | `yolo` | 支持，使用 `plan`。 |
| `cursor` — Cursor Agent | `cursor-agent` | `force` | 支持，使用 `plan`。 |
| `codebuddy` — CodeBuddy | `codebuddy` | `bypassPermissions` | 支持，使用 `plan`。 |
| `copilot` — GitHub Copilot CLI | `copilot` | 自动执行 | 仅支持 Worker。 |
| `hermes` — Hermes | `hermes` | `yolo` | 仅支持 Worker。 |
| `kimi` — Kimi Code CLI | `kimi` | `auto` | 仅支持 Worker。 |
| `glm` — GLM | `claude`，使用独立 GLM 配置 | `bypassPermissions` | 支持，使用 `plan`。 |
| `deepseek` — DeepSeek | `claude`，使用独立 DeepSeek 配置 | `bypassPermissions` | 支持，使用 `plan`。 |
| `paseo` — Paseo daemon | `paseo` | 随所选后端确定 | 仅支持 Claude 后端的 `plan` 模式。 |
| `command` — 自定义命令 | `--exec` 指定的命令模板 | 由模板确定 | 仅支持 Worker，通过 CLI 配置。 |

Copilot、Hermes、Kimi 和 CodeBuddy 每轮启动新的 CLI 会话，Watcher 持续传入当前派单和上轮反馈；其他适配器按各自能力续接 Worker 会话。原生 Reviewer 使用适配器支持的审核模式；`strict` 隔离通过 Bubblewrap 增加操作系统只读边界。

运行 `auto-monitor providers` 查看本机发现结果。实际选择的两个角色均需完成安装和认证；找到可执行文件不代表已能访问模型。

## 配置 Agent

在 Web 控制台打开“Agent 管理”，点击名称配置模型、服务地址、认证和可执行文件路径。可复用已有 CLI，也可从页面安装；安装进度显示在 Agent 列表上方。

需要 CLI 登录的执行器，应使用运行 Auto Monitor 的同一系统用户在终端完成登录。审查器须支持只读或规划模式。各执行器的角色支持和配置见 [Agent 安装与配置](console/AGENT_SETUP.md)。

原生任务和控制台可使用同一数据目录。需要引用控制台保存的 Agent 配置时，通过原生任务 JSON 指定角色，并用 `--native-data-dir` 指向控制台目录。Python 兼容执行器仍识别 `AUTO_MONITER_AGENT_SETTINGS`。

在配置窗口启用 Agent，并填写默认模型。可执行文件路径留空时自动发现，也可填写绝对路径；已有密钥留空保存会保留旧值，通过清除选项删除。GLM、DeepSeek 须分别配置自己的 API Key；Kimi 的 API Key 模式还需填写模型 ID，并选择对应接口类型。

控制台启动任务时自动加载这些配置。以服务方式运行时，先为服务用户完成认证并导出需要的环境变量，再启动服务。安装和版本检测不验证账户额度或模型访问能力。

## 执行任务

```sh
.venv/bin/python -m auto_monitor run '实现需求并验证行为' \
  --cwd /absolute/project --provider codex --reviewer codex \
  --check 'python3 -m unittest discover -s tests -q' \
  --max-runtime 10h --max-agent-calls 1000
```

验收命令可省略。Reviewer 定义可验证行为，Worker 准备环境并采集结果，原生控制器运行已批准的检查并记录退出状态。省略预算时使用 10 小时、1,000 次角色调用。Linux 上的直接角色和检查进程使用 Bubblewrap 隔离。详见[开发流水线与控制台迁移](docs/multi-platform-migration.md)。

Web 创建、日志查看与恢复见 [控制台](console/README.md)。CLI 参数见 [完整参考](docs/cli-reference.md)。检查与证据见 [验收与证据](QUALITY_POLICY.md#验收与证据)。

## 恢复与数据

使用原运行目录和 `--resume` 恢复，保留当前候选、已接收成果、原始证据及累计预算。已捕获结果优先接收；Git 提交保留为本地，不自动推送。

旧 `--guard`、`--provider command`、已有 Python 控制台目录以及演进的 `--recover` 保留兼容行为。迁移已有运行时使用 `--native-task`、`--resume` 和原 `--run-dir`。已完成任务保持可读。见 [CLI 参数参考](docs/cli-reference.md)。

项目交付支持[严格流水线与发布队列](docs/project-pipeline.md)、[本地部署审批](docs/local-deployment-approval.md)及[历史任务评测](docs/history-evaluation.md)。代码任务自动应用[高质量软件工程 skill](auto_monitor/skills/software-engineering/SKILL.md)。
