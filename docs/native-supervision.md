# 原生定时巡检

「全局巡检」观察当前数据目录的任务。单任务的「任务配置 → 监控与恢复」显示实时状态，原「任务巡检」日程保留在「定时巡检」。创建任务时可选择启用任务巡检。两种日程独立，默认均关闭。

配置五字段 Cron 和 IANA 时区后保存，页面可刷新、暂停、恢复和查看下次执行及最近一次巡检时间。无需安装 Paseo、配置模型或连接外部服务。Web 服务或桌面程序运行期间，原生控制线程每 30 秒检查到期日程；重启后按最近一次到期时间补执行一次，不逐次补跑错过的时间。**关闭 Web 服务和桌面程序后不会继续巡检**。需全天运行时应让原生 Web 服务常驻。

巡检读取 `native-tasks` 中的任务记录和原生工作流进度，不运行模型、不执行候选测试、不修改任务、预算、代码或 Git，也不自动恢复任务。结果保存在数据目录的 `supervision.json`，包含 `last_report`（任务快照、与前次相比的状态变化和需关注的错误）、`last_run_at`、`next_run_at` 与错误；页面显示最近巡检时间、任务数量、变化及需关注的具体原因。巡检报告属于只读状态快照，不替代最终交付的证据核对。单任务删除时只清理该任务的巡检配置，全局配置保留。

已安装程序仍可无图形窗口执行一次只读观察：

```sh
AutoMonitor-x86_64.run watch --data-dir /绝对路径/state --iterations 1
AutoMonitor-x86_64.run watch --data-dir /绝对路径/state --task task-1 --iterations 1
```

Windows 使用安装目录下的 `auto-monitor-desktop.exe watch --data-dir <数据目录> --task task-1 --iterations 1`。一次性观察不创建或修改巡检日程，也不依赖 Python、Conda、Paseo 或源码目录。

## 接口

- 全局：`POST /api/service/supervision`；单任务：`POST /api/tasks/:id/supervision`。
- Tauri IPC：共用 `service_operation` 和 `task_operation`。
- CLI：`auto-monitor-cli supervision --data-dir <数据目录> [--task task-1] [--file payload.json]`。
- 查询使用 `{}`；暂停、恢复分别使用 `{"action":"pause"}`、`{"action":"resume"}`；保存使用：

```json
{"action":"save","cron":"*/15 * * * *","timezone":"Asia/Shanghai"}
```

Cron 支持数字、`*`、列表、范围和步长，星期中的 0 和 7 均表示周日。配置检查包括字段范围和有效时区；时区转换包含夏令时。保存已有日程保留暂停状态和最近报告。旧数据中的 `provider` 字段仍可读取，但原生巡检不会使用它；已保存的活动旧日程在程序启动后由原生线程执行一次并重新计算下次时间。此前通过 Paseo 创建的外部日程不会由本地迁移逻辑删除，如仍存在，应在原 Paseo 服务中单独清理，避免重复巡检。

## 异常诊断与本地配置恢复

原生 AI 任务结束并保存失败状态后，监控页显示原始错误。默认由用户点击「生成 AI 建议」，也可按任务启用失败时自动调用已有 Reviewer。诊断沿辅助 Reviewer 台账计入任务预算，按当前失败版本保存原因与修改步骤。自动诊断对同一失败只发起一次，调用失败后可手动重试。人工暂停或停止保留原状态。建议不会进入需求队列或修改任务，可通过同页的「打开报告修正」使用现有版本与格式校验。

读取建议使用任务操作 `monitor-diagnosis`，使用空载荷获取当前结果，`{"action":"analyze"}` 发起只读诊断。自动诊断的开关通过任务级 `supervision` 操作保存，载荷为 `{"action":"diagnosis","enabled":true}`。

在「监控与恢复 → 本地配置自动恢复」登记一条本地配置规则。模板和目标分别填写主 Git 仓库根目录下的文件名，例如 `runner.example.json` 和 `runner.local.json`。模板须为已提交的普通文件，目标须为 Git 忽略且未跟踪的文件。保存时绑定当前模板版本。Web 常驻进程和桌面程序共用此能力。

当角色在当前候选上报告 `path_exists`，且探测确认原项目中登记的目标缺失时，Auto Monitor 从绑定的 Git 模板原样恢复文件，不覆盖现有文件。随后重新探测，并沿原任务、候选和累计预算恢复角色。任务停止、暂停或预算不足时不会介入。同一条规则对同一等待只尝试一次，最近一次介入的原绑定、原因与结果可从页面或 `watch` 查看。模板版本变化时需重新保存规则。文件就绪后仍由原工作流完成验收。

CLI 查看和修改示例：

```sh
auto-monitor-cli tasks recovery-followup --data-dir /absolute/state --task task-1
auto-monitor-cli tasks recovery-followup --data-dir /absolute/state --task task-1 --file rule.json
```

`rule.json` 使用 `{"action":"save","template":"runner.example.json","target":"runner.local.json"}` 启用，或用 `{"action":"disable"}` 关闭。控制台持有写锁期间，通过任务页面更新，CLI 仍可只读查看。配置恢复以外的代码问题继续由原有 Worker、Reviewer 和 Referee 流程处理。

## 验证范围

core 集成测试覆盖不安装 Paseo 时的配置、定时触发、重复触发去重、暂停、重启、单任务删除、输入校验及任务文件只读性。真实 Chrome 宽窄屏测试覆盖配置和页面刷新，宽屏测试实际等待原生服务线程执行到期巡检。Linux 使用项目私有 GTK/WebKit 运行库成功构建原生 Tauri 桌面程序，并通过真实虚拟窗口验收；本机宿主 glibc 2.28，程序入口最高要求 GLIBC_2.2.5。当前机器没有 Windows MinGW 编译器；Windows 桌面运行及安装程序仍需在 Windows runner 验收。
