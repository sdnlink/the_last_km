# 验收与证据

验收命令是可选输入。可先扫描项目已有检查，或由 Reviewer 在派单中给出可观察的行为要求。选定的命令通过 approved_check_commands 交给 Worker，Watcher 不执行这些命令，也不因没有手填命令而阻断恢复。

Worker 负责准备依赖、构建、测试、性能测量和浏览器交互。验证派单的源码只读，execution_root 可保存脚本、临时数据库、构建目录和浏览器配置。优先复用已有执行工具及有效证据。

每项 execution_results 保存 check_id、实际 command、status、exit_code、stdout、stderr 和 artifacts。未执行、受阻及失败的结果按实际情况报告。产物必须来自登记的 Worker 执行目录；控制台拒绝任意路径和符号链接逃逸。

Reviewer 核对候选、输入、真实输出和预期行为。源码查看不能代替浏览器操作；小规模采样不能证明未测规模；某个专项通过不能代表整份需求交付。需要修复、准备环境或补证时，在 requests 中写出入口、操作和应观察的结果，由 Watcher 转交 Worker。

只有不可替代的外部前提才返回 wait，并说明 wait_condition。普通本机测试或浏览器工作无需先人工登记执行器。历史现场资料继续作为证据读取，旧回执提交及自动补验任务接口已移除。

完整阶段、字段与恢复规则见 [协议流水线](docs/protocol-pipeline.md)。
