# Auto Monitor 运维

当前仅保留 protocol 框架。角色和检查点说明见 [流水线](docs/protocol-pipeline.md)。

规划或独立覆盖要求修订时，已保存的 Reviewer 草案以 `plan_draft` 回传，并允许按原编号引用完整定义。草案与输入版本绑定，新增用户要求后不会沿用过期草案；草案本身不授予执行权限。Watcher 仅按已声明的 `depends_on` 稳定排序，保持派单内容及依赖原样，未知前置、重复编号和循环依赖仍交 Reviewer 修正。覆盖通过后才激活派单，避免因顺序格式或重复重写草案陷入规划循环。

重复审查自动仲裁默认启用：同一需求轮次、同一派单在代码审核或合并审核中未通过超过 10 次，下一步先调用独立 Referee 会话；同一候选连续 3 次收到完全相同的修订要求，提前触发。格式错误沿既有的三次格式修正策略处理，同时计入累计约束；规划与覆盖往返单独累计，成功派单后结束该轮规划计数；模型传输失败不计为审查失败。计数、最近 11 条反馈及原日志路径保存在 `protocol-pipeline.json`，候选变化、新补充要求、暂停或重启不清零。通过审核后结束相应计数，仲裁后保留累计次数并重新累计下一次仲裁间隔。

此约束不受普通可选 Referee 开关影响；沿用 Reviewer 后端和配置的 Referee 模型（留空则使用 Reviewer 模型），计入原模型调用和时间预算。Referee 只读分析原候选、报告和历史问题，返回具体责任角色、最小修复或补验操作及应返回证据；需要改派单权限时交规划 Reviewer，合并问题回到原合并阶段。Watcher 仅计数和路由，不接收未通过成果、不削弱标准、不代写代码。控制台任务详情展示本次未通过次数、累计仲裁次数及仲裁结果；若网关或预算受阻，仍沿原检查点保存恢复。

## 角色推理强度

新建任务、临时调整角色及恢复执行均可分别设置 Worker、Reviewer、Referee 的推理强度。目前仅原生 Codex 支持单独覆盖，提供 `low`、`medium`、`high`、`xhigh` 和“沿用执行器配置”；模型及网关须支持所选档位。更高档位通常增加耗时及 token。切换到其他执行器时清除其显式强度，避免把 Codex 参数发给不兼容后端。三个角色独立保存，Referee 自动仲裁也使用其自身配置。

CLI 对应 `--reasoning-effort`、`--reviewer-reasoning-effort`、`--referee-reasoning-effort`。例如 `--reasoning-effort=medium --reviewer-reasoning-effort=high --referee-reasoning-effort=high`。选择值以受限枚举生成 Codex 的 `-c model_reasoning_effort="..."` 参数，不允许覆盖只读权限或其他任意配置。任务状态 `reasoning_efforts` 与调用记录保留角色强度，迁移时一起保留。

恢复窗口的“沿用当前任务设置”不修改已保存值；“沿用执行器配置”显式清除该角色的任务覆盖。CLI 恢复时省略参数同样继承检查点，`--reviewer-reasoning-effort=` 等空值则清除覆盖。未保存过强度的旧任务继续使用执行器配置；本功能不修改用户级 Codex 配置文件，也不自动为运行任务切换强度。

## 图片与文档需求

新建任务、补充要求 / 调整方向、追加排队需求共用附件上传。每次最多 8 个文件，单个不超过 10 MiB，支持 PNG、JPEG、WebP、GIF、PDF、DOCX、PPTX、XLSX、TXT、Markdown、CSV、JSON、YAML、LOG 和 RST。可以只上传附件。Office 提取段落、表格或单元格文字，嵌入的图片需单独上传；旧版 DOC、PPT、XLS 需先另存为支持的格式。提取文字最多 512 KiB，超限时要求拆分，不静默截断。页面展示文字预览，原文完整保存。

PDF 使用 Poppler 的 `pdftotext`；扫描 PDF 还需要 `pdfinfo` 和 `pdftoppm`，Linux 可安装 `poppler-utils`。扫描 PDF 一次最多 8 页，转换成图片交 AI 识别。图片及扫描件的需求理解发生在实际规划调用中，沿用任务选择的模型和累计预算；原生 Codex 通过 `--image` 接收图片，其他执行器使用其文件读取能力。模型不支持图像或文件不可读时，角色须明确报告文件和原因，不能忽略附件。

附件绑定到当前需求记录，排队文件在该需求领取后才交给角色。原文件和提取文字保存在运行目录 `requirement-files`，不进入源码或业务提交，完成后的工作副本清理会保留它们。未提交的上传草稿保存 24 小时，下次上传时清理；刷新页面仍能恢复未过期的附件草稿。已提交附件保留到任务记录删除，并可从需求或补充记录下载。

## 安装与启动

```sh
cargo build -p auto-monitor-cli -p auto-monitor-web
./install.sh
./start.sh
.venv/bin/python -m auto_monitor doctor --cwd /absolute/project
.venv/bin/python -m auto_monitor selftest
```

安装会创建或复用 .venv。自检使用真实本地子进程模拟 Worker 和 Reviewer，不调用付费模型；它覆盖规划、实际检查、拒绝、反馈转交及最终接收。CLI 身份认证、模型可用性及隔离挂载仍需在实际部署核对。

`./restart.sh --data-dir /absolute/console-data` 用于已有 Python 控制台。原生 Web 自动接管中断任务的启动及升级见 [原生服务恢复](docs/native-evolution.md#已验收程序的自动重启与源码回退)。

## 恢复与运行控制

恢复原任务使用 --resume 和原 --run-dir。有独立 Reviewer 的历史审核任务迁入当前协议；已完成任务保持可读。不要新建任务来替代原候选，或清零已消耗预算。

控制台定期核对模型传输重试、会话清理、项目依赖、运行空间和已批准预算条件。Guardian 负责意外退出后的有限重启。暂停和停止指令保持优先。

新建窗口默认勾选“每项派单提交并验证通过后自动合并到 main”，并自动创建独立任务分支和工作副本。恢复窗口可启用或关闭；CLI 使用 `--auto-merge-main` / `--no-auto-merge-main`，须在 main 以外的任务分支运行，旧任务默认沿用原设置。每项源码提交先写入任务分支，再在隔离工作区准备与当前 `main` 合并后的精确提交，由 Worker 执行检查、Reviewer 独立接收，随后更新本地 `main`。`main` 不存在时验证后创建；不推送远程。验证失败转交 Worker，冲突转交规划 Reviewer 安排集成；`main` 变化会重新验证，人工未提交修改会保留。中断恢复复用已完成的验证和原提交，不重复合并或清零预算。合并快照及证据仍保存在项目 `.worker-execution` 中。部署和仅规划任务不启用源码自动合并。

只有 `.git` 的新空仓库可直接创建并行任务：创建器会在项目锁内生成一次空的初始化提交，再创建独立任务分支，无需预先配置 Git 提交身份，且不改写原暂存区。已有文件、暂存内容或其他 Git 引用但当前分支尚无提交时，先提示核对并提交开发基线，保留原文件和暂存内容；不自动提交这些草稿。当前处于分离 HEAD 时，先切换到本地业务分支再创建。

并行任务允许验收命令包含绝对路径，创建器保留原命令，不按项目路径的字符串包含关系阻断。Worker 根据 `project.source_cwd/source_root` 将源码参数和目录定位到本轮任务候选或执行副本，保留外部解释器和工具的路径，记录实际命令及路径对应关系；Reviewer 核对检查行为、断言及候选版本。命令中的原工作区路径不能成为使用原工作区测试结果验收候选的理由。

`project.repository_role=task_delivery` 明确表示交付仓库；`source_cwd/source_root` 是创建该工作副本前的交付仓库目录，业务需求指定的迁移参考源可以是另一个仓库。不要因此要求改绑工作区或在参考源创建任务分支；没有提供 `assignment_contracts` 不代表必须人工补合同。新增文件先按候选快照和 `publication_tree` 审核，接收后由程序提交；未进入真实索引本身不是缺陷。Worker 可在执行目录使用独立 `GIT_INDEX_FILE` 纳入新文件做格式检查，保持项目真实暂存区和 Git refs 不变。

新建 Rust crate 的派单可以同时声明尚不存在的 `Cargo.toml` 和集成测试。清单创建前暂不推导该测试的 Cargo 命令，仍将 `test_files` 和验证要求完整交给 Worker 实施；清单创建后再按实际包名生成命令。清单存在但格式错误或路径不安全时仍保留校验错误，不把尚未执行的测试记为通过。

创建并行工作区前会归档整个目录已不存在且没有 `locked` 标记的旧 Git 工作区登记。原登记文件移至 Git 公共目录的 `auto-moniter-worktree-archives/<编号>/metadata`；`receipt.json` 记录原位置和保留引用，`refs/auto-moniter-worktree-archives/` 保留 HEAD、ORIG_HEAD、HEAD 日志提交及原暂存区的快照对象，避免后续 Git 清理丢失这些内容。已有目录、锁定登记和业务分支保持不变。Git 创建失败后，只回滚本次新建且未改变、没有工作区登记的空任务分支。

Worker 执行全部验收、环境准备和现场取证。控制台不再采集手填回执、创建独立补验任务或申请旧补审授权。依赖暂缺时将具体准备要求转交 Worker；只有不可替代的外部条件才等待。

保留 requirement.md、state.json、protocol-pipeline.json、events.jsonl、角色日志、Worker 执行清单和原始产物。遇到异常先读取真实错误和最后阶段，核对候选及累计预算。

派单验收时将 `accepted_at` 持久化到验收清单，并将协议验收事件长期保存在 `milestones.jsonl`，不依赖滚动日志显示时间。历史缺失项按派单编号、轮次和候选版本匹配原验收事件；没有事件时可从原 Reviewer 接收报告补回，并注明来源。证据不足时继续显示“时间未记录”，不以当前时间或文件修改时间补造。

新建和恢复窗口的存储上限使用 MB（1 MB = 1024² 字节），最大 20480 MB（20 GiB）。新建时 0 表示不限；恢复时留空沿用当前配置，填写 1 至 20480 表示替换该项总上限，累计用量不清零。恢复请求使用 `max_run_mb`、`max_history_mb`、`max_agent_state_mb`，服务端换算为原有 CLI 字节参数。原字节字段仍兼容，单项不能同时填写两种单位；无效或超限值不会启动任务。

## 数据与权限

运行数据位于配置的数据目录。API 凭据使用当前用户私有配置，公共日志脱敏。当前任务运行期间不要手工改检查点或删除执行产物。

用户级状态默认保存在 `~/.auto-monitor/state`，包括独立任务工作副本、工作区锁及修复经验。可通过 `AUTO_MONITER_STATE_DIR` 显式指定其他位置。迁移已有目录时先停止任务和控制台，再移动目录、修复 Git worktree 登记并更新检查点中的路径，核对源码指纹、HEAD 和累计预算后恢复原任务。

编译缓存默认存放在任务实际项目目录的 `.auto-monitor/worker-cache`，不会存入控制台 `runs`。恢复旧任务时会在角色停止后迁移原缓存，并以兼容链接保留旧绝对路径；已有 `cargo-target` 可继续复用。源码只读的验证任务也单独挂载这个缓存目录为可写。

Worker 的源码副本、临时数据库、浏览器配置、原始输出和证据统一存放在任务项目的 `.worker-execution/<运行编号>/<轮次>`，不再写入控制台 `.auto-monitor/console/runs`。旧执行目录在角色停止后迁移，原位置仅保留兼容链接；已登记证据继续可读。该目录不参与源码指纹、派单修改范围或业务 Git 提交。任务尚未验收时不要删除证据。

增量编译缓存仅在角色已停止使用后可清理；已声明证据、依赖对象和二进制继续保留。运行目录存储仍超限时保持原预算，空间恢复后续办。

每轮状态持久化后，系统在角色空闲时自动清理已结束执行目录中的 Cargo 构建产物和 `tmp`、`temp`、浏览器临时配置、依赖安装缓存。当前执行和审查目录继续保留；Worker 声明的日志、产物文件及数据库现场按准确路径保留。构建缓存可重新生成。清理结果记录在运行目录的 `runtime-cleanup.json`。

独立任务最终交付且进程退出后，系统将执行证据保存到运行目录 `delivery-evidence`，将剩余源码和未提交草稿连同原索引备份到 `delivery-source.tar.gz`，随后移除受管 Git 工作副本。源码提交、任务分支、候选引用、检查点和原始日志继续保留，控制台从归档读取历史证据及 Git 记录。已启用自动合并的任务须先确认成果已进入创建任务时记录的原分支。状态写入 `workspace-cleanup.json`，归档失败时保留工作副本并稍后重试。原项目工作区不属于该清理范围。

历史 `execution_cache/` 与当前 Worker 执行目录均从源码快照、候选树和业务发布中排除，防止编译产物进入 Git 对象库。对象过多时先停止同仓任务并确认进程退出，再以 `git repack -a -d --keep-unreachable` 压缩打包，保留未引用候选。不要直接删除 `.git/objects` 文件；未交付任务不使用立即过期的对象清理。

发布只生成本地 Git 提交，保留无关暂存内容及业务分支历史，不自动推送。重启服务沿原数据目录运行。

## 开发验证

```sh
.venv/bin/python -m unittest discover -s tests -q
node --test tests/*.mjs
.venv/bin/python -m auto_monitor selftest
.venv/bin/python -m compileall -q auto_monitor console
git diff --check
```

HTTP、进程守护与隔离相关测试需要允许本机端口、/proc 和必要的操作系统能力。全部真实模型认证测试须在授权范围内执行。
