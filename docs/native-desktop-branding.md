# 桌面可执行程序与应用图标

Windows 桌面程序使用 Windows GUI 子系统，debug、release 和专用验收版本均不创建控制台窗口。CLI/Web 命令行程序保留终端入口。桌面内部调用 Git、模型执行器、PowerShell 资源采样与 Node 预览时使用 `CREATE_NO_WINDOW`；有进程限制的执行路径组合 `CREATE_SUSPENDED` 与 Job，保留真实输入输出、退出状态和进程树回收。外部应用自行创建的窗口不由这个标志控制。

GitHub Actions 的 `desktop-windows-latest` 提供独立 `auto-monitor-desktop.exe`；`desktop-package-windows-latest` 同时提供 NSIS 安装包和 release EXE。程序内嵌前端与原生后端，运行不要求 Python、Conda、Node 或项目目录。模型执行器、项目工具链和 WebView2 按实际功能使用；安装包负责准备 WebView2。下载后直接运行桌面 EXE，不要把 CLI/Web EXE 当作桌面程序。

CI 对真实 EXE 检查 PE GUI 子系统和图标资源，对真实 WebView 执行创建/暂停/重开/恢复，对 release 和安装后的 EXE 检查窗口确实出现。Windows 后台任务测试读取子进程实际 Console HWND，要求为空，并继续断言原始 stdout/stderr 和任务结果。

统一图标来源为项目已有的青绿色监测曲线 Auto Monitor 标志（`console/static/favicon.svg`，桌面源文件 `crates/auto-monitor-desktop/icons/logo.svg`）。Windows 窗口、EXE 和安装包使用含 32/128/256 像素的 ICO；macOS app/DMG 使用含 32–1024 像素的 ICNS；Linux 使用 PNG 和 SVG，安装脚本登记 hicolor 图标与 `Terminal=false` 的应用菜单项。共享页面与浏览器 favicon 使用同一图形。

图标向量渲染为 PNG 后提交到仓库，正常构建不依赖图片转换工具。更新向量时，在有 librsvg 的开发环境执行：

```sh
for size in 32 128 256 512 1024; do
  rsvg-convert -w "$size" -h "$size" crates/auto-monitor-desktop/icons/logo.svg -o "crates/auto-monitor-desktop/icons/$size.png"
done
cp crates/auto-monitor-desktop/icons/256.png crates/auto-monitor-desktop/icons/icon.png
node tools/desktop-icons.mjs
```

ICO/ICNS 由已提交的 PNG 打包，Windows 编译资源和各系统发行包直接引用同一份产物。Linux `.run` 的图标由应用菜单和窗口呈现，文件管理器对任意 ELF 文件使用什么图标取决于桌面环境；运行安装脚本后可从应用菜单启动。
