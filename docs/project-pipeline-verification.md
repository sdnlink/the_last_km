# 项目流水线补充验收记录

2026-12-14，本地功能实现和以下检查已完成。**整体验收仍待补证**：Rust 核心与 CLI 增改生产源码的实测行命中为 **1423/1494**，尚有 71 行未命中，未满足仓库要求的 100%。未将该项记为通过。

后续覆盖率补证已完成：当前扩大到角色交接、I/O 边界和错误恢复修复后的增改生产范围为 **1634/1634，100%**，本机固定程序回归和严格 Clippy 通过，见 [覆盖率补齐验收](project-pipeline-coverage-completion.md)。中间的 1575/1590 结果保留在 [覆盖率续接记录](project-pipeline-coverage-followup.md)。下文保留首次验收的原始范围和结果，不将不同分母直接比较，也不据此宣称其他平台或全部迁移完成。

## 本次实现

- 项目策略约束创建、方案确认、检查、续接和发布，核对必验检查、测试统计、受保护路径、候选覆盖率及逐条验收引用。详见 [严格流水线](project-pipeline.md)。
- 同仓库发布按持久化 FIFO 排队，保留原审核并支持重启；暂停、停止或目录删除后清理队列位置，未完成的检出事务先恢复。
- 已验收原生产物的本地审批绑定候选、制品、目标和原文件摘要。重复操作、取消、旧备份、外部目标变化、替换中断及回滚均有实际断言。详见 [本地部署审批](local-deployment-approval.md)。当前范围是本机流程，`actor` 是审计标签，未实现组织身份认证和远程部署执行。
- 历史报告按当前解析器离线重放，并核对 Git 提交、原分支、原始证据和封存副本；工作流在评测中变化时拒绝混合结果。RustDB 的真实样本结果见 [历史任务评测](history-evaluation.md)。
- [高质量软件工程 skill](../auto_monitor/skills/software-engineering/SKILL.md) 已接入 Rust 和 Python 代码任务，并在 `AGENTS.md` 登记；报告格式修正不增加业务工作。

## 实际检查

原始输出和结构化回执保存在 [evidence/project-pipeline-2026-12-14](evidence/project-pipeline-2026-12-14)。以下各组有交叠，不按相加后的数字宣称唯一用例数。

| 范围 | 实际结果 | 回执 |
| --- | --- | --- |
| 首轮原生核心完整测试 | 58 组，412 项通过，32 个子进程入口等测试被忽略 | [完整输出](evidence/project-pipeline-2026-12-14/core-first-full.log) |
| 最终固定生产源码插桩检查 | 242 项通过，包括 76 项核心单元、126 项工作流、18 项结构化流程、7 项 Referee 路由、3 项原生巡检、10 项 CLI 和 2 项显式 LLVM 验收 | [完整输出](evidence/project-pipeline-2026-12-14/core-fixed-source.log)、[源码与测试程序摘要](evidence/project-pipeline-2026-12-14/test-receipt.json) |
| 后续补充检查 | 旧激活备份不能冒充新审批、未完成检查点、部署中途改目标、历史上下文损坏、评测期间保存变化及 CLI 非法编号均被拦截；重试预算 4 项通过 | [部署和历史边界](evidence/project-pipeline-2026-12-14/backup-and-history-edges.log)、[CLI](evidence/project-pipeline-2026-12-14/cli-edges.log)、[预算](evidence/project-pipeline-2026-12-14/retry-budget.log) |
| 单文件上限 | 1 项非插桩复验通过；插桩运行失败单独保留，未按插桩通过计入 | [非插桩输出](evidence/project-pipeline-2026-12-14/file-limit-uninstrumented.log) |
| Python 协议 | 64 项通过，使用 Python 3.12 和 `trace` 实际采集行执行 | [输出](evidence/project-pipeline-2026-12-14/python-protocol.log)、[行计数](evidence/project-pipeline-2026-12-14/python-line-counts.json) |
| 真实浏览器 | Chromium 在 1900、1200、390 像素宽度下通过执行看板、任务切换和角色设置保存操作，并采集 V8 执行区间 | [输出](evidence/project-pipeline-2026-12-14/browser.log) |
| 静态检查 | Core、CLI、Web 的全部目标通过 `clippy -- -D warnings`；技能验证器通过 | [Clippy](evidence/project-pipeline-2026-12-14/clippy.log)、[技能](evidence/project-pipeline-2026-12-14/skill-validation.log) |

固定源码回归在运行前后核对生产源码及测试程序摘要。补充测试只修改测试准备和断言，生产源码保持相同；原整组测试程序快照的路径及摘要保存在回执中。被原守卫拒绝的测试准备已修正为保留原验收记录，不回退已接收条目。该次完整旧输出因同名重跑被覆盖，保留的工具错误片段为 `routing would discard existing acceptances`；未将该片段当作完整回执。

首轮曾同时构建和运行同一目标目录的测试程序，导致旧进程的执行器路径失效；随后改为构建完成后固定程序执行并核对摘要。首轮审批测试还暴露了锁释放和固定轮数断言问题，均已修正。队列重启测试最初将后续 VERIFY 的两次正常调用误算成重复执行，现逐条核对派单和阶段，并确认 BUILD 只接收一次。相关原始失败保留在 `first-*.log`，未记为产品通过证据。技能验证器使用系统 Python，项目虚拟环境缺少 PyYAML；应用运行不依赖该验证器。

补充的 [发布排队与重启验收](evidence/project-pipeline-2026-12-14/publication-queue-restart.log) 实际持有同仓发布锁，在审核保留状态重开 Session，再释放锁完成交付；既有 BUILD 的 Worker 和 Reviewer 未重复执行，只继续原计划中尚未执行的 VERIFY。另有 [8 项 Referee 路由检查](evidence/project-pipeline-2026-12-14/referee-routing.log) 通过。

## 覆盖范围与剩余项

覆盖比较基线为 `92aaf28b3ba77318e674ba3a4ea78820a786c4c9`，终点为本次生产源码。Rust 只统计 LLVM 提供行记录的核心和 CLI 增改行，排除源文件内测试模块；未使用测试源码、生成物或其他模块增加分母。Python 只统计实际 `trace` 到的增改行，页面按与当前源码一致的 Chromium 执行区间统计增改非空行。

| 范围 | 命中 / 测量 |
| --- | --- |
| Rust 核心及 CLI 全部增改范围 | **1423 / 1494，未达标** |
| 新部署审批模块 | 231 / 231 |
| 新发布队列模块 | 110 / 110 |
| 新历史评测模块 | 121 / 121 |
| Python 改动 | 3 / 3 |
| 页面改动 | 8 / 8 |

[逐文件计数和未命中行](evidence/project-pipeline-2026-12-14/diff-coverage.json) 保留了真实范围、每行计数、受检程序摘要及采集诊断。剩余主要涉及严格策略异常、设计自动验收、发布等待与恢复仲裁分支，须继续补充相应的实际观察。此前会话的 918/1062 含有不同的统计范围，不能与本次分母直接比较。

采集中有一份子进程 profile 头损坏，原文件、大小、摘要和诊断保留在覆盖回执。合并有效计数时未采用该文件的命中数据；没有将这次采集异常或 100% 门槛标为通过。

## 原生程序

通过本机原生构建生成 `dist/native/linux-x86_64/auto-monitor-desktop` 和 `AutoMonitor-x86_64.run`。未使用 Docker，未替换宿主机 glibc。

将单文件复制到 `/tmp/am-resume-portable location/Auto Monitor.run`，以 `PATH=/usr/bin:/bin` 和独立缓存启动，实际观察 1040×720 窗口及 GTK、WebKit、私有 libc 的加载。完整进程映射中未出现项目 `target`、`/home/skn/anaconda3` 或 `libpython`，运行不依赖 Python、Conda 或项目构建目录。宿主机 glibc 为 2.28，便携入口要求 2.28，运行核心使用随包提供的 2.34 私有库。

- 单文件 SHA-256：`1edfd89d2e9831f1e84e53343f9609c81fca15350b01a621a76bcc2c4ef4052e`。
- 运行核心 SHA-256：`9525a715a32c375ca5addbe071c8d3930f899496d20b215d591bcb4a9c9bf964`。
- [原生构建输出](evidence/project-pipeline-2026-12-14/desktop-build.log)、[实际窗口、库映射及摘要](evidence/project-pipeline-2026-12-14/portable-native.log)。

原生检查证明本次程序的构建、启动和运行库兼容性；本次新增流程由上表的真实后端操作验证，不据窗口打开宣称旧版全部业务已经完成迁移。
