# MCP 模型工具

Auto Monitor 作为 MCP 客户端连接已有服务，通过 `initialize`、`notifications/initialized`、分页 `tools/list` 和 `tools/call` 调用模型工具。支持 stdio 和 Streamable HTTP 的 JSON/SSE 回应，协商 2025-11-25、2025-06-18、2025-03-26 或 stdio 的 2024-11-05 协议。没有声明 sampling、roots 或 elicitation；服务请求未支持的客户端能力时返回 JSON-RPC 方法错误。没有兼容旧 HTTP+SSE 的双地址传输。

协议依据：[MCP 生命周期](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)、[传输](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、[工具](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)。

## 设置与调用

“执行器” → “MCP 模型工具”中新建服务。stdio 填写程序绝对路径、分开的 JSON 参数数组和工作目录；环境变量可保存模型服务自己的凭据。HTTP 填写 HTTPS 地址和可选 Bearer Token，本机回环地址可使用 HTTP；不自动跳转或向其他地址发送令牌。暂不提供 OAuth 登录流程。

保存后点“发现工具”，查看工具输入定义，再填写 JSON 参数点“调用工具”。发现工具不会调用模型；主动调用工具可能产生模型费用或服务端操作。调用失败保留服务错误，不自动重新调用计费工具。改变启动配置后需要保存再发现。服务超时为 1–1800 秒。

服务配置在数据目录 `mcp-settings.json`，采用与执行器凭据相同的私有文件写入方式。页面只收到令牌是否存在、环境变量名称和配置版本，不返回这些凭据的值。留空保留凭据；可显式清除令牌。并发旧页面保存会被拒绝，避免覆盖更新。任务和提示只保存服务编号与工具绑定，不包含服务凭据。已保存的启动参数只显示数量，留空保留；仍建议把凭据放在独立环境变量或请求头中。

HTTP、Tauri IPC 和 CLI 共用 `mcp-settings/mcp-save/mcp-delete/mcp-tools/mcp-call` 服务操作。CLI 使用：

```sh
auto-monitor-cli mcp --data-dir /absolute/data --file /absolute/operation.json
```

工具调用请求示例：

```json
{"action":"mcp-call","server":"models","tool":"generate","arguments":{"prompt":"分析需求"}}
```

## 角色接入

新建或调整角色时选择 `mcp`，填写已保存服务编号、模型工具名及 JSON 参数模板，不再需要本机模型 CLI 路径。Worker、Reviewer、Referee 使用同样的入口。示例角色：

```json
{
  "provider":"mcp",
  "model":"your-model-id",
  "reasoning_effort":"high",
  "mcp":{
    "server":"models",
    "tool":"run_agent",
    "arguments":{
      "prompt":"{prompt}",
      "context":"{context}",
      "cwd":"{cwd}",
      "model":"{model}",
      "reasoning_effort":"{reasoning_effort}",
      "read_only":"{read_only}"
    }
  }
}
```

参数名由所选工具定义决定，示例不能替代该服务的输入定义。至少传入 `{prompt}` 或 `{context}`；整个值为 `{context}` 时传 JSON 对象，`{read_only}` 传布尔值。嵌入其他字符串时转成文本。模型及推理强度仅在模板引用时发送，不向服务添加未知参数。工具须返回 `structuredContent` 中的角色报告对象，或 `content` 文本中的报告 JSON；`isError=true` 保持失败，不变成验收通过。

stdio 角色在当前候选工作副本启动，应用现有进程限制与 Linux/macOS 文件隔离。环境额外提供 `AUTO_MONITOR_CONTEXT_FILE` 和 `AUTO_MONITOR_REPORT_FILE`，供本机 agent 工具读取合同；正式报告以 MCP 返回值为准。工具只有文本生成能力时不能自动完成源码开发，应选择可操作候选工作区的 agent 工具，或把它用作只读分析角色。

HTTP 服务进程在本机进程边界之外。远程 agent 须能访问传入的工作区与证据，服务端须落实只读和写入范围。HTTP 审查角色还要求工具声明 `annotations.readOnlyHint=true`；这只是服务声明，不是 OS 隔离证明。HTTP 角色不能启用本机内存或单文件硬上限：新建、调整预算和角色时只读解析已保存的服务配置，冲突在保存前明确拒绝。服务后来从 stdio 改为 HTTP 时，在下一次模型调用前保存配置等待，保留候选和累计用量，不消耗新调用。清除进程上限或改回 stdio 后按原阶段继续；共享存储上限仍可使用。已捕获的角色报告继续优先接收，不因随后服务变化而重做角色。Windows 完整文件隔离和远程服务隔离依然是迁移缺口。

角色复用现有累计调用/时间预算、停止、输出上限、原始日志、报告校验、候选、审查和 Git 交付，不另建调度循环。MCP 标准没有统一模型 Token/费用字段，未提供可信终结用量时记录未知，不估算费用；启用 Token/费用硬上限后按既有未知用量策略等待调整。服务设置变化会进入恢复条件指纹，保留原候选后再续接。

## HTTP 停止与会话清理

停止、总超时、空闲超时或读取失败导致客户端不再等待时，仍在进行的 HTTP 请求会收到 `notifications/cancelled`，绑定本次真实请求编号；不取消 `initialize`，不对已经收到终结回应的请求补发取消，也不重发 `tools/call`。随后对已登记会话发送 DELETE，即使用户停止标记仍为生效状态也会执行。无会话服务仍可接收取消通知；未获知会话编号时不猜测或删除其他会话。依据 [MCP 取消要求](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation)与[传输会话管理](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)。

每个清理请求独立限时 250 毫秒，取消与删除合计最多约 500 毫秒，保留原始失败，不因清理超时、405 或连接失败重新调用模型。空闲计时同时覆盖等待 HTTP 回应头与后续输出；总时限和用户停止仍优先。普通暂停保留现有的轮次边界语义，立即取消适用于停止和超时。

任务原始 stderr 和 `execution.json.mcp.cleanup` 保存取消请求编号、HTTP 状态、超时或传输失败，以及会话删除结果，不保存会话凭据。`accepted: true` 仅说明服务接受了对应清理请求；MCP 取消可被服务忽略，`remote_stop_confirmed` 始终保持 false，不把通知已送达当作远程进程已退出。服务端仍负责实际中止、文件权限和任务幂等。用户恢复后沿保留候选和累计预算继续原阶段，原 Worker 不因取消审查而重做。

## 验证边界

`mcp_client.rs` 使用真实 stdio 子进程和本机 HTTP/SSE 服务检查握手、工具分页、参数、认证、会话、停止/超时、协议/工具错误和私有设置。`agent_workflow.rs` 的 MCP 角色回归执行真实源码修改、检查、独立审查及合并，`web/tests/mcp.spec.mjs` 检查宽窄屏设置、发现、调用和角色配置。测试使用受控模型工具，没有调用用户收费模型；真实服务地址、凭据与工具名仍由用户在设置中配置。

取消回归使用并发可接收清理连接的真实 HTTP/SSE 对端，覆盖停止、总超时、等待回应头/输出空闲超时、无会话、清理拒绝、清理无回应和正常完成；逐项检查请求编号、认证复用、工具只调用一次与清理时限。完整任务回归在第 4 次调用停止审查，检查原始执行回执；恢复至第 7 次调用完成最终交付，复用原 Worker 报告与候选，累计时间不归零。

## 自动识别与 CC Switch 配置

打开 MCP 设置时，程序只读识别 CC Switch 的 `~/.cc-switch/cc-switch.db`、旧版配置，以及 Claude、Codex、Gemini、Cursor、OpenCode 的用户级 MCP 配置。也可以在“从 CC Switch / 客户端导入”中指定文件，或粘贴 JSON/TOML。格式依据 [CC Switch 的 MCP 配置说明](https://github.com/farion1231/cc-switch/blob/main/docs/user-manual/en/3-extensions/3.1-mcp.md) 和 [MCP 数据库读取定义](https://github.com/farion1231/cc-switch/blob/main/src-tauri/src/database/dao/mcp.rs)。不需要安装或启动 CC Switch。

识别结果显示来源、服务编号、同名状态和缺项；选择后导入本程序。不会改写原客户端配置，不自动启动识别到的程序，也不调用模型。导入绑定该条目的来源摘要；来源更新后要求重新识别。同名服务保留原配置，可修改导入编号。粘贴的多条定义可以依次导入，已导入项从候选列表移除。

支持 `mcpServers`、Codex 的 `[mcp_servers.name]`、OpenCode local/remote 及 CC Switch `server_config`。stdio 程序按绝对路径或当前 PATH 查找，参数按数组传递；支持 `${VAR}`、`${env:VAR}` 和 OpenCode 的 `{env:VAR}`。HTTP 支持自定义请求头、`http_headers`、`env_http_headers`、`bearer_token_env_var`。缺少程序、环境变量或旧双地址 SSE 会列出原因，不把它们标为可用。

环境变量、令牌、请求头及启动参数在导入预览和已保存摘要中不回显。参数显示已保存数量，环境变量和请求头显示名称；编辑时留空保留，填写 `[]` 或 `{}` 可显式清除对应内容。手工填写的新值保存后清空输入框。粘贴原文识别后从可见输入框移除，导入期间只在页面内存中持有，不生成上传缓存。工具发现和实际模型调用仍通过“发现工具”和“调用工具”完成。
