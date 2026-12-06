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


## 跨仓历史续接与 Paseo 恢复补充验收

2026-12-05，继续使用 Linux x86_64 / glibc 2.28。本轮接通旧跨仓关联导入、仓库映射和原生续接的证据上下文，增加 Paseo 完成报告先保存、会话清理后接收的恢复路径，以及原生巡检的会话观察与任务筛选。

| 验证 | 实际结果 |
| --- | --- |
| Rust 非桌面工作区 | 49 组、170 项通过，19 个显式派生的子进程入口忽略。另行复验了整单多文件派单的仓库映射和 Paseo 归档失败恢复 |
| Clippy | core、CLI、Web 全部目标通过 `-D warnings` |
| Chrome | 串行 7 项通过，覆盖宽窄屏双仓交付、Paseo 后端模型建议、推理强度、保存后重开、语言切换及既有命令生命周期 |
| 旧跨仓回执 | 原始运行目录删除后仍能读取导入的证据，缺失关联保留原因，历史 schema 续接补全关联索引，历史用量和原生验收属性保持正确 |
| Paseo 受控会话 | 完成报告保存后模拟归档失败，原候选恢复完成 6 次角色调用，没有重复规划。清理失败期间调用数保持不变 |
| 真实 Paseo daemon | 独立 `/tmp` home 使用自动分配回环端口，服务启动、可达状态和 provider 目录查询通过，验证后已关闭 |

一次并发 Chrome 回归在宽屏创建后等待运行按钮超时。宽屏定向复跑通过，完整串行复验 7 项通过，原始失败日志继续保留。

原始日志位于 `/tmp/auto-monitor-remaining-native-tests.log`、`/tmp/auto-monitor-remaining-browser-tests.log`、`/tmp/auto-monitor-remaining-browser-final.log`。真实 daemon 的状态、provider 目录和关闭回执位于 `/tmp/auto-monitor-paseo-daemon-xF5v8u/`，其首次启动因默认端口占用失败，随后使用临时配置的自动分配端口完成验证。

Paseo 的真实模型角色会话仍待验收。Paseo daemon 的执行进程位于 CLI 的 Bubblewrap 命名空间之外，等效 OS 隔离仍待补齐。Windows/macOS 的 OS 隔离、签名发行和升级验收仍在剩余范围内。

最终便携包位于 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`。两次打包检查曾重叠，已等待它们退出后串行重建。最终两组真实 Tauri 窗口验收使用相同 SHA-256 的产物，命令任务创建/运行/输出及双仓角色循环/独立审查/Git 合并均通过。

```text
93283f54696c1d91fda727f925f8f8ae1725090ae5fd3f82d4aca0f62a88922d
```

打包日志为 `/tmp/auto-monitor-remaining-desktop-serial.log`，窗口回执及截图分别位于 `/tmp/auto-monitor-remaining-final-command-window/` 和 `/tmp/auto-monitor-remaining-final-agent-window/`。构建及运行继续使用应用私有运行库，宿主机 glibc 为 2.28。


## macOS 角色文件隔离接入

2026-12-05，直接角色的文件边界统一放入 `native_isolation.rs`，Linux 使用 Bubblewrap，macOS 新增 Seatbelt 后端。macOS 路径通过独立参数传递，包含源码只读、当前 worktree 可写、Git 保护、执行目录与缓存例外、目录边界和文件描述符写入限制。

| 验证 | 实际结果 |
| --- | --- |
| Linux 非桌面回归 | 50 组、172 项通过，20 个显式子进程入口忽略 |
| 角色流水线 | 26 项通过，2 个子进程入口忽略，覆盖真实实现、审查、恢复及多仓 Git 交付 |
| 文件边界 | 只读/可写派单与 Git 目录/工作副本标记文件四种组合通过，执行目录与缓存可写，跨仓和符号链接写入、硬链接写入逃逸、Git 修改及子进程越界受限 |
| macOS ARM64 | 安装 Rust 标准库目标后，Core、CLI、Web 及全部测试代码的交叉编译和 Clippy `-D warnings` 通过 |
| Linux Clippy | Core、CLI、Web 全部目标通过 `-D warnings` |

macOS 交叉编译不执行 Seatbelt。现有 macOS CI 矩阵包含新的文件边界用例，该平台结果尚待 CI 或实机执行后确认。Windows 文件隔离、Paseo daemon 隔离及其他系统的签名和升级发行继续列为缺口。

编译及回归日志位于 `/tmp/auto-monitor-macos-isolation-check.log`、`/tmp/auto-monitor-macos-isolation-clippy.log`、`/tmp/auto-monitor-macos-isolation-regression.log` 和 `/tmp/auto-monitor-macos-isolation-workflow.log`。

本轮 Linux 便携包继续在宿主机 glibc 2.28 上使用应用私有运行库构建，最终真实 Tauri 双仓窗口回归通过，包含角色循环、只读审查和 Git 提交合并。

```text
8ba6082a06ba75b6a6acfe2fc056163eadc40e965b855172fd1174a198b7c923
```

产物位于 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，打包日志为 `/tmp/auto-monitor-macos-isolation-desktop-release.log`，对应的窗口回执、截图和摘要位于 `/tmp/auto-monitor-macos-isolation-final-window/`。

## 日志保留、资源统计及跨平台 CI 接入

2026-12-06，R15 补齐全局与任务保留策略、归档日志预览清理、证据引用保护、事务中断恢复、聚合 MB 上限和裁剪分页。原生工作区回归 276 项通过，26 个子进程入口按设计忽略；新增清理和资源定向回归通过。真实 Chrome 在 1100px 和 390px 完成策略创建、过期预览拒绝、尾部裁剪、保留日志下载、归档读取和资源进程树操作。完整共享页面回归 35 项通过，0 项失败；原始记录 `/tmp/auto-monitor-r15-browser-all.log`。

Linux glibc 2.28 上已运行专用 Tauri WebView 两次启动验收：创建、执行、暂停、关闭、重开、恢复及实际系统资源；证据 `/tmp/auto-monitor-r15-native-ci-v2/`。正式无测试入口的便携程序完成双仓角色循环、只读审查、Git 交付、不可变审计结论、历史详情及持锁 CLI 查看；证据 `/tmp/auto-monitor-r15-production-desktop/`，`result.txt` 全部通过，远程模型调用为 0。

最终 Linux 便携产物 `dist/native/linux-x86_64/AutoMonitor-x86_64.run`，SHA-256 `97c6fc248674f359b8d519a68f6b0445b7b043463886c9ea27a754f76d8086ea`。Clippy 与 Windows GNU/macOS ARM64 核心交叉编译通过；交叉编译未执行平台程序。GitHub Actions 新增真实三平台桌面闭环，以及 Windows NSIS/macOS app/dmg 的安装、重复安装和可选签名入口。真实 Windows/macOS 结果及签名仍待 GitHub 运行回执，不记为已通过。

## Guardian 停止与重启配置补齐

R16 新增可配置的重启退避与停止宽限，退避期间及时接收停止请求。Unix 先请求终止并允许受管进程保存检查点，超时回收进程组；Windows 使用独立控制台组和 Job，对异常 NTSTATUS 进行累计重启。检查点增加 PID 启动标识，保留旧记录兼容和累计重启数。

本轮完整原生回归 279 项通过，26 个子进程入口按设计忽略；Guardian 5 项实际进程回归通过（正常业务退出不重启、异常累计重启、退避期间停止、宽限内保存检查点、超时停止）。Windows/macOS 核心交叉编译和 Clippy 通过；Windows 控制事件与 Job 效果仍待 Actions 现场结果。安装包工作流同时响应 main 上的相关变更，推送后可直接收集结果。


## 首次 GitHub Actions 现场结果与修复

用户已推送 `3fa9e37`，原生工作流 [47613703121](https://github.com/sdnlink/the_last_km/actions/runs/47613703121)、安装包 [47613703165](https://github.com/sdnlink/the_last_km/actions/runs/47613703165) 已实际执行。macOS 桌面业务两阶段通过；Windows NSIS 安装和同版本重复安装通过。Windows 桌面创建、暂停、重开、恢复执行及保留策略通过，资源进程树阶段失败，未记为完整桌面通过。

原始失败日志保留在 `/tmp/monitor-native-ci-failed.log`、`/tmp/monitor-package-ci-failed.log`、`/tmp/monitor-release-ci-failed.log`。根据日志修复：浏览器 runner 固定 Ubuntu 24.04，避免旧 Playwright 安装器不支持新的 Ubuntu 26.04；macOS 临时目录测试先归一化，保留链接保护规则；Git 与 Windows 资源系统调用使用标准 drive/UNC 路径而非 verbatim 前缀；PowerShell 固定输出 UTF-8；未签名打包省去空证书环境变量；兼容版恢复测试仅模拟 Codex 工具发现，不再依赖本机安装 Codex，不启动模型。最终平台通过情况以修复提交的新 Actions 为准。


第二轮 `8a937bb` 的 [原生运行](https://github.com/sdnlink/the_last_km/actions/runs/47615316162) 已完成：Linux/macOS/Windows 三平台真实桌面全部通过，Windows 资源进程树、磁盘/内存采集及重开恢复通过。三平台桌面 release 构建成功；[Windows NSIS 和 macOS DMG 安装工作流](https://github.com/sdnlink/the_last_km/actions/runs/47615316117) 全部通过；[Python 3.11/3.12/3.13 兼容回归](https://github.com/sdnlink/the_last_km/actions/runs/47615316130) 全部通过。未签名安装与同版本重复安装不能当作签名或跨版本升级验收。

原生测试进一步暴露 macOS 历史审计临时路径、Windows 执行流测试的规范路径比较、无 Paseo CLI 时页面测试没有重填被清空的执行器路径，均修正测试准备并保留原业务断言；完整平台核心回归待下一提交核对。本机串行原生回归 279 项通过；离线 Python 完整 988 项通过（1 项跳过）。
