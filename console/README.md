# 开发控制台

从仓库执行 `./start.sh` 启动原生 Web。首次可用 `cargo build -p auto-monitor-cli -p auto-monitor-web` 构建，使用 `./install.sh` 安装 Python 命令入口。自定义实例通过 `--data-dir` 与 `--port` 指定。控制台默认监听本机，运行数据与源码分开保存。已有 Python 控制台可用 `./start.sh --legacy` 启动，并继续使用 `./restart.sh` 重启。

创建任务时指定项目目录、原始需求、Worker、独立 Reviewer、可选 Referee 及预算。验收命令可以扫描或留空，后续由 Reviewer 规划。所有任务统一使用 protocol。

任务详情展示概览、需求队列、交互结论、Git 记录、需求与验收及原始日志。角色报告、执行结果和交互均保留时间。Worker 的执行结果与 Reviewer 的接收结论分别显示。

追加指令会使旧输入版本的待发布审核失效；排队需求在当前需求验收后领取。暂停、停止和恢复沿原运行保存状态及累计预算。

恢复调度定期检查模型传输、会话清理、依赖交付、运行空间及已批准预算等条件；它不代跑检查或填写现场回执。旧执行器登记、补审授权及人工回执门禁已移除。历史证据仍可读取。

Python 兼容控制台的 HTTP 写操作需要 CSRF 令牌。原生 Web 的接口和数据目录见 [控制台迁移](../docs/multi-platform-migration.md)。

Agent 安装、认证和模型设置见 [配置说明](AGENT_SETUP.md)。流水线见 [协议说明](../docs/protocol-pipeline.md)。
