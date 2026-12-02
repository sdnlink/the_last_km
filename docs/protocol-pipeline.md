# 角色职责流水线

所有新任务及可迁移的历史审核任务统一使用 `pipeline_mode=protocol`。Watcher 仅做格式化协议校验、消息路由、检查点与运行控制；具体执行交给 Worker，验收判断交给 Reviewer。

| 角色 | 工作 |
| --- | --- |
| Worker | 实现、修复、全部构建和测试、环境准备、性能采样、浏览器及其他现场取证；返回原始输出和结构化执行结果。 |
| Reviewer | 定义需求、计划和验收；独立审查代码及实际证据；接收交付或向 Worker 提出具体要求。 |
| 独立覆盖 Reviewer | 按需复核计划与用户要求的覆盖，向规划 Reviewer 返回修订意见。 |
| Watcher | 校验 JSON、字段、枚举、编号和版本绑定；调用角色、转交结论、保存状态，按接收结论触发机械发布。 |
| Referee | 诊断异常，决定重试 Worker、补审 Reviewer、重排计划或等待真实外部条件。 |
| Guardian | 看守进程，意外退出时按原检查点与累计重启额度恢复。 |
| 执行工具 | 浏览器、测试运行器、基准程序和数据库入口，由 Worker 使用。 |
| 控制台 | 提供任务操作、状态、角色报告、执行结果和原始产物入口。 |
| 权限机制 | 按现有授权控制操作能力，保留真实拒绝或审批服务错误。 |

```mermaid
flowchart TD
    U[用户目标与授权] --> P[Reviewer 规划]
    P --> W[Watcher 校验并转交]
    W --> E[Worker 实现、测试、环境准备和取证]
    E -->|执行结果与原始证据| W
    W --> R[Reviewer 独立审核]
    R -->|revise：具体执行要求| W
    R -->|accept| A[Watcher 登记并触发本地提交]
    A --> N[下一派单、排队需求或完成]
    W -->|异常记录| F[Referee 恢复决定]
    F --> W
```

## 协议与结论

协议定义在 `auto_monitor/pipeline_protocol.py`。角色返回 `version`、`action`、`task_id`、`candidate_id`、`input_revision`、`summary`、`requests`、`evidence`、`blockers`、`plan`、`retired_task_ids`、`modules`、`module_ids`、`execution_results`、`issue_resolutions` 和 `wait_condition`。没有内容的字段填空字符串或空数组。已有 v1 报告省略 `retired_task_ids` 时按空数组处理，已捕获结果仍可续接。

| 阶段 | 动作 |
| --- | --- |
| 规划 | `dispatch`、`wait` |
| Worker 执行 | `submit`、`wait` |
| Reviewer 审核 | `accept`、`revise`、`dispatch`、`wait` |
| 独立覆盖复核 | `accept`、`revise` |
| Referee 恢复 | `retry_worker`、`retry_reviewer`、`replan`、`wait` |

格式错误返回原角色，明确具体字段和正确填法；原候选、已完成操作和证据保留，不因此重启另一个 Worker。Reviewer 返回 `revise` 后，`requests` 直接进入下一轮 Worker。取证、缺依赖或临时目录准备不再要求人工先登记执行器。

规划校验分别指出重复编号、已验收编号、未知引用及依赖顺序错误，并标出具体数组位置。原生角色 Schema 的简写引用只列出当前待办；新增派单使用完整字段。跨仓工作区、关联运行目录和发出方合同原样提供给角色核对，不再使用旧 Watcher 检查门禁。新协议已验收记录在控制台显示 Reviewer 接收信息，与历史回执分别展示。

插入修复或调整计划时，`plan` 省略的原有待办保留在后面，防止一项局部修复覆盖整份剩余计划。确需撤销或替换未接收派单时，由 Reviewer 在 `retired_task_ids` 明确列出编号，并在 `summary` 说明原因；不能撤销已接收成果，也不能留下指向已撤销编号的依赖。

Worker 的每项执行结果包含检查编号、实际命令、状态、退出码、stdout/stderr 路径及产物列表。程序不把执行失败改写为通过，也不根据测试断言代替 Reviewer 作出业务结论。Reviewer 必须核对原始证据后独立判断。

## 执行与隔离

验证任务的源码保持只读，Worker 在本轮 `worker-execution/<轮次>` 目录写脚本、构建产物、临时数据库及日志。原生 Worker 使用 Bubblewrap 将源码只读挂载并将该目录单独挂为可写；daemon Worker 使用独立源码副本，实际文件访问范围由 daemon 后端权限控制，副本不等同于操作系统强制隔离。既有凭据和外部操作仍受实际执行后端的权限约束。

`approved_check_commands` 是交给 Worker 的检查清单，Watcher 不执行其中的 shell 命令。动态性能基准和浏览器验证也由 Worker 自己使用现有工具执行。Reviewer 只读查看这些结果，Referee 不代跑测试。

控制台将结果标为“Worker 报告通过/失败/受阻”，与 Reviewer 的接收结论分别展示。stdout/stderr 和产物只能通过已记录的 Worker 执行目录读取；接口不接受任意本机路径或符号链接逃逸。

## 检查点、发布与恢复

`protocol-pipeline.json` 保存阶段、角色输入版本、执行要求、捕获的完整角色结果和当前候选。模型调用沿用原任务的时间、调用和存储预算。已捕获结果在恢复时继续接收，不因预算或进程中断重复真实执行。

接收后先保存发布阶段，再使用原有 Git 原子发布事务。保留用户无关暂存内容、原分支和已发布提交，不推送远程。当前需求最终验收后才领取队首需求；等待项不会提前发送给当前 Worker。

暂停、停止、工作区锁、预算和输入版本检查仍属于运行控制。用户在审核期间追加要求时，旧审核不会直接发布；新输入转交 Reviewer 合并。

编译缓存默认保存在任务项目目录的 `.auto-monitor/worker-cache`；原生 Worker 的 `CARGO_TARGET_DIR` 和只读验证的可写挂载均指向此处。运行目录保存检查点、日志及原始证据。历史运行恢复时，在旧角色停止后迁移原缓存，保留旧路径的兼容链接和已有编译产物；已有项目缓存不会被覆盖。

运行目录仍超限时登记 `run_storage` 等待条件，控制台检测空间恢复后沿检查点继续。模型连接失败在原角色有限重试，超出本轮重试额度后登记自动恢复，继续原审核或规划阶段，复用已完成的 Worker 结果；服务连接失败不会额外派发 Referee。最终交付后的会话清理失败仅重试清理，恢复完成后仍显示 Reviewer 的原交付摘要。

原始日志支持带阶段和调用编号的新文件名。按轮次保存的 `*-worker-execution.json` 索引独立保留，使旧轮次从状态列表裁剪后，已声明的产物仍可核对和读取；裁剪计数随路由检查点一起保存。

## 历史数据与恢复

旧执行引擎和 `--pipeline-mode=legacy` 已删除。恢复已有审核任务时，程序沿原运行目录迁到 protocol，保留原始需求、当前派单、已接受成果、历史证据、Git 记录及累计预算。历史回执仅供 Worker 和 Reviewer 核对，不再触发旧门禁或创建补验子任务。

没有独立 Reviewer 的旧任务须先配置 Reviewer，不能沿已移除的免审核流程执行。已经完成的任务保留可读状态，不自动重新运行。旧启动清单中的周期审核、停滞计数和补审参数只在读取历史清单时剔除，不再提供运行开关。
