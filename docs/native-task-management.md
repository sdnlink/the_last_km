# 原生任务管理与报告修正

从左侧按名称、任务编号或状态找到任务。任务抬头显示名称、编号和状态，右侧「任务操作」提供目录、归档、删除和角色报告修正。右键任务摘要也能打开同一操作菜单。Web 和 Tauri 共用任务工作区。

AI 任务从顶部「派单」查看开发派单和逐条需求详设。列表仅显示编号、摘要和状态，可按编号或摘要搜索，开发派单另可筛选状态。点击「详情」可看输入、预期输出、前置依赖、验证方式及审查结论。

从「交付」查看交付状态。展开「任务详情」可查看实际产物、检查与证据和 Git 提交。开发派单的当前条目来自控制器的调度结果。

## 归档和恢复

「归档任务」从活动任务列表移出记录，在侧栏「归档任务」中标记为已归档。「删除任务」永久删除任务记录、候选工作副本、日志、回执、内部备份和任务临时分支，不写入归档、不能恢复；项目原分支的代码和 Git 历史保留。仅明确点击「归档任务」才保留记录和证据供恢复。

活动角色运行时先暂停或停止，再归档或移除。归档会停止该任务的项目预览，并保存暂停控制，避免遗留的继续请求复活任务。任务记录移动到 `<data-dir>/native-archive/<id>.json`，同时记录操作类型和时间。旧归档没有时间时明确显示未记录，不补造历史时间。

在归档列表中选择任务，可查看检查点和交付证据，并按模块、尝试编号及 stdout/stderr 读取原始日志。日志按页读取，页面最多保留最近 1 MiB，后端不通过用户提供的任意路径打开日志。损坏记录单独显示错误，不阻止其他归档查看；列表支持分页。

点击「恢复任务」后，记录回到活动任务列表。未完成任务恢复为已暂停，已有暂停、停止控制不会被改为启动；完成的任务仍为已完成。恢复本身不调用模型、不重新验收、不重建工作副本，也不修改原候选或预算。需要继续开发时使用原任务的恢复操作。任务编号冲突会拒绝恢复，不覆盖现有记录；归档编号也继续参与新任务编号分配。

## 修正角色报告

角色报告格式错误时，在「执行」区点「查看错误与修正」，也可从「任务操作」打开「修正角色报告」。界面显示阶段、调用次数、原始错误、修改步骤、当前检查点的 JSON 模板和原始报告。任务运行期间只能读取，修改需先暂停或停止；没有待修正报告时显示具体状态。

在「修正后的角色报告（JSON）」中调整已有报告，选择「保存修正」，或「保存并续审」。保存并续审会先保存，再恢复原任务；恢复失败会明确保留已保存状态。JSON 格式、协议结构、任务编号、候选与输入版本须匹配，旧页面的修正请求会被拒绝，页面保留编辑内容。规划合同及实际检查仍由原流程继续校验，保存修正不代表业务验收通过。

每次修正保存原文、替换内容、阶段、绑定、调用编号、时间及 `operator=user`，位于任务的 `report-corrections/`。原始 `turns/<call>/report.json` 和检查日志保持不变。`report-update.json` 事务用于恢复审计、检查点与工作流之间的中断写入；从原候选继续，已经完成的 Worker 不会因为修正报告而自动重做。

## 接口

归档服务使用现有 HTTP `/api/service/<action>` 和 Tauri `service_operation`：

- `archives`：`offset`、`limit`（1–200）；返回列表、总数和下一页位置。
- `archive-detail`：`task_id`；返回记录、尝试编号和可用的检查点、证据。
- `archive-log`：`task_id`、`module_id`、`attempt`、`stream`，可选 `offset`、`limit`；返回原始字节及下一页位置。
- `restore-task`：`task_id`；恢复记录，不启动角色。

现有任务操作 `archive`、`delete` 保留兼容；`report-draft` 返回报告、同一检查点生成的 `template` 及版本摘要，`retry-report` 接收 `report` 与可选的 `revision`。共享页面始终提交版本摘要，CLI 旧格式仅提供报告仍可使用。

AI 任务的 `detail` 返回 `current_assignment`，值为控制器按检查点选出的派单编号。任务结束或无可执行派单时返回 `null`。
任务进度的 `design_requirement` 表示正在提交或单独审核的详设条目。执行看板用它定位详设报错，仍可在派单页查看之后的开发安排。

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

## 任务完整清理

归档页每项「清理归档」预览任务专属目录、工作副本和独占附件，点击「执行归档清理」后永久移除整项任务；「清空归档任务」逐项永久删除全部归档。清理后列表不再保留该任务，也不生成新的审计备份或删除存档。显式「归档任务」仍可用于用户主动保留任务，普通日志轮换仍沿用日志保留策略。

共享 HTTP/IPC 服务新增 `delete-preview`、`delete-archive`，接收 `task_id`；预览返回 `revision`，清理可携带其摘要拒绝过期预览。活动任务 `delete`、`cleanup` 与归档清理共用完整删除实现；仅清理已交付工作副本的旧行为使用明确的 `workspace-cleanup`，不用于任务删除。运行中的任务须先停止；预览与浏览器会话自动关闭，任务工作副本从 Git 注销后删除临时分支。项目原分支及其他任务的数据不删除；共用工具链缓存和仍被其他任务引用的附件保留，独占上传附件一并删除，任务专属巡检日程及本地配置同步移除。独立演进中的该任务回执目录和历史内容也删除；与其他任务共用的演进只保留轮次占位，维持其他任务的轮次编号，不保留已清理任务编号或证据。

删除中断时仅保留短暂的 `native-delete/<id>.json` 事务，下一次打开数据目录继续清理；成功后事务本身也删除，不留下任务存档。任务编号使用独立递增计数，删除不会让旧编号被新任务复用。路径、工作副本及 Git 分支归属不匹配时报告错误，不删除其他任务或项目目录。

```sh
auto-monitor-cli tasks delete --data-dir /path/to/state --task task-1
auto-monitor-cli tasks delete-archive --data-dir /path/to/state --task task-2
```
