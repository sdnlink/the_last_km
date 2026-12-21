# T-8 接收批准的持久化与幂等修复

> 历史命令涉及的 `collect_coverage.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

T-8的候选检查已通过。000108 Reviewer重复关闭已resolved问题时，原控制器先保存阶段批准再校验关闭，导致报告拒收但留下批准；000109只修改摘要和关闭记录，又被含完整review正文的全行比较误判为另一产物。000110改为wait仍带非空after_accept，耗尽格式修正次数。原报告及失败仍保留。

本轮先完成问题关闭及协议校验，再保存阶段批准。准备批准幂等时比较除review正文外的全部原字段，并要求原批准action=accept、候选相同；既有批准保持原样，后续有效报告沿原审查记录保存。不同候选、产物摘要、任务、阶段、仓库或版本不能借用旧批准。共享角色合同明确非accept报告省略after_accept或设null，不放宽协议解析。

四阶段记录在本目录，审查由本会话完成，不冒充独立模型Reviewer。新增回归实际跑完整原生阶段链：首份无效关闭报告不留下scaffold批准，修正后的报告可接收并最终正常发布；另核对报告措辞变化可复用批准、候选或产物变化仍拒绝。

真实现场沿已有retry-report入口保存原000109报告，保留000108–000110及历史批准、失败、候选和预算；没有第二次重规划、没有重新派发T-8 Worker，也没有手动编辑真实检查点或Git引用。最终T-8已接收，后续T-9开始执行，具体状态和调用数见receipt.json。准备骨架仍留任务分支，不能宣称App已通过或已合入main。

覆盖只统计本轮两个Rust生产文件增改LLVM DA行，不是分支覆盖或全项目覆盖。最终原生程序在宿主glibc2.28和私有图形运行库中实际打开窗口并执行命令，依赖解析未发现缺库或libpython；没有Docker、替换宿主glibc或自动重启用户窗口。不是旧版全量迁移验收。

原始日志见logs/；早期检查中旧断言匹配旧错误文案，已修正断言以匹配新增的任务/候选定位；覆盖采集首次读到并行构建写入同一日志的混合JSON，已在所有构建结束后单独生成最终构建日志并重新采集。最终回执仅引用本次实际成功结果，没有将原失败改写为成功。

```sh
cargo test -p auto-monitor-core --test development_sequence --offline
cargo clippy -p auto-monitor-core -p auto-monitor-cli -p auto-monitor-web --all-targets --offline -- -D warnings
RUSTFLAGS='-C instrument-coverage' CARGO_TARGET_DIR=/tmp/t3-plan-repair-evidence/target \
  cargo test -p auto-monitor-core --lib --test development_sequence --test agent_workflow --no-run --message-format=json --offline \
  > /tmp/t8-acceptance-evidence/coverage-build-final.jsonl
python3 docs/evidence/t8-acceptance-2026-12-18/collect_coverage.py
```

源码、测试对象、原生程序、真实角色报告及修正审计摘要见receipt.json。临时profile与完整构建日志保存在/tmp/t8-acceptance-evidence/；此目录内保存持久化日志副本、覆盖回执和原生截图。
