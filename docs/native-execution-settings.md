# 原生角色执行参数与离线诊断

创建 AI 任务时展开「角色执行参数」；已有任务暂停后，在「需求与执行配置」保存执行参数。HTTP、Tauri IPC 和 CLI 共用配置与执行链路。运行中的角色使用该轮启动时的值，必须先暂停才能修改；修改不会重规划、清除候选或重置累计时间、调用、Token 与费用。

| 字段 | 默认 | 范围与语义 |
| --- | --- | --- |
| `turn_timeout_seconds` | 1800 | 0–604800 秒；0 不单独限制，仍受累计运行时间约束 |
| `idle_timeout_seconds` | 900 | 0–604800 秒；无 stdout/stderr 的最长等待，0 禁用 |
| `network_retry_seconds` | 120 | 0–86400 秒；识别到传输重试后连续等待的上限，0 禁用此计时 |
| `retry_delay_seconds` | 5 | 0–60 秒；传输失败后首次自动恢复间隔，后续指数退避，最长 60 秒 |
| `max_output_bytes` | 8388608 | 1024–67108864 字节；单轮 stdout 与 stderr 的合计上限 |

页面输出上限使用 MB，按项目约定 1 MB = 1048576 字节；支持小数，最小 0.0009765625 MB（1024 字节），不把已有较小配置向上覆盖。后台字段保持整数 bytes。旧原生检查点缺少新增字段时使用默认值；旧 Python 续接任务的这些参数需在原生创建入口明确设置，不承诺旧 CLI 参数原样兼容。

每轮 `context.json` 与 `execution.json` 保存实际配置。空闲或输出超限会停止该角色进程，保留日志；调整参数后从保存阶段继续。0 禁用单项计时不意味着可以突破总预算或忽略暂停、停止、资源上限。

## 传输失败恢复

有界日志观察器识别 Reconnecting、Retrying 和结构化传输错误，如连接重置、上游 503 或 SSE 等待。stdout 的实际进展重置网络计时，单纯 thread/turn 启动及 stderr 提示不算进展。401、403、无效 API Key 和认证失败不作临时网络故障自动重试；业务断言失败也不因此被判定为网络故障。日志文本不能覆盖所有执行器错误，未识别错误沿既有错误／仲裁路径处理。

网络计时耗尽会保存 `transport_retry` 等待，监听器沿原阶段恢复，保留 Worker 候选、已捕获证据和累计预算。相同输入、派单、阶段及配置最多自动恢复三次；次数与退避持久化，重开不会清零。达到上限后显示原因，更新配置或显式恢复后才继续。暂停、停止和预算限制仍优先。只运行一次的 CLI 不常驻探测，需控制台／桌面监听器或显式 continue。

配置限制适用于直接角色子进程。Paseo daemon 在 CLI 之外执行：总时限由监督进程计时，空闲、输出、网络观察仅覆盖前台 CLI，不能代表 daemon 内部限制或等效文件隔离。诊断会明确显示此范围。

Linux/macOS 直接角色与 stdio MCP 子进程在执行时将 `agent.protected_paths` 中已有文件、目录的实际目标设为只读，同时保留执行目录和缓存的写入能力；保护目录内不能新增文件。保护范围使用项目相对路径，候选核对按路径组件匹配，支持 `./tests` 与项目根目录 `.`。尚不存在的保护路径仍由候选差异核对拦截，不创建占位文件或冻结父目录；符号链接自身替换及预先存在的其他硬链接别名不作为统一系统保护承诺。Windows、远程 MCP 和 Paseo daemon 目前没有等效文件边界。

## 环境诊断

任务详情和执行器设置提供「环境诊断 → 检查运行环境」。仅点击时观察，不轮询，不参与验收或阻断派单；运行中的任务也可使用。诊断读取工具路径、可执行位、项目目录、`.git` 入口、数据目录和角色设置，区分已发现、缺少、按需准备、能力受限及未实测。

诊断不启动进程、模型、版本命令或安装，不运行项目脚本，不尝试写入项目，不请求网络，不返回密钥或模型服务地址。工具存在并不证明可运行、已登录或版本兼容；写权限元数据不证明实际写入成功，隔离工具存在不证明内核允许沙箱。Linux/macOS/Windows 的差异及未验证项随结果返回。

```sh
# 控制台持锁时仍可离线诊断，不创建不存在的数据目录。
auto-monitor-cli doctor --data-dir /absolute/data
# 针对原生 AI 任务，读取已有角色与项目配置。
auto-monitor-cli doctor --data-dir /absolute/data --task task-1
# 也可用 --file 传 {"cwd":"/absolute/project"}。
auto-monitor-cli tasks execution-settings --data-dir /absolute/data --task task-1 --file policy.json
```

Linux 便携程序同样支持 `AutoMonitor-x86_64.run doctor --data-dir /absolute/data --task task-1`，此入口不创建图形窗口。

创建参数位于 `agent` 对象；修改使用 `POST /api/tasks/:id/execution-settings` 或 `task_operation`。诊断使用 `POST /api/service/doctor`、`POST /api/tasks/:id/doctor` 或同名 IPC 操作。未支持的新字段、越界值和非整数统一拒绝，不部分保存。
