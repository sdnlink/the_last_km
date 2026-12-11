---
name: paseo-watch
description: Inspect Auto Monitor tasks during a scheduled check or heartbeat, verify real delivery, and diagnose stalled checks, reviews, and recovery.
---

# 巡检 Auto Monitor

按本次调用的授权范围应用。只读定时巡检报告诊断和可执行的下一步；用户已授权修复或恢复时，继续完成对应操作并核对实际结果。

优先执行本次调用提供的原生只读命令：已安装程序的 `watch --data-dir <绝对路径> --iterations 1`，限定任务时附加 `--task <编号>`。不打开图形窗口，不要求 Python 或源码目录。程序入口或数据目录失效时直接报告，不改用其他工作区。只有明确使用 Python 旧控制台的调用，才在其源码目录执行 `auto-monitor watch --console-port <已配置端口>`；不把旧命令用于原生任务。

1. 读取任务清单，记录任务 ID、工作区、阶段、轮次、模块进度和累计预算。优先检查验收失败、心跳异常、恢复等待以及多轮没有可验证进展的任务。
2. 原生任务按需核对 `native-runs/<id>/workflow.json`、版本检查点、交付清单和原始报告；旧控制台可读取 `/api/tasks/<id>` 及其 `state.json`、`events.jsonl`。记录最近业务提交、当前候选、AUD 和通过或失败的实际检查。通过 Git 验证提交已进目标分支，通过回执验证检查属于同一候选。一次定向测试通过、Worker 自述完成和 Reviewer 的局部认可都不足以证明最终交付。
3. 对比前次巡检。同一候选和同一失败反复出现时，定位具体检查、版本变化或派工条件。确认是 Auto Monitor 的可复现缺陷后，在原授权范围内修复。先核对工作区锁及暂停、停止、删除记录。别的项目由其自己的任务继续执行，巡视只读。
4. 在本次回复中记录重要变化和证据，简短报告新交付、风险或确切阻塞；只有本次明确授权写入记录时，才追加到现有本地巡检记录。已删除任务保留为历史状态，日志缺失如实记录。定时巡检由当前配置的原生 Web/桌面进程触发；本次只读检查结束后不自行启动后台服务。

保持单写入和累计预算。当前统一使用 protocol：Worker 执行全部测试和取证，Reviewer 判断验收，Watcher 仅校验协议并维持流转；检查 Worker 原始产物和 Reviewer 接收记录。历史固定检查回执仅作为证据读取。只读巡检不触发发布；仅在本次另有明确修复授权时，才沿原有本地发布事务继续。保留 Git 历史，不推送远程，不通过重派任务绕过停止或预算。
