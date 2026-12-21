# 严格流水线修复与清理回执

> 历史命令涉及的 `measure-frontend.mjs`、`measure-python.py`、`measure-rust.py`、`run-native.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

基线 `4f04b70`。本轮验收只看程序能否强制执行已批准的阶段、版本、仓库和接收逻辑，以及合法任务和恢复能否完成。四项原始问题和清理实现均经过独立 Reviewer 源码审核；最终源码摘要见 `candidate-files.json`，原始失败与最终通过日志保留。

## 修复结果

- FIX1：源码只允许在受保护声明之后的固定连续文件头块加入契约注释，其他字节及插入偏移进入摘要。字符串和普通注释不能被行首过滤；拒绝 C/C++ 续行、PHP 结束标签、注释终止符及换行注入。无扩展文件解析实际 shebang 命令，参数中的语言名称不能改变注释识别。
- FIX2：计划最后一项必须为只读 `verification`，前面的模块验证不能代替后续实施后的最终验证。原先 Python 能返回 done 的反例现于 Worker 启动前拒绝。
- FIX3：实施接收记录独立绑定任务、版本、仓库、候选和 Reviewer；规划、执行及 review/publish 恢复边界均重新核对，旧 accepted 数量不能替代本轮实施。旧契约基线不自动重采，已审核旧契约保持兼容。
- FIX4：原生各仓库分别完成四阶段，全局准备屏障控制实施启动、提交及接收；跨仓库产物在其登记根目录核对。两仓真实任务在准备后暂停，保留调用次数恢复，8份准备批准、2份实施接收和最终只读验收全部完成；最终两个源分支分别实际编译并调用 `value()`，断言均为99。
- CLEAN1：删除两段编译器确认未使用的策略函数及未启用能力宣告，移除静态检查确认无使用方的 Python 导入和局部赋值；保留 UTF8 校验、有效检查选择、历史状态读取及兼容入口。解释器及样式来自共享合同，不再依赖配置数组位置。协议名、版本及语言语法规则保留为确定性程序规则。
- FRONT-CLEAN1：全仓范围补查前端，删除五个文件中六处未使用的命名导入或局部变量；保留各模块初始化、兼容控制台和资源页现有计算。四阶段独立审核原始通知保存在 `frontend-stage-review-messages.json`。

## 实际验证

Python 最终覆盖采集运行53项，通过、无跳过；增改可执行行命中131/131。另有134项原有路由/命令检查/合并回归通过，其中15项与覆盖采集重合，共172个不同测试。原有通用路由测试保留其阶段接口模拟边界；本轮新增阶段、源码和恢复验收启用真实门禁，未以该模拟替代阶段证明。

原生五组共162项通过：核心114、开发阶段32、设计2、协议10、检查点4。3个 ignored 项为父测试单独启动的辅助角色入口，不是业务跳过。增改可执行行538/538。原生测试与CLI从独立候选目录构建，该目录排除两处预存 Rust 修改；已核对生产源码摘要与最终提交选择一致。

`pyflakes auto_monitor console tools` 退出0、无告警。核心、CLI、Web和Bootstrap四个原生crate的 Clippy 全目标检查退出0、无告警，未以忽略标记隐藏死代码。当前平台以外的有效实现及兼容入口没有作为死代码删除。

桌面 crate 的全目标 Clippy 也已通过、无告警。前端静态检查覆盖 `web`、`console/static` 和 `tools` 中96个 JavaScript 文件，未使用绑定及不可达语句告警均为0；既有 Node 测试124项通过，无跳过。新增 Node 验证直接加载五个修改模块及其真实依赖，只在资源页采样测试中适配 HTTP 和调度边界，62次采样核对 CPU/内存显示、任务资源合计、图表及60点历史限制。V8 原始覆盖记录与源码摘要证明本轮前端增改可执行行6/6命中（5行命名导入及1行内存计算）；删除行和契约注释不计入。这些结果不代表浏览器视觉验收。采集脚本的初次失败源于百分比和 KiB 显示断言不符合既有格式，修正断言后通过；原始失败日志保留，产品源码未为测试改动。

原生CLI构建并在宿主机直接运行；`native-cli-smoke.log` 保存 glibc 2.28、动态库解析及 --help 输出。本轮没有发布桌面发行包或启动用户的其他任务。

## 准备阶段与范围

`stages/` 保存设计、框架、伪代码和函数契约；`revision-2/` 是发现旧 review/publish 恢复入口也须核对实施记录后，显式增加F27并逐阶段重新审核的记录。`cleanup-stages/` 为用户追加清理任务的四阶段产物。新辅助函数先有真实占位，合同阶段只加注释，审核通过后才实施；没有用自报完成替代独立 Reviewer。

`preexisting.json` 绑定两处预存 Rust 文件，最终仍原样留在工作区，不纳入提交。`candidate-files.json` 绑定本轮26个源码、文档和测试文件，其中五个前端文件在原工作区验证，其余文件在所记录的独立候选目录验证。覆盖范围包含10个 Python 源码/构建工具文件、5个 Rust 生产文件和5个前端文件，只计相对基线新增/修改的可执行行，不含测试、JSON合同或文档；仅删除代码的文件增改行自然为0。没有缩小范围来取得通过。

Python采集按完整源码文件名筛选，避免标准库 asyncio.tasks 与 console/tasks.py 的短模块名缓存碰撞造成漏记。LLVM采集按记录的 source_root 映射实际编译目录，要求有效测量非零；两端记录逐行命中、源码及测试程序摘要。临时测试程序与profraw在现场，不提交二进制缓存。

## 重现

在源码目录使用 Python 3.11+（现场3.12）及当前Rust工具链：

```sh
python3.12 docs/evidence/development-sequence-fixes-2026-12-16/measure-python.py
RUSTFLAGS='-C instrument-coverage' CARGO_TARGET_DIR=/tmp/auto-monitor-codex-coverage/target python3.12 tools/cargo.py test -p auto-monitor-core --offline --lib --test development_sequence --test design_pipeline --test protocol_reports --test run_checkpoint --no-run --message-format=json > /tmp/development-fixes-build.jsonl
python3.12 docs/evidence/development-sequence-fixes-2026-12-16/run-native.py
python3.12 docs/evidence/development-sequence-fixes-2026-12-16/measure-rust.py
python3.12 -m pyflakes auto_monitor console tools
python3.12 tools/cargo.py clippy -p auto-monitor-core -p auto-monitor-cli -p auto-monitor-web -p auto-monitor-bootstrap --offline --all-targets
node --test tests/*.mjs
node --experimental-vm-modules docs/evidence/development-sequence-fixes-2026-12-16/measure-frontend.mjs
```

独立候选目录运行native采集时，向run-native.py另传原仓库绝对路径以读取基线历史。LLVM工具位置记录在脚本中，需与实际构建工具链匹配；这些路径只属于本次验证环境，不是应用运行配置。

2026-12-17恢复会话时逐项核对既有候选源码、Python/Rust覆盖采集输入、全部阶段产物及预存文件摘要，均与保存记录一致，因此复用已通过的回执，补齐前端取证和最终审核。全仓清理结论限定于实际静态扫描、引用核对及本次已确认的配置问题；协议常量、语法规则、仍在使用的接口和平台实现保留。
