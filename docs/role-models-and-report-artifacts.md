# 角色模型目录、报告产物路径及任务分支交付

## 角色目录

角色页提供可见的模型选择与“刷新模型与推理强度”，使用当前保存的凭据。保存全局执行器设置、重新打开角色页或返回窗口时重新读取。读取晚到或已销毁表单的结果不覆盖当前表单，刷新不覆盖已输入的模型、路径和推理强度。明确的模型能力按允许枚举过滤；未提供能力时显示未验证，不能把固定档位当作网关支持证明。

本次现场网关的 `/models` 仅提供 ID、名称等字段，没有推理强度能力。新界面会如实提示；它不能凭空得出目标网关支持的档位。任务模型留空时显示当前执行器默认型号，能力匹配也使用该默认型号。

## 执行报告路径

需求的 `evidence_paths` 是仓库相对路径，执行报告 `execution_results[].artifacts` 是实际文件绝对路径。两者不能直接原样复制。角色提示已明确区分，并要求报告中的日志和本轮证据使用 `execution_root`。

接收现有报告时，逐项检查相对产物在当前工作副本与当前执行目录中是否可唯一定位到普通文件。仅转换唯一、实际存在、解析后仍在相应根目录内的路径；不存在、跨目录、含父级跳转、路径歧义或越界符号链接仍拒绝，错误含具体路径。任一失败不会部分改写报告。转换留在检查点 `/evidence/path-resolution/<call>`，原始角色报告不改写；后续哈希、候选、检查结果和独立审核均保持原验证路径。不会为修正文件名重跑已完成的 Worker。

现场 task-3 的 T-1 曾把 `docs/design.md` 填入 artifacts。读取现场时它已由原任务的报告修正流程接收，T-1 的候选 `0504950172585201f467c52001023b078d678e85` 具有已接收记录，后续 T-2 继续运行；本次没有停止已推进的任务、手改现场报告或重放已完成的实施。

## 为什么原仓库没有出现改动

现场任务关闭了 `auto_merge`。提交存在于 `/home/skn/.local/share/auto-monitor/native/native-runs/task-3/checkout` 的任务分支 `auto-monitor/cac2fbdc00d7449d-task-3`，原目录 `/home/skn/code/trival_world` 的 `master` 仍保持原提交。T-1 的设计文档是任务工作副本中的 `docs/design.md`，不能用原分支未出现文件推断提交丢失。

交付卡片显示任务分支、原分支及自动合回开关，未合入时明确写为“已提交到任务分支，未合回原分支”。“已可用”以已接收且证据完整的交付与当前派单必验检查的最终结果计算；保留的辅助准备失败仍完整显示，但不会压掉已经通过的必验项。任一必验项的最新记录失败仍显示“待补验”。未配置必验项的旧记录保持对最终检查全通过的要求。

本次没有更改现场的自动合回开关，没有移动原仓库分支或复制文件到原目录。需要合回时应由用户使用交付/合并操作明确选择。

## 验证与交付

现场最终只读核对：task-3 已到 `done`，T-1/T-2 均已接收，错误为空；设计文件仍在任务工作副本，原目录没有文件，自动合回保持关闭。详见[现场状态](evidence/role-models-and-report-artifacts/live-task-state.json)。原始路径错误已由原任务自身修正推进，不把新程序构建成功当作替代现场完成的证据。

Rust 定向检查覆盖产物路径唯一解析、父级跳转/缺失/歧义/越界符号链接拒绝、严格捕获错误、模型能力元数据过滤、原生目录分页、Key 更换/Paseo 隔离，以及真实 Worker→Reviewer 流程和辅助失败不压低交付状态。本次增改生产行 LLVM 实测 **86/86**，排除测试代码，[逐文件覆盖](evidence/role-models-and-report-artifacts/rust-coverage.json)。[完整流程路径回归](evidence/role-models-and-report-artifacts/workflow-paths.log)、[交付状态回归](evidence/role-models-and-report-artifacts/business-status.log)均通过。

真实 Chrome 在 1100px/390px 验证模型选择、按模型能力筛选、未知能力标注、全局换 Key 刷新已打开的角色页、保存强度、保留正在编辑的模型；同时验证开启/关闭自动合回时的交付卡片、历史失败保留、原分支未修改和宽度不溢出。[综合浏览器回归 9 项](evidence/role-models-and-report-artifacts/browser-regression.log)、[最终角色与交付定向 4 项](evidence/role-models-and-report-artifacts/browser-delivery.log)通过，四个前端模块增改源码行 V8 实测 **34/34**，保留部分行的未执行分支，不宣称分支全覆盖，[前端覆盖](evidence/role-models-and-report-artifacts/js-coverage.json)。

Linux 真实 Tauri WebView [22 项操作通过](evidence/role-models-and-report-artifacts/native.json)，包括新建角色的 API 模型目录、推理强度能力和手动刷新。Core/Web Clippy `-D warnings`、共享资源检查、JS 语法与 `git diff --check` 通过。最终普通原生桌面构建已生成，无 Docker、无宿主 glibc 替换；宿主 glibc 2.28，运行库保持应用私有，Windows/macOS 窗口未在本次验收。

[源码与原生制品摘要](evidence/role-models-and-report-artifacts/receipt.json)。重启[新版桌面程序](../dist/native/linux-x86_64/auto-monitor-desktop)后使用新界面；未自动提交或推送本次代码。
