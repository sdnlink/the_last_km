# S1–S6 消息流水线首批验证

本批实现原生 CLI 消息投递、封闭路由、独立派单的等待与恢复，以及追加式日志重放。需求拆解、详设、测试设计、客观检查和 Git 等阶段在测试中注入受控角色或工具回执。实际模型调用、工具执行、仓库文档与 Git 操作、原有任务入口和控制台仍待接入。原有任务使用其已有检查点。消息入口以追加日志为状态来源，每次投递和读取均重放当前日志。

四份准备记录包含设计、框架签名、伪代码和源码契约。本会话核对准备产物。六项回归执行真实原生 CLI，覆盖 G1/G2、独立派单继续流动、按 T 返工、人工确认、需求变更、仲裁恢复、重复提交并发、原文拒收及损坏日志。既有 CLI、开发阶段、协议、检查点和路由回归共七十项通过。

LLVM 行覆盖以新 CLI 可执行文件及本次真实命令回归的 profile 测量，覆盖本次增改 Rust 生产可执行行，排除测试和既有行。详细分母和源码校验值见 [覆盖回执](coverage.json)。

```sh
cargo test --offline --locked -p auto-monitor-cli --test conveyor --test run_command --test native_tasks
cargo test --offline --locked -p auto-monitor-core --test protocol_reports --test role_routing --test run_checkpoint --test development_sequence
cargo clippy --offline --locked -p auto-monitor-cli -p auto-monitor-core --all-targets -- -D warnings
```
