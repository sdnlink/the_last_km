# Auto Monitor

[English](README.md) | **简体中文**

Auto Monitor 通过 Worker 实现、Reviewer 独立审核和已配置的验收检查执行开发任务，可使用命令行或本地 Web 控制台。

新建 review-first 任务默认使用[角色职责流水线](docs/protocol-pipeline.md)：全部测试、环境准备和补验取证由 Worker 执行，Reviewer 判断验收，Watcher 仅校验协议并维持流转。历史检查点保留原模式，可显式以 `--pipeline-mode=protocol` 迁移原 review-first 任务；下文的旧 Watcher 检查门禁说明适用于 `--pipeline-mode=legacy`。

项目可选配“裁判”：在创建或恢复任务时启用，并单独选择当前审查执行器支持的模型。裁判平时不参与开发；连续失败、停滞或中断恢复受阻时，它以独立只读会话诊断并安排重试、候选复审或剩余计划重排。裁判的调度决定优先于 Worker/Reviewer 的冲突建议，原需求、已接受工作、固定检查、停止/暂停和累计预算仍受程序保护。详见[裁判恢复](docs/referee-recovery.md)。

## 许可与商业授权

Auto Monitor 免费供个人非商业使用。商业使用（包括企业内部使用）须事先取得书面授权，申请请联系 [support@sdnlink.cn](mailto:support@sdnlink.cn)。许可适用于源码和发行包。 [完整许可条款](LICENSE)

## Worker、Reviewer 与 Watcher

| 角色 | 职责 |
| --- | --- |
| Worker（执行器） | 实现、修复、全部测试、环境准备和取证，返回真实执行结果与原始证据。 |
| Reviewer（审查器） | 只读检查需求、代码和已有结果，发现问题并复核修复，不修改项目。 |
| Watcher（调度器） | 校验格式、编号和版本绑定，转交任务与结论，维护状态和运行控制，按 Reviewer 接收结论触发发布。 |

带 Reviewer 的新任务默认使用 `review-first`：先由审查器完善需求，再交执行器实现；审核发现的问题返回执行器继续修复。需求为 `needs_input` 时，先补齐缺失决定或条件，再下发实现。

完成候选和报告的外部阻塞会触发审核；尚未完成的工作按 `--review-every` 和质量策略进行周期审核。每次任务在原始需求验收完成后结束；需要继续补充下一份需求时，须在原请求中明确提出。Reviewer 默认每轮使用新会话。

## 环境要求

| 组件 | 使用条件 |
| --- | --- |
| Linux、Bash、带 `venv` 的 Python 3.11+ | 源码安装必需。安装脚本会创建项目虚拟环境，并用 pip 安装本项目。 |
| Git | 本地代码提交和并行任务工作副本需要；启动前配置提交作者。 |
| Agent CLI | 启动任务前安装并认证所选执行器和审查器，确保两者均可独立运行。 |
| Node.js 和 npm | 安装通过 npm 分发的 Agent 时需要。JavaScript 和 HTML 内联 JavaScript 的函数范围检查需要 Node.js 22。 |
| Bubblewrap（`bwrap`） | `strict` 隔离需要，Web 控制台的审查器默认使用该模式。 |
| 目标项目工具链 | 在任务环境中准备目标项目的编译器、依赖和测试工具。 |

基础 Python 包使用标准库，Web 控制台无需构建前端。其他语言的函数解析器通过 `languages` 可选依赖安装。

## 安装

```sh
git clone https://github.com/sdnlink/the_last_km.git
cd the_last_km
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

自动恢复会在原运行内修正不同的计划错误，将真实失败检查交回 Reviewer 重评，并把独立验收通过的修复保存为项目经验供后续任务参考。`auto-monitor experience --cwd <项目目录>` 可只读查看学习统计；机制与边界见[自动恢复与项目经验](docs/adaptive-recovery.md)。

`auto-monitor evolve --cwd <本系统源码目录> --provider codex --reviewer claude` 会循环改进系统自身代码：隔离工作副本、独立审核、全量回归、自动更新本地分支及控制台启用检查；启用失败时恢复旧版本，保留已有任务和用户改动。默认 3 个周期共享 1 小时、20 次模型调用预算，详见[系统自动进化](docs/self-evolution.md)。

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

控制台配置保存于 `<data-dir>/agents.json`。命令行任务需要复用时，指定其绝对路径：

```sh
export AUTO_MONITER_AGENT_SETTINGS=/path/to/console-data/agents.json
```

未设置该变量时，命令行任务沿用 Agent 自身的本机配置。API Key 通过 Agent 或控制台配置填写。

在配置窗口启用 Agent，并填写默认模型。可执行文件路径留空时自动发现，也可填写绝对路径；已有密钥留空保存会保留旧值，通过清除选项删除。GLM、DeepSeek 须分别配置自己的 API Key；Kimi 的 API Key 模式还需填写模型 ID，并选择对应接口类型。

控制台启动任务时自动加载这些配置。以服务方式运行时，先为服务用户完成认证并导出需要的环境变量，再启动服务。安装和版本检测不验证账户额度或模型访问能力。

## 使用 Web 控制台

在本项目根目录启动：

```sh
./start.sh
```

Web 控制台支持简体中文和英文，顶部语言菜单可固定界面语言或恢复跟随浏览器。日期和数字采用浏览器中与界面语言匹配的区域格式。任务时间按浏览器时区显示，新建 Paseo 日程也默认使用该时区。日程预览显示该日程配置的时区。任务名称、需求正文、AI 输出、代码及原始日志保留原文。

打开 `http://127.0.0.1:8765`。也可运行 `python3 -m console`，安装后可使用 `auto-monitor-console`。指定端口、默认项目和外部数据目录：

```sh
./start.sh --port 9000 --cwd /path/to/project \
  --data-dir ~/.local/state/auto-moniter-console
```

使用 `./restart.sh` 后台重启控制台；未运行时会直接启动。自定义实例需传入相同的 `--cwd` / `--data-dir`，未覆盖的原端口和额外扫描目录会保留。已启动任务继续执行，队列及任务记录保留；脚本输出服务地址和日志位置，完成后刷新浏览器。详见 [控制台说明](console/README.md)。

1. 在“Agent 管理”中配置执行器和审查器。
2. 创建任务，填写项目路径、开发需求和完成标准。
3. 扫描已有检查，选择对应项目并检查运行前提；需要时补充验收命令。
4. 设置模型、运行时长、调用预算、审核频率和隔离方式，然后启动。
5. 在“实时协作”中跟进执行，在任务详情中查看需求、结论、Git 记录和日志。

默认先审核需求，再执行实现。执行验收模式会运行检查；仅语义审核模式不执行功能测试；制定验收方案模式单独产出方案。逐函数派单需要可执行的测试方案，可由 Reviewer 提供，无需用户手写命令。

通过“补充要求 / 调整方向”更新任务。对可恢复的停止任务，发送要求会同时尝试恢复执行；已有补充要求无需重复填写，输入框留空即可继续发送。预算耗尽时，在恢复窗口明确追加预算。

需求与验收页显示当前需求版本及历次补充要求。后续明确的用户变更覆盖此前冲突的产品或技术决定，其他要求和已批准检查继续保留；原始需求与历史审核不改写。模块定义冲突会在只读审核中给出具体字段差异，并在原预算内修正一次同一候选的报告。详见[报告恢复与需求版本](docs/module-report-recovery.md)。

任务详情提供“追加排队需求”：在同一个任务里保存后续需求，选择队尾、队首或插在某条等待需求之前。当前需求通过独立审核及 Watcher 验收后，才领取下一条，领取前不会把等待内容发给当前执行器。暂停和预算继续生效，重启或恢复保留顺序和当前需求。左侧只保留全局页面，任务内内容通过页内标签切换。详见 [控制台说明](console/README.md)。

控制台监听本机回环地址，远程访问可使用 SSH 隧道：

```sh
ssh -L 8765:127.0.0.1:8765 user@server
```

## 使用命令行执行任务

将项目路径、执行器、审查器和检查命令替换为实际配置：

```sh
auto-monitor run \
  --cwd /path/to/project \
  --provider claude \
  --reviewer codex \
  --workflow review-first \
  --guard \
  --max-runtime 2h \
  --max-agent-calls 100 \
  --check 'python3 -m unittest discover -s tests -q' \
  '增加健康检查接口，并验证成功和失败情况。'
```

新建的 review-first 任务默认由 Reviewer 逐函数派单，使用 `--no-function-dispatch` 可改为较大范围的任务。多条验收命令分别使用 `--check` 配置。通过审核与验收的代码提交到任务对应的本地业务分支。

| 参数 | 用途 |
| --- | --- |
| `--model`、`--reviewer-model` | 分别指定执行器和审查器模型。 |
| `--review-every 5` | 每累计五轮 Worker 触发进度审核；等待当前轮正常结束并返回有效结论后开始审核。 |
| `--review-every 0` | 关闭按轮次的周期审核；完成候选、阻塞和质量策略检查点仍触发审核。 |
| `--max-rounds N` | 限制 Worker 轮数，`0` 表示不限制；与审核间隔分别设置。 |
| `--max-runtime 2h`、`--max-agent-calls 100` | 设置累计运行时长和模型调用次数预算。 |
| `--turn-timeout 30m`、`--idle-timeout 15m` | 限制单轮时长和 CLI 无输出时长。 |
| `--review-isolation strict` | 使用 Bubblewrap 强制只读审核，需支持的本地原生审查器；CLI 默认值为 `provider`。 |
| `--worker-isolation strict --protect tests` | 使用 Bubblewrap 保护验收文件，运行记录目录须位于目标项目外。 |
| `--guard` | 监督进程意外退出后，在配置的次数上限内自动重启。 |

全部参数见 `auto-monitor run --help`。未安装时，可在本项目根目录用 `python3 -m auto_monitor` 替换 `auto-monitor`。

### 从文件读取需求与指定模型

通过 UTF-8 文件提供需求：

```sh
auto-monitor run --cwd /path/to/project \
  --provider claude --reviewer codex \
  --file requirements.md \
  --check 'python3 -m unittest discover -s tests -q'
```

未指定需求位置参数及 `--file` 时，也可通过管道从标准输入传入需求。使用 `--model worker-model-id`、`--reviewer-model reviewer-model-id` 分别选择当前账号可用的模型；Agent 标识用于选择适配器，模型 ID 用于选择该执行器下的模型。

### 原生 CLI 权限模式

`--mode` 设置 Worker 权限，`--reviewer-mode` 设置 Reviewer 权限。例如使用 Grok 实现、Claude 审查：

```sh
auto-monitor run --cwd /path/to/project \
  --provider grok --mode bypass \
  --reviewer claude --reviewer-mode plan \
  --check 'python3 -m unittest discover -s tests -q' \
  '实现账号锁定，验证失败阈值、解锁和计数复位。'
```

| 适配器 | 可指定的 Worker 模式 |
| --- | --- |
| Codex | `full-access`、`auto`、`read-only`。 |
| Claude / Grok | `default`、`acceptEdits`、`auto`、`dontAsk`、`bypassPermissions`、`plan`。 |
| Gemini | `default`、`auto_edit`、`yolo`、`plan`。 |
| Cursor | `default`、`force`、`plan`。 |
| Antigravity | `default`、`bypass`、`plan`。 |

`bypass`、`full-access` 等常用别名会按实际后端转换。Reviewer 仅允许原生 Codex 的 `read-only` 或受支持适配器的 `plan`。Copilot、Hermes、Kimi 沿用适配器的 Worker 设置，不支持通过 `--mode` 覆盖。CodeBuddy 和基于 Claude 的 GLM、DeepSeek 配置见上方支持表。

附加 CLI 参数使用可重复的 `--extra-arg=VALUE`、`--reviewer-extra-arg=VALUE`；Reviewer 修改权限、配置、工作目录或会话归属的覆盖参数会被拒绝。

### 通过 Paseo 运行

先准备 Paseo daemon 并完成所选后端认证，启动时明确选择后端。Paseo Claude 负责实现、原生 Codex 负责审查：

```sh
auto-monitor run --cwd /path/to/project \
  --provider paseo --paseo-backend claude --mode bypass \
  --reviewer codex \
  --check 'python3 -m unittest discover -s tests -q' \
  '实现接口需求并补充对应回归测试。'
```

两个角色都通过 Paseo 时，Reviewer 选择 Claude：

```sh
auto-monitor run --cwd /path/to/project \
  --provider paseo --paseo-backend codex --mode full-access \
  --reviewer paseo --reviewer-paseo-backend claude \
  --reviewer-mode plan --review-isolation provider \
  --check 'python3 -m unittest discover -s tests -q' \
  '实现接口需求并补充对应回归测试。'
```

Paseo Claude Worker 默认 `bypass`，Paseo Codex Worker 默认 `full-access`。Paseo Grok Worker 使用后端默认权限，应省略 `--mode` 和 `--paseo-mode`。Paseo Codex、Grok 可作 Worker；审核选择受支持的原生 Reviewer 或 Paseo Claude。Paseo 审核必须使用新会话和 `provider` 隔离；strict Worker 隔离同样要求原生 CLI。

兼容参数 `--paseo-mode`、`--reviewer-paseo-mode` 仍可使用，每个角色选择一种模式参数即可。

### 自定义 Worker 命令

可以自行编写包装脚本，将任务和结论 schema 转换给其他 Agent：

```sh
auto-monitor run --cwd /path/to/project \
  --provider command \
  --exec 'python3 /path/to/agent_wrapper.py --prompt-file {prompt_file} --schema {schema}' \
  --reviewer codex \
  --check 'python3 -m unittest discover -s tests -q' \
  '实现需求并报告验证结果。'
```

包装脚本须返回符合所提供 schema 的结构化结论。命令模板支持 `{prompt}`、`{prompt_file}`、`{cwd}`、`{schema}`、`{session_id}`、`{model}`，替换值已做 shell 转义。包装脚本支持续接会话时，可设置 `--resume-exec`。自定义命令仅用作 Worker。

明确需要省略独立审核、依赖 Worker 结论时，使用 `--workflow legacy --no-review`；该模式仍检查证据及配置的验收命令。

## 验收命令、模块与质量策略

`--accept` 补充文字完成标准，`--check` 指定 Watcher 在目标项目中执行的 shell 命令，多条检查分别填写：

```sh
auto-monitor run --cwd /path/to/project \
  --provider claude --reviewer codex \
  --accept '合法请求成功，非法请求被拒绝并返回明确错误。' \
  --check 'python3 -m unittest discover -s tests -q' \
  --check 'git diff --check' \
  --check-timeout 10m \
  '增加接口功能。'
```

根据需求配置真正验证行为的命令。环境说明、服务器地址和文字要求放入需求或配置中，检查字段填写可执行命令；仅格式检查通过不能证明功能可用。

Web 控制台支持扫描已有测试入口并检查前提，扫描本身不运行测试。已有任务需要补充检查时，先停止，在“恢复执行 → 追加验收命令”中添加；原检查命令和编号保留。

### 固定模块清单

将模块保存为 `modules.json`，使用稳定 ID；存在先后关系时填写依赖：

```json
[
  {
    "id": "API",
    "title": "接口行为",
    "acceptance": ["合法请求成功，非法请求被拒绝"],
    "files": ["app/api.py", "tests/test_api.py"],
    "checks": ["python3 -m unittest tests.test_api -q"]
  },
  {
    "id": "FINAL",
    "title": "集成验收",
    "acceptance": ["端到端请求满足原始需求"],
    "depends_on": ["API"]
  }
]
```

通过 `--modules modules.json` 加载。运行中保持原模块定义，最终交付须覆盖全部适用模块和依赖。

### 逐函数派单与质量配置

启用逐函数派单时，Reviewer 指定目标函数、允许文件、验收条目 ID、批准检查 ID 及新增的定向测试文件。Watcher 核对范围并运行所选回归后再推进。需要较大范围的派单时，使用 `--no-function-dispatch`。语言解析器依赖见安装部分。

Web 新任务先生成完整函数派单计划，再逐项执行；“需求队列”页分页展示全部、当前、待派发与已验收项，展开可查看完整范围、依赖和验收要求。CLI 使用 `--function-dispatch --full-function-plan` 开启。计划保存在 `state.json.function_plan`，恢复保留已验收和当前派单；旧任务需停止并恢复加载新版逻辑后，在安全审核边界补齐剩余计划。计划不代表功能已验收。

Reviewer 负责成功、失败和边界断言，Worker 实现测试，Watcher 根据 `test_files` 生成 Python unittest、Node 22、Rust Cargo 与已有工程中的原生Swift测试命令。可用 `auto:N` 引用第 N 个声明文件；即使只选已有检查，支持的新增回归仍必须执行。空测试、全部跳过或失败不能验收，恢复后仍重建已接受回归并在模块和整份需求交付时重跑。部署、真实设备、凭据和其他环境入口仍需明确配置，详情见[验收职责与自动入口](ACCEPTANCE_GUIDE.md#reviewerworker-和-watcher-的验收职责)。

可将可选配置保存为 `quality-policy.json`：

```json
{
  "protect_tests": true,
  "verified_progress": true,
  "no_progress_limit": 12,
  "review_interval_s": 600,
  "review_changed_files": 20,
  "blocked_review_limit": 3,
  "requirements": [],
  "validation_paths": [],
  "review_tools": "provider",
  "max_tokens": 0,
  "max_cost_usd": 0
}
```

通过 `--quality-policy quality-policy.json` 加载；Web 中可填写到高级质量配置。示例保护已有验收资产、要求可验证进展并增加审核检查点。`requirements` 关联固定模块与证据，`validation_paths` 保护额外文件；多个文件的函数必须联动时，预先配置批准的 `integration_scopes`。字段说明与示例见 [质量策略](QUALITY_POLICY.md)。

Token 和费用预算依赖所选后端提供的用量数据。时间参数填写秒数或单个 `s`、`m`、`h`、`d` 后缀，例如 `30m`；字节上限填写整数。

## 同工程并行开发

在控制台创建任务时启用“同工程并行开发”，系统自动为每个任务新建开发分支和独立工作副本，无需填写负责的文件或目录，按任务需求开发即可。需要其他任务的验收结果时，可选填前置任务的完整 ID。

每个任务从已提交代码创建独立 Git 工作副本和 `auto-moniter-task/<任务ID>` 分支。为副本准备所需依赖，验收命令使用项目相对路径。

Watcher 通常每三秒观察共享输入及同伴变更。发现变化后使过期结论失效，交 Reviewer 复核并更新 Worker 派单；声明的前置任务须由 Watcher 最终验收后才合入。合入冲突保留现有工作并重新审查。任务在自己的分支交付，合入主分支另行操作。

## 查看、暂停与恢复

每次启动会打印运行记录目录，用实际路径查看或控制任务：

```sh
auto-monitor status /path/to/run
auto-monitor watch /path/to/run --once
auto-monitor pause /path/to/run
auto-monitor continue /path/to/run
auto-monitor stop /path/to/run
```

暂停在当前轮结束后生效。停止或中断后恢复时，使用原项目路径和角色配置，保留原有模型、后端、模式及隔离参数：

```sh
auto-monitor run --resume \
  --run-dir /path/to/run \
  --cwd /path/to/project \
  --provider claude --reviewer codex
```

恢复保留需求、检查、已有工作和累计用量。先解决报告中的阻塞或追加对应预算，再恢复执行。并行任务的 `--cwd` 使用其独立工作副本路径。

Review-first 任务在尚无首次提交的仓库中遇到原有暂存源文件时，会在调用模型前返回 `action_required`。核对并单独提交原有输入基线后，恢复同一任务；不要把任务新增文件混入基线提交。发布时出现重叠暂存也返回可恢复的 `action_required`，保留暂存区和候选。新增基线提交会使旧审核与检查失效，恢复后重新验证。

恢复时复用已批准的需求和当前函数派单；需求审查因阻塞或非法派单停止时，Reviewer 从保存的分析继续，只核对待处理问题、新增要求和输入变化。新建 Reviewer 会话不会重新发起全仓审查。历史分析仅提供上下文，修订后的派单仍须通过检查才能交给 Worker。

Worker 提交候选后，Watcher 先运行本派单检查并保存结果，再把同一版本的代码、实际结果和日志路径交给 Reviewer 独立审核。Reviewer 接收且必需检查通过后，Watcher 核对版本及检查凭据，提交本派单到本地仓库，再推进下一项；接收后不重复进行语义审核或重跑已有有效检查。函数提交不代表整个模块或需求完成，最终仍核对完整需求覆盖。审查问题只能由 Reviewer 关闭。

检查暴露具体实现缺陷时，由 Reviewer 给出明确范围的修复交回 Worker。Reviewer 接收但必需检查仍失败时，任务返回 `action_required`，保留候选及失败记录，不自动反复实现或跳过门禁。恢复时，候选、派单、配置及人工指令保持一致且凭据有效，就复用已通过的检查与审核；提交中断后可直接继续，不额外调用模型或测试。修复检查后产生新结果时，仅重新审核新结果，不要求 Worker 重复提交。重新检查前归档上次结果和日志。旧检查点没有审核前检查凭据时，保留 Worker 候选，先运行检查再取得新审核。

模块交付只推进双方共同验收的模块。即使 Worker 声称整体完成，Reviewer 仅接收某个模块时也按模块门禁提交。批准缺少必需的证据引用时，该批准失效；恢复后保留已通过的检查和候选，仅由 Reviewer 补正审核证据。

Web 中先停止任务，再通过“临时调整角色”更换受支持的原生 Worker、Reviewer 或模型，然后恢复。原始需求和累计用量保留；Paseo、自定义命令及附加参数不兼容的配置需建立后续任务。

认证错误先修复所选 CLI 的登录或配置；缺少构建或测试依赖时，在任务环境补齐。`needs_input` 需求须提供所报告的决定或证据后才能实现。具体原因查看 `report.json`、角色日志和验收检查结果。

## 数据目录与维护

| 配置 | 默认值或用途 |
| --- | --- |
| CLI 状态目录 | `$XDG_STATE_HOME/auto-moniter/`；未设置时使用 `~/.local/state/auto-moniter/`。 |
| `AUTO_MONITER_STATE_DIR` | 指定 CLI 状态及受管工作副本的根目录。 |
| `--run-dir` | 指定单个 CLI 任务的运行记录目录。 |
| 控制台 `--data-dir` | 默认 `<cwd>/.auto-monitor/console`，保存 Agent 配置、任务定义及控制台启动任务的记录。 |
| 控制台 `--runs-dir` | 额外扫描已有任务的目录，可重复指定。 |

每次运行将原始需求保存为 `requirement.md`，检查点保存为 `state.json`，结束状态保存为 `report.json`，角色输出保存为 `NNN-worker.log`、`NNN-reviewer.log`；已执行的验收检查另有日志和结果记录。诊断和恢复时保留这些文件。

查看占用并预览清理：

```sh
auto-monitor runs --cwd /path/to/project
auto-monitor cleanup --cwd /path/to/project --older-than 7d --keep-runs 5
auto-monitor history list --cwd /path/to/project
```

清理范围核对后再增加 `--apply` 执行。`--keep-rounds` 控制保留的轮次详情；`--max-run-bytes`、`--max-history-bytes`、`--max-agent-state-bytes` 设置存储上限，支持关闭的预算项设为 `0` 可禁用对应上限。

Review-first 任务将审核通过的代码提交到当前检出的本地业务分支，审计记录另存，Watcher 不自动推送远程；并行任务提交到各自任务分支。同一工作树的锁阻止多个任务同时写入同一副本。

部署与恢复见 [运维说明](OPERATIONS.md)，全部参数见 [CLI 参考](docs/cli-reference.md)，检查选择见 [验收指南](ACCEPTANCE_GUIDE.md)，页面操作见 [控制台使用说明](console/README.md)。


开发任务默认推进可逆的实现与相关验证，常规方案记录为假设。需求评审第一次要求输入时，Watcher在原预算内再只读复核一次能否先做独立工作；真正缺少决定、授权或不可替代环境时仍停止，不会伪造批准或测试结果。Swift/XCTest可使用现有工程自动生成`auto:N`检查，无需人工注册命令。详见[自主执行与阻塞](docs/autonomous-execution.md)。
