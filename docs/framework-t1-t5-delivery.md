# T1–T5 与追加要求的交付对照

范围是通用框架改造任务 `3dccb7d330d6499b88076ec77bf4db57` 及之后的修复、界面技能、缓存清理和人工接管要求。Rust/Tauri 产品迁移由另一个排队任务负责，不计作本次框架交付。

| 编号 | 实现与交付行为 | 验证入口 |
| --- | --- | --- |
| T1：闭环派单及增量计划 | `protocol_pipeline` 保留已接受成果和未受影响编号；Reviewer 负责行为拆分及实质重叠判断。`protocol_plans` 比较实际目标、源码和测试范围，不把草案与正式计划的同一编号当重复派单。Worker 可带证据申请 `replan`，无权自行扩权。 | `tests/test_protocol_plan_repair.py`、`tests/test_approved_history.py`、`tests/test_protocol_pipeline.py` |
| T2：证据复用 | 经真实协议接收原始结果，保存候选、轮次、指纹、原始产物哈希及有效期；按批准输入范围选择未受影响检查。相关源码、配置、工具链或环境变化后失效；新命令失败、损坏或过期结果不能回退为旧通过。修改前输入和提交后候选有明确区分，重启保留回执。 | `tests/test_candidate_checks.py`、`tests/test_protocol_end_to_end_delivery.py` |
| T3：停滞仲裁与恢复 | `review_limits` 配置并持久保存阈值；Reviewer 用稳定 `issue_key` 和 `progress` 指明真实代码修复、有效新证据或无进展。换措辞、无关代码和格式修正不算实质进展。Watcher 仅累计结构化结论；裁判不能在无进展时反复选择相同恢复路径。只读合并阶段需改源码时退回有权限的实现派单。 | `tests/test_review_guard.py`、`tests/test_execution_resume.py`、`tests/test_main_merge.py` |
| T4：构建环境及清理 | 同项目、平台、工具链及必要配置共享增量目录；工具版本在指定项目和环境探测。宿主与容器隔离，镜像变化不清空无关宿主缓存。旧绑定首次使用后记录环境，变化时转隔离目录。容量与闲置清理保护源码、Git、检查点和证据；MB 配额保留 20 GiB 上限。 | `tests/test_worker_cache.py`（含真实 Cargo 构建）、`tests/test_runtime_cleanup.py`、`tests/test_run_storage.py` |
| T5：业务进度、集成交付和接入 | 复用控制台进度页，关联候选、业务提交、验收时间和检查；登记检查缺失或失败时不显示“已可用”。完整流程检查覆盖实际命令、证据复用、预算中断、停止指令、显式恢复、精确候选合并和最终进度。 | `tests/test_business_progress.py`、`tests/test_protocol_end_to_end_delivery.py`、真实 Chrome 进度页记录 |

## 追加要求

- **Watcher 不承担业务判断**：需求、权限范围和验收结论由角色决定；程序只校验格式、编号、候选及原始产物绑定，保存状态和调度。
- **报告错误不重做业务操作**：定向修正保留角色日志、候选及已完成产物；源码修复不会继续派给只读验证角色。
- **界面兼顾 UX、DX、AX**：使用 `interface-clarity` 技能，复用页面、组件与接口；保留键盘、可访问名称和稳定数据标识，去掉进度页冗余引导。
- **自动任务停止**：人工接管不撤销原停止指令、不补造自动 Reviewer 接收记录。旧任务中未完成的历史状态不等同于人工提交尚未实现。
- **清理 `.auto-monitor` 缓存**：执行现有证据保护清理器，检查所有登记及归档任务；无可删除缓存时记录零字节，不把交付二进制和历史证据冒充缓存删除。
- **提交到原分支**：人工改动提交到框架 `main`；任务自动发布仍通过实际检查与 Reviewer 接收后更新创建时记录的原分支，支持 `main` 和 `master`。
- **多平台任务保持排队**：`4f48a1aef86d4518b4e7f2308ae67fda` 不自动启动，不伪造跨项目依赖串联。

## 复现与证据边界

```sh
.venv/bin/python -m unittest tests.test_protocol_plan_repair tests.test_approved_history tests.test_candidate_checks tests.test_review_guard tests.test_worker_cache tests.test_runtime_cleanup tests.test_run_storage tests.test_business_progress tests.test_protocol_end_to_end_delivery
node --test tests/*.mjs
```

端到端测试通过公开 `Supervisor.run()` 运行实际本地进程和 Git 事务，角色回复使用受控测试输入；不会把它描述成远端模型可用性或实际产品需求的验收。真实 Chrome 记录验证现有控制台的任务 API、进度页、检查展开、刷新和窄屏。原始记录保存在控制台 `operator-evidence`，不将浏览器配置或编译缓存提交到代码。

当前配置见 [证据复用](protocol-pipeline.md#python-兼容入口的证据复用)和[审查仲裁](protocol-pipeline.md#python-兼容入口的审查仲裁配置)。历史交接稿可通过 `git show ff5fd99:docs/multi-platform-migration-onboarding.md` 查阅。
