# 任务右键菜单刷新与任务设置入口修复

> 历史命令涉及的 `collect_coverage.py` 已归档。执行前按[历史验收材料](../README.md)中的版本和原路径取回脚本。

用户要求：右键任务菜单不因任务刷新消失，并移除任务设置中的「任务管理」。归档、删除、报告修正继续从右键菜单进入。

## 实现和边界

- 菜单使用手动 popover 生命周期，刷新不重建菜单或焦点；只同步当前任务操作的可见性、名称和权限。Escape、外部点击、操作和任务移除显式关闭。运行入口消失后，Escape 将焦点返回同任务侧栏入口。
- 打开和关闭递增目录请求轮次；迟到结果不得覆盖另一任务菜单。目录失败仍显示原错误。
- 「任务管理」从设置导航移除。报告修正使用独立对话框，保留原候选和输入版本校验、错误、保存和续审处理；归档、删除复用原权限、接口和确认。操作失败在页面提示。
- 未显示任务的管理控件只在打开其右键菜单时主动同步；其余后台刷新保留状态数据，在选中时更新界面。相同运行状态不重复写 DOM。
- 真实任务现场、角色报告、预算、Git 引用均未修改；不自动重启用户当前运行的桌面进程。

四阶段记录按顺序保存在本目录，审查由本会话执行，不冒充独立模型 Reviewer 或业务任务接收。最终函数仍来自记录的既有函数及两个菜单辅助函数；后台控件同步是同一刷新路径内的修订。

## 实际检查

命令、源码及原生制品摘要、当前检查结果见 `receipt.json`，V8 增改行覆盖见 `coverage.json`。只统计本次三个 JS 生产文件增改非注释行，不等同于分支覆盖或全项目覆盖；只复用与当前源码逐字相同的 V8 观察，偏移采用 UTF-16。

浏览器通过真实 Rust HTTP 服务及命令进程操作任务；IPC 场景以同一服务承接原生 invoke/event 入口，不冒充真正 WebView。独立原生窗口则使用普通发行程序、私有图形库和宿主 glibc 2.28，通过真实界面启动命令、右键打开菜单，在多次刷新及任务完成后截图核对菜单仍在且权限已更新。截图及临时现场路径见回执。

保留早期失败：首次测试揭示隐藏菜单项导致焦点失效，已在隐藏前捕获焦点；旧后台管理更新触发多余 DOM 写入，已按连接状态和菜单使用条件同步。窄屏测试原先点击被菜单遮挡的控件、目录未加载即断言 End 焦点，属于测试准备问题，修订为菜单外点击、可用键盘入口和等待目录结果。日志保留检查首次未设置 CHROME_BIN，未安装 Playwright 默认浏览器，显式使用本机 Chrome 后复测。原始失败日志不改写为通过。

```sh
cargo build -p auto-monitor-web --offline
CHROME_BIN=/usr/bin/google-chrome PLAYWRIGHT_MODULE=/tmp/e01-home-review/node_modules/playwright/index.mjs \
  AUTO_MONITOR_UI_COVERAGE=/tmp/task-menu-refresh-evidence \
  node --test --test-concurrency=1 web/tests/task-menu-refresh.spec.mjs web/tests/task-management.spec.mjs \
  web/tests/requirements-resources.spec.mjs web/tests/retention.spec.mjs web/tests/refresh-efficiency.spec.mjs
python3 docs/evidence/task-menu-refresh-2026-12-18/collect_coverage.py /tmp/task-menu-refresh-evidence
```

本机 Playwright 模块路径和原始 V8 数据目录属测试环境；其他环境按实际安装路径设置。正常构建入口为 `tools/build-desktop.sh`；本次沿用已准备的原生运行库和链接器增量构建，不使用 Docker、不替换宿主 glibc。
