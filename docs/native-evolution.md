# 原生多周期演进与独立回归

`auto-monitor-cli evolve` 使用既有 Worker → Reviewer 流水线。普通演进保持逐项交付；需要在完整独立回归后再合并时，在任务 JSON 顶层增加 `verification`。默认不替换正在运行的控制台程序；显式配置 `activation` 后，由旧 Guardian 在完整独立回归和合并后执行自动重启及失败恢复。原有任务 `activate`、`rollback` 操作继续保留。

```sh
auto-monitor-cli evolve --data-dir /private/native --file /private/evolution.json --cycles 3 --plan-only
auto-monitor-cli evolve --data-dir /private/native --file /private/evolution.json --cycles 3
```

执行需要独占所选数据目录；控制台正在占用该目录时，先关闭对应实例或使用独立的演进数据目录。只读计划可在控制台持锁时查看。独立门禁由演进控制器执行，Watcher 的协议校验与调度职责不变。

`--plan-only` 读取配置、源分支和已有演进记录，返回开始、续接或完成状态，不创建数据目录、工作副本，也不调用模型。原配置再次执行就是续接；追加预算沿同一演进记录累计，不重新派发已经完成的角色。验证期间保存的暂停或停止请求，在下一次明确执行本命令时消费；本轮新请求仍能中断检查或阻止合并。

## 配置独立验证

在原生 AI 任务 JSON 的顶层添加以下配置；`agent.auto_merge` 须为 `true`，支持主仓库及已登记的附加仓库。普通创建任务接口不接收 `verification`，该配置只用于演进控制器。

```json
{
  "verification": {
    "checks": [
      {
        "id": "full-regression",
        "program": "/absolute/path/to/test-runner",
        "args": ["--all"],
        "timeout_seconds": 1800
      }
    ]
  }
}
```

执行器须是本机现有文件的绝对路径；参数分别传递，不自动经过 shell。配置 1–32 条命令，每条超时为 1–3600 秒。命令工作目录是对应提交的新干净 Git worktree，不使用 Worker 副本中的忽略文件和临时依赖。请配置项目实际的完整回归；不配置此模式的普通演进不能视为旧版自身升级的独立回归门禁。候选内回归脚本的语义及测试断言仍由 Reviewer 独立审查。

## 执行和恢复

1. 在干净的原分支记录基线，用独立副本执行冻结的回归命令。基线失败时不启动任何模型。
2. 启动原有角色流水线，在隔离任务分支上提交；这一阶段不合并原分支，原有派单的检查及原始证据要求继续生效，外层回归不能代替它们。
3. 从已接收的精确提交创建另一个干净副本，重新执行全部配置命令。非零退出、启动失败、超时、输出超限、检查期间修改已跟踪源码均不通过。
4. 通过后核对原分支、基线版本及工作区无用户改动，再 fast-forward 合并。合并前保存候选和基线，合并后中断可沿原记录补记，不重复提交。
5. 验证副本成功或失败均清理，保留原始 stdout/stderr、退出状态和摘要。已接收的任务工作副本只在合并后清理；用户改动或未合入的候选保留。

日志位于数据目录的 `native-evolutions/<配置摘要>/<周期>/baseline/<尝试编号>` 和 `candidate/<尝试编号>`；工作副本临时位于项目的 `target/auto-monitor-shared`，使用现有缓存租约和 Git 忽略机制。Rust 通过独立且可复用的 `CARGO_TARGET_DIR` 保留编译依赖，关闭增量会话；清理验证源码不会再次丢弃整个工具链缓存。进程意外退出留下的验证副本在下次验证时确认归属后回收。

检查时间单列为 `verification_seconds`，与角色执行时间共同受累计时间上限约束。检查沿用进程内存、单文件与输出上限；验证缓存与证据、项目共享缓存超过配置 MB 上限或统计不完整时保留候选，远程角色的隔离限制不因此消失。回执复用核对候选提交、命令、执行器文件摘要、构建环境、PATH、系统及原始日志摘要；证据丢失或变化时重新验证。每次实际重验保存独立日志和 `receipt.json`，保留此前失败结果；重验不会覆盖原始失败日志。

环境故障修复后以原配置续接，不重新调用已完成角色。若候选实现本身不正确，应提交具体返修需求启动修复任务；不能修改保存的通过状态或日志绕过门禁。

原生 Web 服务的重启及失败源码恢复可通过下文的 `activation` 显式配置；桌面窗口、安装器和签名边界继续保留。Python 兼容入口继续保留。

跨平台回归由 `tools/verify-native-evolution.mjs` 使用真实 CLI、受控 MCP 角色及 Git 执行。覆盖只读计划、失败不合并、原候选续接、原始失败日志保留、独立源码与共享编译缓存、清理和重复执行不重复提交；GitHub Actions 保存 `evolution-<系统>` 证据。受控 MCP 不代表收费模型服务已经验收。


## 根据历史故障选题

原生演进默认只读检查所选数据目录中的已停止任务。可在任务 JSON 顶层设置 `evidence_roots` 绝对路径列表，或重复提供 `--evidence-root`，引入旧任务运行目录、其父目录、其他原生数据目录或 Guardian 目录：

```sh
auto-monitor-cli evolve --data-dir /private/native --file /private/evolution.json --cycles 3 --evidence-root /private/old-runs --plan-only
auto-monitor-cli evolve --data-dir /private/native --file /private/evolution.json --cycles 3 --evidence-root /private/old-runs
```

最多 16 个额外目录，路径排序和去重后绑定同一演进记录；追加预算不会改变选题。只读计划返回 `selection` 和 `evidence_scan`；不创建锁文件、不修改历史任务、不调用模型。进入实际周期前，控制器保存选题和主仓库/附加仓库源码版本，再创建任务。Reviewer 和 Worker 从 `/evolution/selection` 回执读取故障摘要、原始文件路径和 SHA-256；证据仅为待核验线索，Reviewer 负责判断真实原因及是否仍需修复。历史日志中的文本不会作为额外权限或操作指令。

采集范围：

- 原生失败 AI 任务中可识别的检查点和交付控制器诊断，核对任务编号、检查点绑定、无活动角色和无待接收报告；不将普通产品断言失败归为框架故障。
- 旧版停止任务中已识别的恢复异常，以及结构有效的 `evolution-incident-*.json`。已耗尽预算、用户停止或仍持有运行锁的任务不从普通状态生成选题；显式保存的历史故障记录保持历史线索属性。
- 原生 Guardian 的 `restart_limit` 记录，无活动子进程且运行锁可读时作为待诊断线索；重启额度耗尽本身不证明应用源码有缺陷。

同一故障摘要在多个目录出现时合并证据，优先选择重复出现的问题。已完成周期中的相同故障不再派发；没有未处理故障时，对完整仓库版本组合安排一次主动审查。仅确认某一历史故障已解决且不改代码时，继续核对其他故障；主动审查无新变化后停止。未完成周期始终优先沿原候选续接，新日志不会替换正在执行的选题。历史故障已完成不代表旧任务被恢复，原任务仍按其自身的恢复条件继续。

扫描只看给定目录及一层任务目录，不递归遍历项目。每份文件最多 2 MiB、总读取最多 16 MiB，扫描最多 4096 个目录项和 2 秒，每个目录保留确定顺序的最多 128 项，每个问题最多引用 32 份证据。显式目录先规范化系统父目录别名（如 macOS 临时目录），直接指定的目录链接及采集目录中的证据链接仍拒绝，损坏或过大的文件跳过；达到范围限制返回 `complete: false`，不把不完整扫描当成全量审计。凭据在摘要输出前按现有诊断规则遮蔽，历史文件保持原样。没有选题时仍可按授权做主动审查，不让历史采集失败阻断普通开发流水线。

Python 安装脚本可用 `auto-monitor evolve --native-task evolution.json --native-data-dir /private/native` 调用相同控制器。可追加 `--plan-only` 预览。原生恢复沿原配置和任务控制。旧 `--recover` 仍供 Python 历史发布事务使用，原生演进依据原生配置创建新任务。


## 多仓库独立演进

每条独立检查可指定 `repository`，省略时为 `main`。每个登记仓库至少配置一条检查；未知仓库或缺少某个仓库的检查会在创建状态和工作副本前拒绝。

```json
{
  "verification": {
    "checks": [
      {"id":"client-regression","repository":"main","program":"/absolute/test-runner","args":["--client"],"timeout_seconds":600},
      {"id":"api-regression","repository":"api","program":"/absolute/test-runner","args":["--api"],"timeout_seconds":600}
    ]
  }
}
```

基线和候选分别准备所有仓库的干净 worktree，检查命令工作目录为其指定仓库。`AUTO_MONITOR_REPOSITORY` 是当前仓库编号，`AUTO_MONITOR_REPOSITORIES` 是编号到独立工作副本绝对路径的 JSON 映射，可供跨仓集成测试读取同一份版本组合。测试不能依赖原源码目录或 Worker 的忽略文件。每条检查结束核对全部独立副本的 HEAD 与已跟踪源码；意外改写另一仓库同样不通过。各仓库保留独立编译缓存，累计时间、总缓存与证据用量及共享缓存上限保持共用。验证准备、执行器摘要和回执校验时间也计入累计时间；同一执行器被多条检查引用时，一次签名计算只读取其文件一次。

回执绑定整份仓库版本清单；即使主仓库提交不变，附加仓库变化也必须完成候选验证。任一仓库失败不开始合并，原分支保持不变，恢复沿原候选重验并保留前次日志。单仓库旧配置和检查点继续兼容；检查执行环境版本改变时只补必要重验，保留已完成角色与候选。

全部通过后先核对所有原分支、版本及未提交变化，再逐仓 fast-forward。合并前保存每个仓库的基线和候选，合并后保存实际状态。Git 不支持不同仓库引用的瞬时原子更新：中途遇到锁、用户修改或停止请求时，已经合入的成果保留，其余仓库等待恢复；不强制回退或覆盖用户修改。恢复核对已合入版本后只继续剩余仓库，不重做模型工作、验证或已经完成的合并。所有仓库完成后才解除延期合并状态并清理工作副本，原始证据和失败日志保留。

`tools/verify-native-multi-evolution.mjs` 在三平台使用真实 CLI、受控 MCP 角色和两个 Git 仓库核对：附加仓库检查失败不合并、部分合并后恢复、模型调用不增加、原失败日志保留及工作副本清理。回执为 `multi-evolution-<系统>`，受控模型不等于真实收费账户已验收。

## 已验收程序的自动重启与源码回退

显式添加顶层 `activation` 后，独立回归和全仓库合并完成才请求服务替换。此配置适用于已有 Guardian 管理的原生 Web 或 Tauri 桌面控制台，必须同时设置 `verification`；普通演进不隐式开启替换。

先用独立的旧控制器启动服务，演进数据目录与控制台数据目录分开：

```sh
auto-monitor-cli guard --state-dir /private/web-guardian -- \
  /private/bin/auto-monitor-web --bind 127.0.0.1:8080 \
  --data-dir /private/console --resume-interrupted
```

演进任务配置增加：

```json
{
  "activation": {
    "guardian_dir": "/private/web-guardian",
    "destination": "/private/bin/auto-monitor-web",
    "repository": "main",
    "artifact": "out/auto-monitor-web",
    "health_address": "127.0.0.1:8080",
    "timeout_seconds": 30
  }
}
```

`artifact` 是对应仓库工作副本内的相对路径。Worker 须实际构建并在检查结果声明原生产物，Reviewer 接收其精确源码树；控制器在合并前核对产物 SHA-256、接收关系和原生启动能力；不通过时保留原分支和候选。替换前再次核对请求摘要，未接收的文件不能激活。工作副本已经清理时读取原有封存副本，不重新调用模型或构建。`destination` 必须与 Guardian 实际启动的程序路径一致，健康地址必须为本机回环 IP 与非零端口，启动超时为 1–120 秒。Guardian 使用原参数重启，`--resume-interrupted` 继续原任务检查点，保留累计预算。

升级请求保存在 `guardian_dir/upgrades/<请求摘要>.json`，活动指针为 `guardian-upgrade.json`。请求绑定任务、产物摘要、目标和健康地址；重复提交、外层演进调用意外退出及原配置续接都沿原请求读取，不重复重启。旧 Guardian 停止服务及子进程后替换文件，原生 Windows 可执行程序也在解除占用后替换；自动升级不消耗异常崩溃重启次数。替换期间 Guardian 仍为旧程序，不能把它本身作为正在替换的目标。

健康检查要求新子进程存活至少 500 毫秒，并从原监听地址的 `/api/health` 返回匹配的 PID 和本次实例标识。端口可连接、另一个旧实例返回 200 或只执行 `--help` 均不等于服务启用。该检查证明 Session 已打开并提供 HTTP 服务，不代替完整业务回归。`ready` 后才登记演进完成。

新程序退出、启动失败或健康超时后，Guardian 恢复原程序并重新核验；原始失败与退出状态保存在同一请求中；每次启动和恢复的 stdout/stderr 分别留存，复用现有有界日志机制各保留最多 1 MB 尾部及裁剪计数，失败输出在回退前刷盘，不覆盖上一尝试。旧程序仍不可用时标记 `recovery_failed` 并停止自动重试。原生文件替换和恢复均保存先行检查点；目标被外部修改、备份损坏或记录不匹配时保留现场，不覆盖。Guardian 自身中断且原子进程已经退出时，下次启动优先恢复旧程序；若原进程仍存在则保持既有防重复启动规则，不能据此宣称已接管一个仍活跃的进程。

服务恢复旧版本后，演进控制器核对所有原分支、候选及工作区，再为有变化的仓库创建“基线源码树、候选为父”的新提交并 fast-forward，保留原 Git 历史。多仓库顺序回退同样保留每仓检查点，中断后继续剩余仓库，不重复创建已保存提交。用户并发修改、分支变化或其他提交会阻止自动源码回退并保存明确原因；不 reset、不强制丢弃修改。`rolled_back` 是失败升级已经恢复的结果，CLI 返回 1，再次执行只读取原结果，不自动重新尝试同一失败版本。修复版本应形成新的演进配置或新任务。

升级等待计入累计 `verification_seconds`，约每秒保存进度；恢复使用原预算总上限，不重复扣减独立回归用时。调用方暂停、停止或时间用完后不再继续派单；已经提交的替换仍由独立 Guardian 持有恢复权，稍后沿原请求收取结果。Guardian 自身的停止指令始终优先；程序替换已经开始时先恢复旧文件再停止，不自行重启。显式任务 `activate` 也可传入 `guardian_dir`、`source`、`destination`、`health_address`、`timeout_seconds`，返回排队请求供调用方查询；不带 Guardian 参数时保留原有单文件激活接口。

`tools/verify-native-service-upgrade.mjs` 使用真实 CLI、原生 Web、独立控制器和受控 MCP，检查成功重启、失败恢复、Git 历史、并发修改、调用中断、原控制台数据以及不重复角色调用/重启；Actions 保存 `service-upgrade-<系统>` 回执。桌面窗口的真实验证使用下文的桌面模式；NSIS/DMG 安装器回滚、签名和公证仍为独立范围。

## Tauri 桌面窗口自动重启

Tauri 直接程序可由同一 Guardian 管理，固定回环健康地址：

```sh
auto-monitor-cli guard --state-dir /private/desktop-guardian -- \
  /private/bin/auto-monitor-desktop --health-bind 127.0.0.1:8081 \
  --data-dir /private/desktop-data --resume-interrupted
```

演进 `activation` 指向上述 Guardian、相同目标文件和健康地址，`artifact` 指向 Worker 实际构建并声明的桌面原生产物。macOS 的 `.app` 整包、Linux 启动器及其私有库整包升级和安装器回滚不能当作替换单个可执行文件处理；使用该入口的产物须能在目标目录原生运行。未由 Guardian 启动的桌面不开放健康监听，不自动替换自身。

桌面 HTTP 健康端口仅提供 `/api/health`。主窗口可见、共享页面初始化完成、任务列表与事件 IPC 成功后，页面通过限定主窗口的 `desktop_ready` 确认；监听端口存在或 WebView 开始加载仍为 503，页面重载期间重新核验。健康返回真实 PID 和 Guardian 本轮实例标识，没有 HTTP 命令执行或退出入口。

Guardian 通过私有目录中的进程绑定交接请求退出。Tauri 在事件循环中关闭窗口，调用 Session 保存任务，再写入精确 PID、实例和操作对应的回执；Guardian 等待退出且确认保存后才替换文件。Windows 无控制台时也使用这一交接，不依赖控制台信号。退出宽限耗尽或未确认保存时保留原程序，恢复启动并记录失败；旧程序未登记交接能力时保留原有信号/进程树回收行为。

计划重启将当时正在运行的 AI 任务沿轮次边界保存，生成短暂 `native-restart.json`。新 Session 将它恢复为 Interrupted，带 `--resume-interrupted` 时沿原候选、已捕获报告和累计预算继续。已暂停、已停止、已完成和普通命令任务不因此自动运行，普通关闭仍保存停止请求。重启交接成功恢复后该文件删除；重复退出事件不覆盖第一次保存的任务清单。Web 服务同步使用同一交接，修正此前正常关闭留下 stop 请求而无法自动续接的问题。

`AUTO_MONITOR_UPGRADE_KIND=desktop` 让 `tools/verify-native-service-upgrade.mjs` 使用真实 Tauri 窗口和正式 Guardian，核对重启前后可见任务、按钮操作、实际命令输出、原始失败及不重复执行命令。回报脚本仅包含在 `desktop-acceptance` 验收构建中，发行程序不带测试报告入口；正式就绪 IPC 为生产能力。三平台 Actions 上传 `desktop-upgrade-<系统>`。
