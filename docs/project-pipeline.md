# 项目严格流水线

代码任务的[文档、框架、伪代码和函数契约阶段](mandatory-development-sequence.md)在原生与 Python 入口均为强制要求。原生代码任务在 Reviewer 审核后自动固化方案，并在最终检查和审核通过后完成。项目策略用于绑定必验检查、冻结测试和覆盖率。

在项目根目录保存 `.auto-monitor-pipeline.json`，为该项目启用严格流水线。已有 Git 仓库应将配置随基线提交。普通目录沿用应用私有快照。新任务创建时记录策略内容，自动固化的代码方案绑定这份策略。桌面、Web、CLI 和历史任务续接共用同一入口。

以下示例使用项目已有的本地构建和验收入口：

```json
{
  "version": 2,
  "required_checks": ["check:1", "check:2"],
  "publication_checks": {
    "build": "build", "lint": "lint", "tests": "check:1",
    "secret_scan": "scan-secrets", "security_scan": "scan-security"
  },
  "protected_paths": ["tests/frozen", "ci/test-runner.sh"],
  "test_reports": {"check:1": {"minimum_executed": 20, "maximum_skipped": 0}},
  "coverage": {
    "check_id": "check:3",
    "source_paths": ["src"],
    "exempt_paths": ["tests", "docs", "README.md", "Cargo.toml", "Cargo.lock"]
  }
}
```

- `required_checks` 引用任务配置中登记的检查编号。当前模块在自己的合入候选上执行与其相关的检查，全部必验检查在需求级验收及其最终合入候选上执行。项目可把接口文档、可重入回归或性能基线检查登记为必验命令。
- 第 2 版代码策略须配置 `publication_checks` 的全部五类检查。每项引用任务配置中已登记的命令。控制器为每个正式代码候选执行这些命令并核对原始通过回执，合入候选也执行。扫描器应以非零状态报告阻断结果。项目设置实际强度和阈值，例如发现密钥或高危问题时失败。四个准备阶段继续执行各自检查。第 1 版策略可选择配置此字段，既有第 1 版任务继续沿其冻结策略执行。
- 按第 2 版策略新冻结的代码需求，Worker 须为每条 T 登记 `files_touched`，键为仓库编号，值为允许实施的相对文件清单，例如 `{"main":["src/app.rs"]}`。纯验收条目可登记空对象。实施派单的目标文件、额外编辑文件和测试文件须落在该派单所引用条目的登记范围内。控制器在 Reviewer 审核前退回越界派单。已有冻结按其原合同继续。
- 受第 2 版策略约束的准备派单须把 `development_artifact` 放在对应仓库的 `coverage.exempt_paths` 内，并避开保护路径及冻结测试。控制器在审核派单前指出不符合配置的产物路径。
- `test_reports` 可要求必验命令按实际测试运行结果写出 `{"passed":20,"failed":0,"skipped":0}`，路径取环境变量 `AUTO_MONITOR_TEST_REPORT`。每次调用使用新路径。缺少统计、失败数量非零、通过数量不足或跳过超上限都会阻断该检查，即使命令退出码为 0。项目需把已有测试运行器的统计转为此格式。
- `protected_paths` 是可选的文件和目录清单，用于保护冻结测试、运行器等项目资产。策略文件自动保护。路径相对于项目根目录，支持目录前缀。
- 代码任务须选择新功能、Bug 修复或重构，并为 `coverage.check_id` 配置受控采集器。控制器对 `source_paths` 内新增和修改的可执行行要求 100% 命中。改动路径须归入 `source_paths` 或 `exempt_paths`，两组范围不能重叠。覆盖证据绑定实际受检版本，合入候选变化时重新采集。LLVM 工具配置见 [受控覆盖率](structured-pipeline-fixes.md#受控覆盖率配置)。
- 第 2 版可在 `coverage.additional_checks` 按检查编号登记额外源码范围，例如 `{"coverage-secondary":["secondary/src"]}`。每个编号须登记命令和受控采集器。主检查、附加检查和豁免的路径彼此分开。候选和合入检查分别按实际改动路径选择适用组，每组单独核对 100%。
- 文档任务允许修改 Markdown、MDX、reStructuredText、AsciiDoc 和普通文本，项目声明的生产源码仍归代码任务。界面设计沿用 `design/` 的范围和内置图纸验收。当前受控入口支持代码、文档和界面设计。

每条验收项须登记实际检查。Reviewer 接收时，在 `acceptance_evidence` 为本派单的每条需求填写 `ref_requirement` 和一个已通过的 `check_id`。控制器核对需求引用、结果、候选树及冻结版本。逐条引用保存在交付记录。界面设计中按策略由内置检查接收的中间派单使用程序回执。

生成最终交付清单前，控制器按当前输入版本复核已接收代码派单的原检查报告、合入报告和日志摘要。证据缺失或变化时保留原候选并等待。原生 Web 或桌面的任务监督器探测原证据是否恢复，就绪后自动续跑最终交付，沿用已保存的审核和累计预算。清单的 `traceability` 为每条派单显示 Reviewer 选择的 `acceptance_evidence`。已有交付记录沿其保存的证据格式读取。

终态清单尚未生成时收到的追加要求和后续需求保留在收件箱。原版本清单保存后，控制器按输入编号应用已保存的要求和队列，继续使用原任务的累计预算。

## 在原生入口登记项目检查

将已批准的机器配置保存为应用数据目录下的 `project-pipeline-execution.json`。数据目录取原生程序正在使用的 `--data-dir`，须位于本任务全部仓库之外。只为使用项目策略的代码或文档新建任务读取此文件。以解析符号链接后的项目根绝对路径为键。以下片段登记一个使用 LLVM 的示例项目，完整配置还须登记仓库策略引用的全部检查。

```json
{
  "version": 1,
  "projects": {
    "/work/example": {
      "checks": {
        "tests": "cargo test --locked",
        "coverage": "/opt/auto-monitor-checks/example-coverage"
      },
      "coverage_collectors": {
        "coverage": {
          "profdata": "/opt/llvm/bin/llvm-profdata",
          "cov": "/opt/llvm/bin/llvm-cov",
          "binaries": ["coverage-test"]
        }
      },
      "build_environment": {
        "RUSTUP_TOOLCHAIN": "stable"
      }
    }
  }
}
```

创建任务时，原生 Web、桌面与 CLI 合并上述配置与请求已有的检查。表单内扫描选择仍可加入额外检查。同名项仅允许相同内容，主仓、附加仓和请求之间的冲突会在创建任务前指出配置键。缺少文件时沿用请求提供的配置。清单须为 256 KiB 以内的普通文件，格式错误会阻断对应的严格任务创建。应由管理应用数据目录的人员部署该文件；命令及环境会保存到任务，配置中勿放密钥。更新文件只影响后续新建任务，已保存的任务使用其登记配置继续执行。

Node 内置测试可用 `{"node":"/opt/node/bin/node","test_files":["tests/app.test.cjs"]}` 登记采集器。所选 Node 须支持内置测试的 LCOV reporter。测试文件为候选仓库内的相对路径，登记后列入保护范围。控制器在命令通过后调用冻结的 Node，在只读候选上运行指定测试并保存 LCOV、工具摘要和原始输出。测试失败或缺少对应改动行的有效报告会阻断候选。通过任务创建或受管项目配置登记，沿用同一检查编号。

Python unittest 可用 `{"python":"/opt/python/bin/python3","coverage_wheel":"/opt/auto-monitor-checks/coverage-7.13.5-py3-none-any.whl","test_files":["tests/test_app.py"]}` 登记。使用本机受管 Python 和支持 `pytrace` 的 Coverage.py 纯 Python wheel，控制器核对两者摘要。测试模块须能从候选根目录导入，登记的测试文件列入保护范围。控制器使用独立配置在候选上运行 unittest，并在至少一个实际通过的测试后从本次采集数据导出 LCOV。空测试套件、全部跳过或全部属于预期失败时，门禁保留原测试诊断并拒绝覆盖报告。Python 工具只在登记了此检查的任务中运行。

测试通过子进程执行 Python 入口时，可在对应采集器中添加 `"subprocess":true`。子进程须继承环境并加载 Python 的 `site` 启动模块，在正常退出时写入行数据。在 POSIX 上，采集器也会在 Python 通过 `execv` 替换进程时保存此前的覆盖分片。控制器只合并本次执行目录中的分片，并将分片路径与摘要写入交付回执。未开启时只采集 unittest 所在进程。

浏览器采集可配为 `{"node":"/opt/node/bin/node","browser":"/opt/chrome/chrome","driver":"/opt/auto-monitor-checks/browser-coverage.mjs","test_files":["web/tests/coverage.mjs"]}`。驱动与浏览器、Node 均为受管绝对路径，控制器记录三者摘要。驱动接收浏览器路径和候选测试的绝对路径，运行实际浏览器交互，失败时退出非零并写诊断至 stderr。stdout 只输出 JSON 数组，每项为 `{"path":"web/app.js","source":"...","ranges":[{"startOffset":0,"endOffset":10,"count":1}]}`，区间为浏览器返回的 UTF-16 偏移。控制器逐项核对同一候选的源码字节后生成 LCOV，保留两份原始和转换回执。仅被浏览器实际采样的脚本进入报告，未采到的改动文件仍会阻断验收。

Auto Monitor 可将 [仓库浏览器驱动](../tools/collect-browser-coverage.mjs) 部署到受管路径，登记 `web/tests/execution-workspace.spec.mjs` 和 `web/tests/task-menu-refresh.spec.mjs`。浏览器检查对应的命令先用 `cargo build --locked -p auto-monitor-web` 将该候选构建到受管 Cargo 目标目录。若 Playwright 安装在候选目录外，在启动原生 Web、桌面或 CLI 的进程环境中设置 `PLAYWRIGHT_MODULE` 为可读的绝对模块路径。应用数据目录中的 `build_environment` 用于登记受支持的构建工具变量。驱动从候选运行已有测试，测试诊断和浏览器采样分别输出到 stderr 和 stdout。

原生客观检查为每次调用设置 `TMPDIR`、`TEMP` 和 `TMP`，指向该次执行目录内的独立临时目录。Linux 隔离会保留已登记的 `CARGO_HOME` 与 `RUSTUP_HOME` 输入路径。离线 Rust 检查可使用预先准备的依赖缓存，构建产物继续写入任务的受管 Cargo 目标目录。

## 密钥和 Rust 依赖扫描

将 [扫描脚本](../tools/check-publication-security.sh)部署到验收环境的受管目录。将 Gitleaks 和 cargo-audit 放入受控检查的 `PATH`，并在登记的命令中将 `AUTO_MONITOR_RUSTSEC_DB` 指向受管 RustSec 公告库的绝对路径。验收环境负责在运行任务前更新公告库。检查在隔离环境中读取本地快照。

登记以下两条命令，并在 `publication_checks` 中引用相应的检查编号。

```json
{
  "scan-secrets": "bash /opt/auto-monitor-checks/check-publication-security.sh secret_scan",
  "scan-security": "AUTO_MONITOR_RUSTSEC_DB=/opt/auto-monitor-checks/rustsec-db bash /opt/auto-monitor-checks/check-publication-security.sh security_scan"
}
```

Gitleaks 使用内置规则扫描控制器给定的基线与候选之间的新增内容，输出脱敏结果。单独运行时默认使用候选的父提交，可显式传入 `AUTO_MONITOR_PUBLICATION_BASE`。cargo-audit 审计候选的 `Cargo.lock`。两个检查都使用验收环境中的配置，项目代码不能通过提交配置文件取消检查。工具或公告库缺失时，检查失败并保存诊断。

## 操作与恢复

- 严格项目自动按模块和整项需求安排验收。多仓任务中各参与仓库都须登记策略。以受控项目为工作目录的普通命令入口拒绝启动，请把该命令作为受控任务的客观检查执行。
- 运行期间修改原项目的策略会拦住后续执行和发布，旧候选、报告和用量保留。原生任务监督器核对策略恢复到冻结版本后，沿原检查点自动继续。改用新策略时创建受控续接任务。
- 原生进度响应的 `workflow.project_pipeline` 返回任务绑定的策略，`workflow.intervention` 在等待时包含阶段、责任方、原因和操作标识。任务执行看板区分方案确认、模块签收、预算、外部等待和仲裁。
- 同仓候选发布使用 Git 引用锁。发布已占用时保留审核并登记等待，锁释放后继续；原分支已推进时按新基线准备并审查合入候选。
- 规则约束 Auto Monitor 的受控入口。项目外部的 Git 提交、命令和远程部署由组织的仓库与发布权限管理。

## 同仓库发布队列

审核通过后，同一 Git common directory 的发布按入队顺序执行。队列保存在 Git 元数据目录的 `auto-monitor-publication-queue.json`，独立锁 `auto-monitor-publication-queue.lock` 串行登记；实际检出和引用更新仍使用既有发布锁及 Git 引用事务。不同 worktree 共享队列，重复登记保留原位置并更新候选。

任务等待时保存原 Reviewer 报告及阶段，重启后继续发布，不重复调用模型。原分支推进时释放旧候选的队列位置，重新准备并复验合入候选。已经进入目标分支的候选、已删除的执行目录、明确暂停或停止的排队任务会在下一次队列检查时清理。存在未完成检出事务时，先恢复该事务再释放位置，避免覆盖现场。离线但未停止的队首保留位置；需要让后续任务推进时，显式暂停或停止队首。损坏的队列保持原文件并拒绝发布，不能静默清空。队列最多容纳 256 项。

只读查看：`auto-monitor-cli tasks publication-queue --data-dir /absolute/data --task task-2`，或 `POST /api/tasks/task-2/publication-queue`，正文 `{}`。响应 `position` 从 1 开始，未登记时为 `null`；`entries` 保留执行目录、分支和候选。查看不清理队列、不触发发布。

## 工程要求与交付扩展

代码任务的规划、实现与审查自动带入内置 [高质量软件工程技能](../auto_monitor/skills/software-engineering/SKILL.md)。该技能和既有工程规范一起嵌入原生程序，Python 兼容入口读取同一份技能。角色修正报告格式时不增加业务工作。

已验收原生产物可以进入 [本地部署审批](local-deployment-approval.md)。原始任务的报告和候选可以使用 [历史任务评测](history-evaluation.md) 离线复核。两者都保留当前授权和已有候选，不重新运行历史命令。

本次实际检查和未满足的覆盖率要求见 [补充验收记录](project-pipeline-verification.md)。
