# Deepin 的 Tauri desktop 运行入口

本机 Deepin 20.9 使用 glibc 2.28，当前容器构建的 `auto-monitor-desktop` 引用了最高到 `GLIBC_2.34` 的符号；宿主同时缺少 WebKitGTK 4.1、JavaScriptCoreGTK 4.1 和 libsoup 3。直接执行该二进制无法解决这些 ABI 与运行库差异。

已有 `auto-monitor-tauri-worker:window` 镜像包含兼容运行库。使用固定运行入口加载已有二进制，不重新编译、不替换宿主 glibc：

```sh
python3 tools/run_tauri_desktop.py --project /path/to/project \
  --binary /path/to/project/.auto-monitor/worker-cache/tauri-target/debug/auto-monitor-desktop
```

将 desktop 参数放在 `--` 后，例如 `-- --task-file /absolute/task.json`。`--check-libs` 检查镜像内的动态库；`-- --help` 实际运行二进制的帮助入口。图形运行支持本机 X11 `DISPLAY`，使用当前 Xauthority；需先安装 Docker 并准备兼容镜像，也可用 `--image` 指定其他完整运行镜像。

项目与输入 JSON 文件只读挂载，应用配置保存在项目 `.auto-monitor/desktop-runtime`，容器按当前 UID/GID 运行并在退出时删除。启动器不挂载 Docker socket、宿主动态库或整个用户目录。WebKit 内部沙箱在该兼容容器中关闭，使用外层容器隔离；此入口用于本地打包页面。

这解决了当前主机的启动问题，不代表原二进制已原生兼容 glibc 2.28，也不等于已完成全部业务或三平台验收。模块命令在容器环境执行，模块配置应使用容器内存在的程序及可见路径。原生发行版本仍需独立制定最低系统 ABI 和系统依赖策略。
