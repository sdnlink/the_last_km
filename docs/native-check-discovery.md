# 项目检查扫描与依赖预检（R05）

新建 AI 开发任务，填写项目绝对路径后，使用「扫描已有检查」。选中的检查会加入现有的「验收命令」字段，与手填命令一起按行生成检查编号；取消选择只移除由选择操作加入的命令。没有发现入口或未选检查时仍可创建任务，由 Reviewer 定义验证、Worker 实施并取证。

扫描覆盖 Python unittest/pytest、Node 内置测试、package.json 中的 test/lint/typecheck/build、Cargo、Go、Swift Package、已有文档检查脚本及 Git 格式检查。CI 文件作为来源展示，不直接转换成可执行命令。选择前可查看实际命令和可能产生的副作用；扫描不会导入测试代码、解析执行包清单、运行 npm 生命周期、安装依赖、编译或部署。

「预检所选检查」只检查已识别的基本运行前提：执行文件是否存在、Python 隔离解释器及 pytest、npm 项目声明依赖时是否有 node_modules。Python 项目沿用旧版 3.11 基线，解释器可自定义，也会发现项目虚拟环境；非 Python 检查不要求安装 Python。解释器探测使用 `-I`、临时目录、5 秒超时及 64 KiB 输出上限，不导入项目测试代码。

预检不会下载模块、编译 Cargo/Go、解析 Swift 依赖或验证 Apple SDK，也不能证明 Node 测试的所有 import 均可用。`ready` 只描述已识别的运行前提；`executed:false` 明确表示没有执行项目检查。缺少依赖显示具体原因，可继续创建任务，由 Worker 准备环境并返回真实检查结果，Reviewer 判断交付。

扫描使用有限范围：最多 500 个目录、目录深度 4、每目录 1000 项、总计 10000 个文件；单文件最多 512 KiB；Python/Node 测试各最多 80 个，Swift 包及 CI 来源各最多 20 个。跳过隐藏目录、依赖/编译目录、符号链接文件及目录；CI 目录单独读取。扫描结果中的 truncated 和 warnings 标记已检测到的截断；范围外文件不参与本次签名，未发现入口不代表项目没有测试。

选择绑定扫描时的文件摘要、项目路径、交付类型和解释器。创建任务前按文件重新构造检查，拒绝未知编号、重复选择、旧签名及与所选检查不一致的命令。Git 工作副本还须包含与所选入口一致的文件；未提交的新检查或修改不会被静默遗漏，会提示先提交并重新扫描，或清除选择后自行配置。失败会回收本次新建的空闲工作副本与分支，保留原项目。

项目路径、交付类型或解释器改变后，清除旧扫描选择与自动加入的命令；手填命令保留。手动修改命令后，该字段由用户管理，扫描选择会清除。重新扫描保留手填命令。异步扫描/预检在输入变化后失效，旧响应不会覆盖新项目的结果。

控制台在创建所选任务时保存 `acceptance-preflight.json`，记录选择、观察时间、实际缺项和 `acceptance:false`。原生角色上下文转交这份初始快照，Watcher 不在角色循环中运行依赖探测；恢复和报告修正不重复准备环境。Worker 按当前工作副本实际执行，历史快照不代替当前候选的检查证据。后续「调整检查」会清除原扫描绑定；修改角色和预算不会因项目后来发生变化而被扫描结果阻断。

HTTP 使用 `POST /api/service/acceptance-scan` 和 `POST /api/service/acceptance-preflight`；Tauri 使用同名 `service_operation`。桌面服务操作在后台线程执行，扫描或解释器预检不占用窗口线程。CLI 共用同一实现：

```sh
auto-monitor-cli acceptance-scan --data-dir /absolute/state --file scan.json
auto-monitor-cli acceptance-preflight --data-dir /absolute/state --file preflight.json
```

`scan.json`：

```json
{"cwd":"/absolute/project","task_type":"code","python":""}
```

`preflight.json` 使用扫描返回的签名和解释器，不传入客户端拼接的命令：

```json
{
  "request":{"cwd":"/absolute/project","task_type":"code"},
  "selection":{
    "signature":"扫描返回的签名",
    "python":"扫描返回的解释器路径",
    "task_type":"code",
    "selected_ids":["node-test"]
  }
}
```

创建任务时可将 `selection` 保存到 `agent.acceptance_plan`，并把选择的原始命令写入 `agent.checks`。扫描与预检保持可选，旧任务无需增加字段。命令的 `command_shell` 在 Unix 为 `posix`，Windows 为 `powershell`；`argv` 保留原始参数。Linux 运行与 macOS 核心交叉编译已核对，其他平台的真实桌面行为仍需现场验收。
