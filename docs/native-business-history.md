# 原生业务进度、Git 详情与审计引用

任务详情的「业务交付」按派单展示模块、仓库、检查、证据和交付时间，可按模块筛选。已可用要求检查点已接收、保存了实际提交和证据、必要检查通过；只有执行结果或接收记录时显示待补验。模块与逐条需求覆盖继续使用原有验收区，不重新规划或另造验收结论。列表是保存结果的投影，当前角色和调用仍在任务进度中展示；面板展开后随版本变化刷新，查看结论或操作预览时保留焦点。

「查看提交」读取该任务已保存交付的仓库和提交，校验实际 Git tree，展示作者、提交时间、原分支、变更文件和差异。显示当前原分支是否仍包含该提交，与历史保存的合并标志分别提供；外部强制改写分支不修改历史接收。提交差异最多读取 2 MiB，超限明确提示，禁用外部 diff 和 textconv。接口只接收任务内交付编号，不能用任意提交或路径读取别的记录。

## Git 内保存结论

每次新原生交付接收时，将 Worker 报告、Reviewer 接收报告、派单、候选树、实际业务提交、输入版本、证据摘要和时间保存为一个 `record.json`。其 Git commit 只以此前审计 commit 为父节点，隐藏引用为 `refs/auto-monitor-audit/<20位标识>`。不把项目源码、构建目录或缓存重复写入审计树，也不改变业务分支的提交内容。

`git-audit.json` 记录引用与每条结论的摘要。读取时检查引用、祖先关系、Git 内 JSON 摘要和交付绑定；引用归档、丢失或被外部改变时分别显示，不能冒充已校验。已有的原生交付没有该记录时显示「旧交付未保存 Git 结论」，不伪造历史报告。修改本地 `report.json` 不会改写已保存的 Git 结论。

保存审计引用与索引采用先持久化事务再比较更新的顺序；中断后恢复同一条结论，保留原交付时间和候选，不重复调用模型或重新实施。索引变化或引用被外部替换时保留事务，不覆盖外部引用。

## 预览与执行维护

「业务交付 → 审计引用」支持查看、迁移旧审计分支、归档和恢复。先预览再执行，预览摘要绑定操作、任务、调用、检查点及实际引用；状态变化后必须重新预览。运行中可只读查看，修改需先暂停或停止；归档要求当前任务已经完成，待接收报告、合并和恢复事务继续保留。维护不运行模型，不改变接收结论、累计预算、业务 HEAD、用户索引或源码。

- 原生审计分支形式 `refs/heads/auto-monitor-audit/<标识>` 可迁到隐藏引用；工作副本正在使用该分支时保留。新任务直接使用隐藏引用。
- 归档先创建 Git bundle，验证引用头与完整 pack，在独立 bare 目录实际解包，再保存归档摘要，最后按预期 head 删除审计引用。中断后可完成同一操作。归档位于任务的 `git-audit-archives/<仓库>/<head>.bundle`，原工作副本和原始证据保留。
- 恢复验证文件摘要及 pack，只创建缺失或相同的引用，拒绝覆盖不同 head。各仓库分别返回实际结果和错误，不承诺跨仓库瞬时原子更新。
- 不删除业务分支、候选工作引用或 Git 对象，不执行自动 `gc --prune`；按时间/轮次清理、归档过期策略属于 R15。

## 导入的 Python 历史

导入旧任务后，同一入口可读取 Git 内保存的历史结论，验证原运行目录标识、轮次、角色、记录路径及引用归属，明确标为历史交付，不成为原生验收。历史 Reviewer 曾声明关闭但被 Watcher 拒绝的审计更新，会保留原文并显示未被接收。

旧引用 `refs/heads/auto-moniter/<标识>` 可迁到 `refs/auto-moniter/<标识>`，并可归档和恢复。仅维护有完整 done 结束报告的旧任务；源状态在导入后变化、监督/守护锁仍被占用、缺少锁、存在进程或发布恢复记录、旧分支被工作副本使用时保留。原项目必须与元数据和实际 Git 根目录一致。源目录已移除时依据已校验的导入快照处理，不生成新的验收。

维护偏好和归档摘要保存在导入目录 `audit-maintenance.json`，不改写旧源目录或导入的检查点、报告和预算。读取兼容隐藏和旧分支引用；迁移/归档后的剩余开发使用原生续接入口。旧 Python 监督器不自动改写为新框架，也不自动恢复运行。旧审计包可能包含原有代码历史，其大小取决于旧引用；新原生记录只包含结论。Python 兼容入口继续保留。

## 接口和 CLI

HTTP 与 Tauri IPC 共用下列任务操作：

| 操作 | 输入 | 返回 |
| --- | --- | --- |
| `business-progress` | `{}` | 派单状态、检查、交付编号和覆盖情况 |
| `git-record` | `{"delivery_id":"页面返回的编号"}` | 实际提交、差异、结论与校验状态 |
| `audit-history` | `{"operation":"list"}` | 只读引用列表 |
| `audit-history` | `{"operation":"cleanup"}` | 归档预览，含 `revision` |
| `audit-history` | `{"operation":"cleanup","apply":true,"revision":"预览摘要"}` | 实际处理仓库、时间及错误 |

`operation` 也支持 `migrate` 和 `restore`。`POST /api/tasks/:id/:action` 与 `task_operation` 使用相同操作名。无 GUI CLI 示例：

```sh
auto-monitor-cli tasks business-progress --data-dir /absolute/data --task task-1
auto-monitor-cli tasks git-record --data-dir /absolute/data --task task-1 --file selection.json
auto-monitor-cli tasks audit-history --data-dir /absolute/data --task task-1 --file preview.json
auto-monitor-cli history --data-dir /absolute/data --task task-1 --file preview.json
```

业务读取和审计预览在控制台持锁时可用；修改仍遵守原数据目录写锁，不能借只读入口执行。原 `history` 不带操作文件时继续返回既有任务详情。页面有各操作结果时间，Git 详情使用实际提交时间，旧记录不编造验收时间。
