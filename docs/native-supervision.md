# 原生定时巡检

概览中的「全局巡检」管理当前数据目录的日程；任务详情中的「任务巡检」只观察该任务。两者使用独立日程，新建任务时也可勾选「启用任务巡检」。默认不启用，不填写巡检配置仍可创建和运行任务。

展开面板后读取 Paseo 状态，填写五字段 Cron、IANA 时区及执行器或执行器/模型，再保存。保存已有日程会更新原 ID，并保留暂停状态；暂停、恢复与刷新均作用于当前面板。开发任务的暂停与巡检日程的暂停相互独立。面板不会跟随任务列表轮询反复请求 Paseo。

## 运行条件

在执行器设置中配置 Paseo CLI 路径，并准备可连接的本机 Paseo daemon。日程由 daemon 按时区执行，关闭 Auto Monitor 窗口后仍可触发。模型调用由 Paseo 管理，不计入开发任务的累计调用预算；可指定 `codex/gpt-6.1-sol` 等已配置的后端和模型。

Linux 单文件程序保存日程时使用原始 `.run` 的绝对路径，不引用解压缓存、私有动态加载器或编译目录。Web 和 CLI 使用其可执行文件路径。移动程序或数据目录后需要重新保存日程；移动数据目录前先暂停原日程，避免旧绑定继续触发。

巡检提示包含绑定目录、可选任务 ID 和编译时内置的 paseo-watch 技能。一次性观察命令不打开 GUI、不要求 Python，也可在控制台持有写会话时读取：

```sh
/绝对路径/AutoMonitor-x86_64.run watch --data-dir /绝对路径/state --iterations 1
/绝对路径/AutoMonitor-x86_64.run watch --data-dir /绝对路径/state --task task-1 --iterations 1
```

观察命令只读任务和工作流快照。巡检模型按提示核对交付与证据，不执行候选检查，不修改代码、Git、任务或预算，不恢复或停止任务。Codex 使用 Paseo 的 `auto` 模式，Claude 使用 `plan`；这些配置与提示不构成等效 OS 文件隔离，Paseo daemon 的隔离缺口仍见迁移清单 G11。

## 接口与持久化

- 全局：`POST /api/service/supervision`；单任务：`POST /api/tasks/:id/supervision`。
- Tauri：共用 `service_operation` 与 `task_operation`。网络操作在后台线程执行。
- CLI：`auto-monitor-cli supervision --data-dir /绝对路径/state [--task task-1] [--file payload.json]`。
- 查询使用 `{}`；保存使用下列对象；暂停、恢复分别使用 `{"action":"pause"}`、`{"action":"resume"}`。

```json
{
  "action": "save",
  "cron": "*/15 * * * *",
  "timezone": "Asia/Shanghai",
  "provider": "codex/gpt-6.1-sol"
}
```

新建任务的顶层可选字段 `supervision` 使用相同三个配置字段，去掉 `action`。配置无效时在创建前报错；任务保存成功但 Paseo 失败时仍返回任务及 `supervision_error`，界面在该任务巡检面板显示错误，保留偏好供重试。

数据目录中的 `supervision.json` 保存各作用域的偏好、最近状态、待确认操作和错误；`supervision.lock` 串行化变更。日程名称使用规范数据目录的 SHA-256 前十二位，单任务再附任务 ID，兼容旧 `Auto Moniter` 拼写。重复保存先核对服务端已有日程，响应丢失后重试复用已有 ID；多个同名日程、错误归属或编号会拒绝接收，不修改其他日程。

服务不可用时显示「巡检服务不可用」并保留输入能力，不把缓存状态当作正在运行。恢复服务后可刷新核对；保存和重试成功后清除对应错误。具体 Cron 语义及模型可用性由 Paseo 服务验证。

目前提供创建、更新、暂停、恢复和刷新；尚无删除、立即触发和任务归档后自动暂停的页面联动。删除或迁移任务数据前，应先暂停相关巡检日程。模型报告和调用记录由 Paseo 保存。

## 验证边界

Rust 回归覆盖全局/单任务隔离、持久化、失败保留、响应丢失、并发保存、非法输入及只读观察；真实 Chrome 覆盖宽屏和窄屏配置闭环。Linux 最终发行程序已实际完成 Tauri 日程保存及无显示环境的只读观察，巡检前后任务文件摘要一致。独立真实 Paseo daemon 验证创建、同 ID 更新、暂停、恢复、时区和下次触发时间，最终清理测试日程及服务；未实际触发模型调用。Windows/macOS 真实桌面与付费模型执行仍待验收。
