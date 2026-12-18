# 控制器恢复、需求与配置界面修复

## 范围与边界

- 新功能规划可用真实绿灯核对未改变的既有冻结成果；新增业务、Bug 复现仍须红灯。规格变更批准和最终验收门不豁免。
- `execution_configuration` 的命令与 collector 实际解析、校验和保存，不再只接受字段却忽略。保留配置历史；冻结命令、脚本和工具身份不得静默替换。阶段选择沿既有 `integration_check_ids`、`after_accept` 和 coverage 协议保存；最终 requirement 不缩小冻结检查。
- 已停止、绑定同候选及同输入且失败三次的 `spec_check` 可使用原重规划入口一次。原提案摘要、失败回执和预算保留；仅改摘要不能重开基线，同绑定不能反复申请。
- 需求页直接阅读业务要求、预期结果、冻结版本和来源；原文、检查、恢复要求不混成用户确认或 App 已通过。
- 角色卡显示应用 API 配置，并按角色保存 CLI/应用配置选择；CLI 不注入应用密钥、地址或默认模型。API 模式仍沿用既有 CLI 桥接，不是新增 HTTP 模型执行器。
- 资源配额移入运行与资源，缓存清理移入日志保留与清理，保留原表单、懒加载、忙碌状态和运行中禁用。旧资源菜单导航值自动迁移。
- 任务列表和运行中任务入口右键菜单整合任务管理及项目/工作副本目录；归档、删除沿原权限，删除有确认，失败能在原管理页面看到，报告修正不再依赖目录弹窗。方案确认入口接到真实方案子页。
- 项目及五个 Rust 包、Python 包元数据采用 Apache-2.0，保留版权归属及第三方许可；原生分发携带 LICENSE、NOTICE。

本轮只修改 Auto Monitor，不修改真实 task-3 的运行检查点、Git 引用、000054–000058、verification/integration 历史或累计预算；没有恢复该任务、重放 000058 或宣称 T-3 已接收、已进入 coverage，更没有宣称 iOS App 通过。跨输入版本的旧角色报告不能直接接收。持续跟踪与恢复、任务巡检未删除或改配置。

## 开发与审查

四阶段记录及用户追加范围在当前目录。阶段审查由本会话执行，明确不是独立模型 Reviewer，也不是原业务任务的接收回执。没有生成 Git 提交或新分支。

源码及制品摘要见 `receipt.json`。`rust-coverage.json`、`js-coverage.json` 仅统计本次增改范围：Rust 使用实际 LLVM DA 行；JS 只复用与当前源码逐字相同的 V8 观察，取最内层范围的行命中。CSS、注释、测试和文档不充作生产可执行行，行覆盖不等于分支或 App 业务覆盖。浏览器在刷新前单独收集覆盖数据，避免只保留刷新后的页面计数。

## 验证与未通过项

- Rust 实际测试程序、命令、退出码及每文件行命中取自覆盖回执；包括旧文档绿灯/新增业务红灯、配置拒绝及持久化、失败保留、一次性恢复、最终门完整性、API/CLI 子进程参数和凭据隔离、接收后 coverage 续接。
- 浏览器新增四项在 1100/390 像素下通过：要求与来源、纯文本、刷新、资源与缓存迁移、目录读取/打开失败、键盘菜单、运行中归档/删除禁用、停止后归档、API/CLI 保存与重载。Git 目录的右键及方案确认完整流程另行通过。旧检查可复用未受影响范围，末次仅改动采集兼容和菜单错误可见性，不据此声称所有项目检查已通过。
- 平面目录设计交付的既有断言仍未通过：`web/tests/interface-design.spec.mjs` 核对 `delivery.written_to_directory` 时实际 true、期望 false。位置及原始输出保留在 `logs/existing-directory-delivery-failure.log`；本轮未修改 `agent_delivery.rs` 的目录发布字段或放宽该断言，应由目录发布/审计记录维护方核对口径。
- 原生程序在宿主 glibc 2.28 上，用应用私有 GTK/WebKit/loader 实际打开窗口、通过界面启动本地 printf 并核对 stdout；保存窗口截图、ELF 依赖解析和二进制摘要。没有 Docker、没有替换宿主 glibc，不依赖 Python/Conda 运行应用。该观察不等于旧版全部功能或 Apple 工具/设备验收。

原始日志、V8 数据、LLVM profile 及图像位于 `/tmp/auto-monitor-controller-evidence/`。持久化到本目录的日志是原始副本；早期失败不改成成功。初次笼统裁剪非托管 function 回归集合时，独立集成回归实际失败；修订后只对适用模块/准备阶段裁剪，普通 function 仍保留原项目回归，最终 requirement 仍完整，重新测试通过。早期浏览器测试准备错误（将空响应当 JSON）、刷新覆盖采集遗漏及繁忙环境中的超时保留为早期记录，不计为最终通过。

## 复现入口

```sh
cargo test -p auto-monitor-core --lib --test plan_coverage --test protocol_reports --test plan_validation --test provider_model_catalog
cargo test -p auto-monitor-core --test structured_workflow
cargo test -p auto-monitor-core --test agent_workflow codex_verification_starts_in_the_execution_directory_with_readonly_source
cargo build -p auto-monitor-web -p auto-monitor-cli
node --test --test-concurrency=1 web/tests/requirements-resources.spec.mjs web/tests/role-model-capabilities.spec.mjs
node --test --test-name-pattern='^interface design in a Git folder' web/tests/interface-design.spec.mjs
cargo clippy -p auto-monitor-core -p auto-monitor-web -p auto-monitor-cli --all-targets -- -D warnings
tools/build-desktop.sh
```

LLVM 行采集使用本机 LLVM 22.1.6-rust-1.97.1 和 `RUSTFLAGS='-C instrument-coverage'`；原始对象与 profile 路径见回执。原生入口为 `dist/native/linux-x86_64/auto-monitor-desktop`，当前已经打开的旧进程不会因本地构建而自动重启。
