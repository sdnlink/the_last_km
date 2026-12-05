# 原生开发预览

任务详情中的「项目预览」支持静态页面与 Vite 开发服务。Web 控制台和 Tauri 桌面共用配置、状态和生命周期；预览操作独立于 Worker 的运行状态，不产生模型调用。

选择仓库、项目内相对目录及预览类型，再点击「启动预览」。自动识别会检查 `vite.config.*` 和 `package.json` 中的 Vite 依赖，其余目录使用静态服务。「打开预览」在独立地址打开页面；「停止预览」结束服务及后代进程。重复启动同一份正在运行的配置会返回原地址。

## Vite 与后端

本机需要可用的 Node.js，以及项目已经安装的 Vite 依赖。依赖优先取原仓库对应目录及其项目内父目录，再查当前工作副本。程序不会自动安装依赖或执行安装脚本；缺失时显示实际原因，准备完成后重新启动即可。

沿用旧版约定：`.env`、`.env.local`、`.env.development` 或 `.env.development.local` 中的 `VITE_APP_BASE_API` 指定代理前缀，`VITE_BASEURL` 指定测试后端。界面的后端地址可覆盖 `VITE_BASEURL`，并更新已有同名前缀代理的目标，保留路径改写等其他配置。没有代理规则时明确失败，不猜测业务路由。

后端地址可选；项目声明了代理前缀但没有后端地址，或实际代理探测无法连接时，状态为「需要测试后端地址」。补充可用的 HTTP/HTTPS 地址后重试。界面拒绝包含账号密码、查询参数或片段的地址。未声明此代理约定的 Vite 项目可以直接启动。

Vite 负责真实模块转换、环境变量注入与开发服务。程序通过公开的 Node HTTP server 分配回环随机端口，避免 Vite 6 将 `listen(0)` 回退到 5173；不同任务的预览可同时运行。实现使用 [Vite JavaScript API](https://vite.dev/guide/api-javascript.html) 与[开发服务配置](https://vite.dev/config/server-options.html)。

## 数据与清理

偏好与状态保存在 `<data-dir>/native-previews/<task-id>/`，刷新页面或正常重开控制台后保留配置与失败原因。预览在控制台退出后不继续运行；意外重启遗留的活动状态显示为「预览已中断」，重新启动即可。

Vite 从当前工作副本创建有界源码快照；已清理工作副本时使用原仓库。快照位于原仓库的 `target/auto-monitor-shared/<key>/source`，通过本地 Git 排除规则避免把缓存交付到仓库。停止、失败或缺少输入后清理源码和当次控制文件，保留 `vite-cache` 供下次复用。清理空闲缓存时，活动预览持有独占租约，不会被删除。

快照上限为 128 MiB、五万个文件，并限制复制时间；不复制 Git 数据、状态目录、编译目录或 `node_modules`，不跟随源码符号链接。Vite 链接使用项目已安装的依赖。源码快照可以隔开常规开发生成物，但不构成项目插件的操作系统沙箱，共享依赖也不是独立副本。

服务仅绑定 `127.0.0.1`，与控制台分离来源，禁用开发服务跨域访问，限制可读取目录并拒绝 `.env`、证书与内部 runner 文件。启动上限 90 秒；退出或端口失效后显示失败。日志保留最近 1 MiB，页面显示最后 16 KiB；日志随失败状态保留，便于修复后重试。

## 验证入口

- `cargo test -p auto-monitor-core --test managed_preview --test native_preview --locked --offline`：配置、恢复、静态兼容及路径和 Host 校验。
- 设置 `AUTO_MONITOR_REAL_VITE_ROOT` 为已安装 Vite 的目录后，为上述测试追加 `-- --include-ignored`：真实 TypeScript 转换、代理、并行端口、源码清理与缓存保留。
- `web/tests/vite-preview.spec.mjs`：真实 Chrome 宽窄屏操作，覆盖补填后端、拒绝非法地址、新窗口模块执行、刷新、故障日志与重试；不调用模型。
- `AUTO_MONITOR_NATIVE_PREVIEW=1 AUTO_MONITOR_REAL_VITE_ROOT=<目录> tools/verify-desktop-agent.sh`：Linux 发行程序的真实 Tauri 操作。

Windows/macOS 核心编译检查与 Linux 实测分开记录；其他系统的 Node/Vite 安装和真实桌面预览仍需要对应平台现场验收。
