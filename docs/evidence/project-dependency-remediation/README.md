# 清除本仓库依赖扫描的发布阻断

- 在 Core 清单中更新 `rusqlite`、`zip` 和 `serde_json`，保留 SQLite 的 `bundled`、`limits` 和 ZIP 的 deflate 特性。使用 Cargo 定向更新锁文件。首次构建发现 ZIP 9 的文件名读取新增错误返回，附件解析沿既有路径返回该错误。
- 同一个 RustSec 公告库版本复扫。阻断公告从 12 条减为 0 条，cargo-audit 退出码为 0。`chrono` 仍有一条非阻断维护状态警告。更新前的锁文件摘要和报告继续保留。
- 将工作区实际变更复制到临时 Git 仓库扫描，Gitleaks 没有发现密钥。回执记录本次扫描的候选提交。原仓库未提交这些变更。
- 3 项 Office 附件测试和 3 项配置导入测试通过，包括 SQLite 只读导入。新增的 1 条生产可执行行由 LLVM 实测命中 4 次。原生 CLI 的命令持久化自检、Core、CLI 和 Web 全目标 Clippy 均通过。
- 在临时 Git 仓库配置第 2 版策略，将当前 `Cargo.lock` 交给真实扫描器。首轮开发候选触发 Gitleaks，修正后五个候选合入阶段均通过五类检查。原生 `watch` 确认 29 次角色调用后自动结束，最终提交包含与本仓库一致的锁文件。该验收使用确定性角色测试程序，本仓库启用第 2 版策略后的实际交付和独立源码审查仍待补证。
- 原生大回归记录 592 项通过、1 项失败、38 项跳过。该失败涉及默认 Referee 的角色更新，后续修复及定向复测见 [Referee 继承回执](../referee-role-inheritance/README.md)。

[结构化验收回执](receipt.json)
