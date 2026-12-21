# 强制开发阶段验证回执

> 历史命令涉及的 `measure-python.py`、`measure-rust.py`、`run-native.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

本轮落实所有代码任务的 `design_document → scaffold → pseudocode → function_contracts → implementation → verification`，复用原有 Worker、控制器检查和 Reviewer 链路。现行要求见 [开发顺序](../../mandatory-development-sequence.md)。本轮验证所用的原始伪代码可通过 `git show 4f04b70:docs/development-sequence-pseudocode.md` 复核。每份准备派单单独审核后才能进入下一阶段。程序校验顺序、版本、产物摘要、函数清单、源码签名和注释；Reviewer 仍负责设计、骨架、伪代码和业务语义。这里的运行测试使用模拟角色子进程，不冒充真实模型的内容评审。

最终结果：Python 阶段专项 21 项与扩展回归 134 项通过，共 155 个不同测试；Python 覆盖采集运行 36 项，其中 15 项与扩展回归重合。原生五组共 151 项通过，另有 3 个由父测试启动的辅助角色入口。Python 本轮增改可执行行命中 257/257，Rust 命中 639/639。构建、Clippy 和技能格式校验退出成功；Clippy 保留下面说明的两个既有警告。

## 候选与提交范围

基线为 `992f225`。`candidate-files.json` 记录最终提交所选源码、文档、技能和测试的 SHA-256；`python-inputs.json` 和 `rust-inputs.json` 分别绑定覆盖采集的生产源码及原生测试程序。最终 Rust 采集在 `/tmp/development-sequence-clean-checkout` 进行，包含准备提交的完整文件，不包含另外两处尚未提交的 Rust 改动。

`planning.rs` 只提交本轮的 `development_stage`、`development_artifact` 字段及校验，预存的 `integration_check_ids`、`after_accept` 修改留在原工作区；`protocol.rs` 的预存修改不提交。`preexisting-changes.json` 保存现场摘要。

基线 `workflow_contract.rs` 已引用未跟踪的 `pipeline_policy.rs`。本轮将这个既有模块原样纳入版本控制，使提交可以独立构建，没有启用其未接线的配置批准和接收后重规划功能。它属于接续前已有源码，未计入本轮增改行覆盖；Clippy 的两个既有未使用函数警告来自此文件。没有把这些未启用功能作为本轮完成项。

## 实际验证

- Python 的 `test_development_sequence` 使用真实阶段门禁和模拟角色子进程，验证逐阶段接收、跳阶段拒绝、摘要与版本、函数清单、源码及注释、可写返工、累计返工上限、预算与恢复、原分支合并及文档任务兼容。
- 原生 `development_sequence` 在真实临时 Git 仓库执行相同闭环，并验证冻结新功能的基线失败、业务检查延后到实现、旧任务显式恢复重规划和独立覆盖审核拒绝。
- 文档阶段越界修改后仅修正 JSON 的问题，先在 Python 真实流水线复现，原始失败保存在 `rework-baseline.initial.log`；修复后同一派单返工一直对照首次源码基线，两端均有回归。
- 较广 Python 回归保留原有的路由、权限、独立命令回执、预算、等待、检查重用和合并断言。这个测试层显式模拟新增的阶段校验接口，以独立验证原有控制器行为；完整阶段门禁由上述新增集成测试覆盖，没有给生产代码增加跳过开关。首轮缺少需求版本的手工测试状态在 `python-regression.log` 留有原始错误，补齐测试准备后的记录见 `python-regression-repair.log` 和 `python-regression.final.log`。
- 原生 `auto_monitor_core`、`design_pipeline`、`protocol_reports` 和 `run_checkpoint` 补充原有协议、非代码任务及持久化回归。日志中 ignored 项是由父测试单独启动的角色辅助入口，不是跳过业务验收。
- `clean-checkout-build.log` 是独立候选目录的核心和 CLI 构建检查；`native-cli-build.log` 是本机 CLI 构建；`native-cli-smoke.log` 记录宿主机 glibc 2.28、全部动态库解析及真实 `--help` 输出。本轮没有构建或发布桌面发行包，不以 CLI 冒烟代替桌面或全业务迁移验收。
- `clippy.log`、`skills-validation.log` 保留静态检查及三个修改技能的格式验证。

覆盖率只计算本轮四个 Python 和十个 Rust 生产文件相对基线的增改可执行行，排除测试、文档、共享 JSON 合同和接续前已有的修改。逐行范围、命中和缺口见 `python-coverage.json`、`rust-coverage.json`，对应差异见 `python-source.patch`、`rust-source.patch`。数值以实际 JSON 为准。旧失败日志保留，不作为通过证据。

## 重现命令

在含基线历史的当前源码目录执行；Python 工具须为 3.11+，现场使用 Python 3.12。原生运行程序本身不依赖 Python。

```sh
python3.12 docs/evidence/development-sequence-2026-12-16/measure-python.py
python3.12 -m unittest tests.test_protocol_pipeline tests.test_pipeline_protocol_contract tests.test_role_handoff tests.test_candidate_checks tests.test_main_merge tests.test_protocol_plan_repair tests.test_protocol_end_to_end_delivery
RUSTFLAGS='-C instrument-coverage' CARGO_TARGET_DIR=/tmp/auto-monitor-codex-coverage/target python3.12 tools/cargo.py test -p auto-monitor-core --offline --lib --test development_sequence --test design_pipeline --test protocol_reports --test run_checkpoint --no-run --message-format=json > /tmp/development-sequence-coverage-build.jsonl
python3.12 docs/evidence/development-sequence-2026-12-16/run-native.py
python3.12 docs/evidence/development-sequence-2026-12-16/measure-rust.py
python3.12 tools/cargo.py clippy -p auto-monitor-core --offline --all-targets
python3.12 tools/cargo.py build -p auto-monitor-cli --offline
```

现场 LLVM 工具在 `measure-rust.py` 指明的目录，与构建工具链匹配；换机器时须准备匹配的 LLVM 工具并更新路径。最终独立目录采集向 `run-native.py` 额外传入原仓库绝对路径，仅用于读取基线历史。临时目录中的测试程序和原始 profraw 保留在现场；JSON 记录摘要，仓库不提交这些二进制和运行缓存。
