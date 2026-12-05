# 原生迁移验收记录

日期：2026-12-05。宿主机 Linux x86_64，系统 glibc 2.28。没有替换系统 glibc，也没有用 Docker 构建或运行桌面程序。

| 验证 | 实际结果 |
| --- | --- |
| Rust 非桌面工作区 | 49 组、156 项通过；18 个子进程测试入口由父用例显式调用，常规测试列表中忽略 |
| Clippy | core、CLI、Web 的全部目标通过 `-D warnings` |
| Chrome | 1100/390 宽度的 AI 交付、模型设置继承、附件、返工沿会话继续、队列排序/删除、语言刷新；命令任务暂停/刷新/外部继续/重启；布局回归均通过 |
| Codex 本机参数解析 | 修正 `--add-dir` 的位置后，真实 `codex exec … resume … --help` 成功，不调用远端模型 |
| Tauri 会话集成 | 1 项通过；子进程测试入口单独派生。测试 ELF 使用项目内私有加载器，不依赖系统新 glibc |
| Tauri 真实窗口 | 同一便携包分别通过命令任务的创建、执行、原始日志，以及原生角色循环、只读审查、Git 提交和合并 |
| 打包辅助逻辑 | 4 项运行库路径重定位测试通过；构建/安装/验收脚本通过 shell 语法检查 |

便携程序：`dist/native/linux-x86_64/AutoMonitor-x86_64.run`，约 191 MiB。

本次窗口回执对应的 SHA-256：

```text
b7482083cf9f0b827c50fac41c08946fc0e64e7e1edd3514db30c18537a816b0
```

窗口验收分别保存产物摘要、实际任务检查点、日志、Git 记录和截图。脚本退出后删除自身生成的临时运行库缓存，业务回执继续保留。测试使用真实本地子进程与 Git；受控角色程序承担模型替身，不把这些结果描述为远端模型账号、网关或所有 provider 版本已验收。

复现命令见 [迁移运行说明](multi-platform-migration.md)。当前仍存在的迁移边界见 [迁移核对](migration-gap-audit.md)，本记录不代表全量迁移完成。

## 多仓库与产物封存补充验收

2026-12-05，继续使用上述 Linux / glibc 2.28 宿主机。此处记录对应新便携包，前文摘要保留为历史证据。

```text
0fbb68e9c646eef3c9631d04e48bb7d206104e2e84a56838a336a0894ca30fc3
```

| 验证 | 实际结果 |
| --- | --- |
| Rust 非桌面回归 | 49 组、164 项通过，0 失败；18 个显式子进程入口忽略 |
| Clippy、格式与脚本 | core、CLI、Web 全部目标通过 `-D warnings`；Rust 格式、Git 空白检查和相关 shell 语法通过 |
| Chrome | 7 项通过；包含宽窄屏双仓库交付、附加仓库预览、统一版本清单、动态英文显示及原始内容保留 |
| 双仓库真实 Tauri 窗口 | API 仓库 master 和客户端仓库 main 均收到已接收提交，依赖派单按序执行；截图及真实 Git 记录保留 |
| 命令任务真实 Tauri 窗口 | 同一摘要的便携包完成创建、运行及输出核对 |
| Tauri 会话 | 1 项通过，1 个显式派生入口忽略；测试使用私有加载器 |
| 清理后激活 | 真实原生文件在 worktree 删除前按摘要封存；原路径及封存路径均可激活和回滚；篡改副本后拒绝激活 |

本次原始日志位于 `/tmp/auto-monitor-multi-repository-rust.log`、`/tmp/auto-monitor-multi-repository-browser-all.log`、`/tmp/auto-monitor-multi-repository-native-window-final.log`、`/tmp/auto-monitor-multi-repository-command-window-final.log` 和 `/tmp/auto-monitor-multi-repository-desktop-session-final.log`。窗口证据目录为 `/tmp/auto-monitor-native-agent-window-jo0dU8` 和 `/tmp/auto-monitor-native-window-leQfWX`，两者的 `binary.sha256` 均与本段摘要一致。

虚拟显示会话日志包含宿主机 portal/GVFS 权限及退出诊断；两组应用的 `app.log` 均为空，实际任务检查点、Git 结果和窗口断言通过。上述角色测试没有调用收费远端模型。多仓库按逐项验收合回原分支，统一版本清单记录整体交付，不提供跨仓库引用瞬时原子更新。Paseo daemon/巡检、旧跨仓回执自动关联及 Windows/macOS 的隔离、签名与升级发行仍待完成。
