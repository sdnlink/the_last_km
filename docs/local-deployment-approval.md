# 本地部署审批

为已完成独立验收的原生任务增加显式发布审批。当前实现覆盖本机程序替换、事务恢复和回滚，生产目标以 `target` 标识记录；不连接远程主机，也不提供组织身份认证或多人会签。操作人 `actor` 是当前本地调用方填写的审计标签，不是经过认证的身份。Web 与桌面沿用当前应用访问边界，组织发布权限仍由部署环境管理。

审批绑定任务的 `binding`、已验收交付、制品 SHA-256、绝对来源路径、绝对目标路径、目标原文件摘要及目标标识。预检复用原生激活能力：只接收有候选绑定和原始产物记录的原生可执行程序，并在当前系统运行 `--help` 检查兼容性。不接收脚本，不因本地通过而宣称远程生产部署成功。

通过 CLI 操作时，先停止占用相同数据目录的控制台；运行中的 Web/桌面通过对应 HTTP/IPC 任务操作使用同一接口。

```sh
auto-monitor-cli tasks deployment-request --data-dir /absolute/data --task task-2 --file /tmp/release.json
auto-monitor-cli tasks deployment-status --data-dir /absolute/data --task task-2
auto-monitor-cli tasks deployment-decide --data-dir /absolute/data --task task-2 --file /tmp/decision.json
auto-monitor-cli tasks deployment-apply --data-dir /absolute/data --task task-2 --file /tmp/approved.json
auto-monitor-cli tasks deployment-rollback --data-dir /absolute/data --task task-2 --file /tmp/approved.json
```

`release.json`：

```json
{"source":"/absolute/accepted/program","destination":"/absolute/install/program","target":"production-local"}
```

`decision.json`：

```json
{"request_id":"复制 deployment-request 返回的 id","decision":"approve","actor":"release-reviewer"}
```

`approved.json`：

```json
{"request_id":"同一审批 id"}
```

HTTP 使用 `POST /api/tasks/<id>/<action>`，正文与 CLI 文件内容一致；`deployment-status` 正文为 `{}`。任务必须完成全部验收，变更审批和执行时须处于空闲状态。状态查询不启动工作。

| 操作 | 前提与结果 |
| --- | --- |
| `deployment-request` | 创建 `pending`，返回可审阅的完整请求。相同待处理、已批准或已部署请求重复调用复用原记录。 |
| `deployment-decide` | `decision` 为 `approve`、`reject` 或 `cancel`；操作人不能为空，最长 200 字节。可取消尚未执行的 `approved`，不能撤销正在执行的事务。 |
| `deployment-apply` | 只接受当前 `request_id` 对应的 `approved`；保存 `deploying` 后调用现有原生激活事务，成功保存 `deployed`。 |
| `deployment-rollback` | 对 `deploying`、`deployed` 或 `rolled_back` 使用原生回滚及原备份，重复成功不追加相同审计事件。 |
| `deployment-status` | 返回记录；尚未创建时返回 `{"status":"unconfigured"}`。 |

审批保存在任务执行目录的 `deployment-approval.json`。旧请求进入 `deployment-history/<id>.json`，取消、拒绝或回滚后重新发起生成新编号，旧审批不能用于新请求。`audit` 保存阶段、操作人及时间。候选、交付、制品或项目严格策略改变时拒绝原审批；目标在批准后被其他操作修改时保留现场，要求重新核对。请求阶段已经登记审批的任务，旧 `activate` 入口不能绕过审批直接替换程序。

执行中断后使用同一 `request_id` 重试 `deployment-apply`。原生激活事务核对目标和既有备份，已安装的同一制品不会再次备份或替换。部署失败保留 `deploying` 和原始激活记录，先修复具体环境错误，再恢复同一事务。回滚前仍核对目标是否被外部修改。审批不会自动触发执行，也不会增加任务预算或调用模型。

续接时仍核对审批绑定的原目标摘要。只有同一制品、同一目标、同一原文件摘要的原生 `prepared` 或 `installed` 事务，才能解释替换已经完成的中断窗口。其他激活的旧备份不能冒充本次审批的原文件；外部修改保持原样，不会因状态已经是 `deploying` 而被接收。
