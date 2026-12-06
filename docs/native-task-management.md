# 原生任务管理与报告修正

任务详情底部的「任务管理」提供归档、删除，以及 AI 任务的角色报告修正。Web 和 Tauri 共用页面和后端；CLI 也可以读取归档、恢复记录和修正报告。

## 归档和恢复

「归档任务」从活动任务列表移出记录，在侧栏「归档任务」中标记为已归档。「删除任务」沿用原生后端既有的保留证据行为：从活动列表移除，在归档列表标记为已移除。两者都保留代码、Git 历史、候选、检查点、原始报告和日志，不执行永久擦除。

活动角色运行时先暂停或停止，再归档或移除。归档会停止该任务的项目预览，并保存暂停控制，避免遗留的继续请求复活任务。任务记录移动到 `<data-dir>/native-archive/<id>.json`，同时记录操作类型和时间。旧归档没有时间时明确显示未记录，不补造历史时间。

在归档列表中选择任务，可查看检查点和交付证据，并按模块、尝试编号及 stdout/stderr 读取原始日志。日志按页读取，页面最多保留最近 1 MiB，后端不通过用户提供的任意路径打开日志。损坏记录单独显示错误，不阻止其他归档查看；列表支持分页。

点击「恢复任务」后，记录回到活动任务列表。未完成任务恢复为已暂停，已有暂停、停止控制不会被改为启动；完成的任务仍为已完成。恢复本身不调用模型、不重新验收、不重建工作副本，也不修改原候选或预算。需要继续开发时使用原任务的恢复操作。任务编号冲突会拒绝恢复，不覆盖现有记录；归档编号也继续参与新任务编号分配。

## 修正角色报告

AI 任务的「修正角色报告」可读取当前已捕获或无效的角色报告，包括阶段、调用次数及实际失败原因。任务运行期间只能读取，修改需先暂停或停止；没有待修正报告时显示具体状态。

在「修正后的角色报告（JSON）」中调整已有报告，选择「保存修正」，或「保存并续审」。保存并续审会先保存，再恢复原任务；恢复失败会明确保留已保存状态。JSON 格式、协议结构、任务编号、候选与输入版本须匹配，旧页面的修正请求会被拒绝，页面保留编辑内容。规划合同及实际检查仍由原流程继续校验，保存修正不代表业务验收通过。

每次修正保存原文、替换内容、阶段、绑定、调用编号、时间及 `operator=user`，位于任务的 `report-corrections/`。原始 `turns/<call>/report.json` 和检查日志保持不变。`report-update.json` 事务用于恢复审计、检查点与工作流之间的中断写入；从原候选继续，已经完成的 Worker 不会因为修正报告而自动重做。

## 接口

归档服务使用现有 HTTP `/api/service/<action>` 和 Tauri `service_operation`：

- `archives`：`offset`、`limit`（1–200）；返回列表、总数和下一页位置。
- `archive-detail`：`task_id`；返回记录、尝试编号和可用的检查点、证据。
- `archive-log`：`task_id`、`module_id`、`attempt`、`stream`，可选 `offset`、`limit`；返回原始字节及下一页位置。
- `restore-task`：`task_id`；恢复记录，不启动角色。

现有任务操作 `archive`、`delete` 保留兼容；`report-draft` 返回报告和版本摘要，`retry-report` 接收 `report` 与可选的 `revision`。共享页面始终提交版本摘要，CLI 旧格式仅提供报告仍可使用。

```sh
auto-monitor-cli tasks archives --data-dir /path/to/state
auto-monitor-cli tasks archive-detail --data-dir /path/to/state --task task-1
auto-monitor-cli tasks restore-task --data-dir /path/to/state --task task-1
auto-monitor-cli tasks report-draft --data-dir /path/to/state --task task-1
auto-monitor-cli tasks retry-report --data-dir /path/to/state --task task-1 --file correction.json
```

## 验证入口

`agent_workflow` 测试覆盖证据与日志保留、归档后重开、编号冲突、预览结束、恢复不自动运行、报告版本冲突、保留原始报告、候选续接及修正事务恢复。`native_tasks` 测试覆盖 CLI 归档和恢复。

`web/tests/task-management.spec.mjs` 使用真实 Chrome、HTTP、Git 和受控本地角色，验证宽窄屏的归档、恢复、日志读取、删除、JSON 错误、旧版本拒绝及修正后续审。其他平台交叉编译与 Linux 的真实 Tauri 窗口验收分开记录；Python 兼容入口继续保留。

## 归档任务清理

归档页的保留与清理预览仅扫描归档任务，沿用全局与任务自己的保留策略。每条归档记录提供「清理归档」，展示该任务可清理文件、大小及保留原因，再通过绑定当前预览版本的「执行归档清理」执行。结果记录文件数、回收 MB 与清理时间。页面刷新、任务恢复或文件变化导致旧预览失效时，必须重新预览；不会沿旧版本继续删除。

清理只处理后端识别且符合保留策略的日志与旧副本，不删除任务清单、恢复检查点、用户源码或被引用的交付证据。最近归档、未完成任务及被证据引用的文件可能仍需保留，预览显示具体原因；任务仍可查看和恢复。真实 Chrome 宽窄屏回归覆盖归档日志裁剪、原始尾部读取、未知文件保留，以及归档清理后的任务记录仍可读取。
