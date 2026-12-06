# 原生日志保留和资源观察

概览和归档页面提供全局「日志保留与清理」。任务页面可以覆盖或恢复继承全局策略；创建窗口的「日志保留策略」默认继承全局。HTTP、Tauri 和原生 CLI 共用同一实现。修改日志策略不会修改模型输入、派单、候选或累计预算。

默认自动清理，保留最近 100 个角色轮次/执行尝试；单个模块 stdout/stderr 聚合文件上限为 16 MB。0 轮表示全部保留，0 MB 表示不裁剪聚合文件。运行中裁剪最多有 1 MB 加当前写入块的滞后，尝试结束后强制到目标。角色原始报告和正式执行证据单独保存。

已完成归档任务默认至少保留 7 天，且保留最近 5 个完成任务的日志。更旧归档只清理识别出的非必要日志，不移除任务记录、检查点或业务代码。失败/未完成归档保持现场。审计 bundle 至少保留 90 天和最近 10 份；只有结论已完整恢复到现存 Git 引用、且不再是索引必要副本的冗余归档可以删除。

每个角色正常结束和任务执行结束时应用自动策略；常驻控制台每分钟观察归档。清理异常记录原因并保留现场，不触发重新规划或阻断角色结果接收。自动清理关闭时仍可手动预览和执行。

预览绑定策略、任务记录、工作流版本及文件元数据。执行重新计算，旧页面不能沿过期预览删除。活动任务的手动清理不选择任何文件；角色结束后的内部清理仅处理旧轮次。只识别标准角色文件、模块聚合日志和已登记审计 bundle，保护以下内容：

- 当前轮次、待接收候选、无效报告、需求输入与修正审计所引用的文件。
- 检查点、接收结论、交付清单、合并/输入事务所引用的证据；证据轮次的 context/report/execution 版本绑定。
- 未知文件、源码工作副本、未恢复的必要 Git 归档。
- 符号链接、Windows 重解析点和嵌套挂载。

执行先写事务，再把原文件移到同目录暂存。未提交事务重启后还原原始字节；已提交事务完成备份回收，回收前再次核对引用。新出现的证据引用会恢复原件。清理回执保存时间、路径、原长度和摘要。聚合裁剪保存已丢弃前缀字节数，分页遇到前缀变化从零重读；下载按钮改为「下载保留日志」，HTTP 响应包含 `X-Auto-Monitor-Discarded-Bytes`。已清理日志返回明确原因和时间，不冒充完整日志。

扫描不跟随链接，有时间和数量上限；候选超过 10000 时要求按任务分批处理。大文件的哈希和尾部复制使用固定缓冲，清理期间仍需暂存空间。聚合上限只约束聚合文件，不是整个数据目录的硬磁盘配额。

## CLI

```sh
auto-monitor-cli retention-settings --data-dir /absolute/native-data
auto-monitor-cli tasks retention-settings --data-dir /absolute/native-data --task task-1
auto-monitor-cli retention-preview --data-dir /absolute/native-data --task task-1
# apply.json 含上一步返回的 revision；不接受客户端指定待删路径。
auto-monitor-cli retention-apply --data-dir /absolute/native-data --task task-1 --file apply.json
auto-monitor-cli resources --data-dir /absolute/native-data
```

`retention-settings` 写入用 `{"revision":"读取值","policy":{"keep_turns":100}}`；任务继承用 `{"revision":"读取值","inherit":true}`。只读查询和清理预览支持控制台持锁时使用，实际修改由独占会话执行。

## 资源观察

概览「资源使用」显示采样时间、系统 CPU、服务及其子进程 CPU/内存、磁盘可用空间、执行数据量和 PID 树。Linux 读取 `/proc` 与 statvfs；macOS 使用 Mach CPU、ps、sysctl、vm_stat 与 statvfs；Windows 使用本机 PowerShell/CIM 和 DriveInfo。系统命令有时限及输出上限，不依赖 Python。

服务启动时保存 PID 和启动标识，持锁 CLI 观察同一服务，不把巡检 CLI 冒充正在运行的桌面服务。CPU 使用两次采样，首次或新进程返回未采集；树内已采样部分独立计数。数据量复用 2 秒/20 万条目的有界扫描，统计不完整明确标记。指标缓存 2 秒，观察不改变任务执行。

进程树只覆盖服务直接管理的进程。外部 Paseo daemon 不自动计入，也不宣称这些统计对 daemon 施加硬限制。Linux 已实测；Windows/macOS 采集器交叉编译通过，实际指标与桌面流程由 GitHub Actions 验收，不能以交叉编译替代平台实测。
