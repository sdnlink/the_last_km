# GitHub Actions 原生验收与安装包

`.github/workflows/native.yml` 在 push、pull_request 和手动触发时运行 Linux、Windows、macOS 原生测试。桌面任务使用真实 Tauri WebView：创建两个命令模块，执行第一步并暂停，关闭进程，再沿同一数据目录重开，恢复第二步，核对持久化状态和调用次数，再操作保留策略、概览进程树和归档入口。`tools/verify-desktop-ci.mjs` 保存逐阶段 JSON、原始进程日志、程序摘要和时间。失败会使 job 失败，不以窗口打开替代通过。

验收采用 `desktop-acceptance` Cargo feature，运行专用页面脚本和报告命令。正式 release 随后单独构建，不启用此 feature，不包含脚本注入、测试权限或报告命令。Linux 在 Xvfb 下真实执行 WebKit，没有 Docker；其他系统使用托管 runner 的原生桌面。共享 Chrome 用例补充需求、角色循环、Git 交付、预览及宽窄屏回归。Rust 缓存复用依赖，测试失败时仍上传证据。

`.github/workflows/desktop-packages.yml` 可以手动运行，也响应 `desktop-v*` tag。默认生成用于安装验收的未签名 Windows NSIS 与 macOS app/dmg，随后在临时安装目录安装和重复安装，直接运行已安装程序的离线 doctor，上传安装包、摘要和实际输出。不发布 GitHub Release，不将同版本重复安装当作跨版本数据迁移或签名验收。

手动开启 sign 时需要以下仓库 secrets：

| 平台 | secrets |
| --- | --- |
| Windows | `WINDOWS_CERTIFICATE`（PFX 的 Base64）、`WINDOWS_CERTIFICATE_PASSWORD` |
| macOS | `APPLE_CERTIFICATE`、`APPLE_CERTIFICATE_PASSWORD`、`APPLE_SIGNING_IDENTITY`、`APPLE_ID`、`APPLE_PASSWORD`、`APPLE_TEAM_ID` |

Windows 临时导入证书，使用 SHA-256 和时间戳签名，完成后删除导入证书；macOS 由 Tauri action 使用 Developer ID 签名和公证。未提供证书时不能宣称签名发行已完成。Actions 中安装流程与桌面业务流程分开保留各自证据，不把 doctor 输出当作图形界面验收。

本机 Linux 在 glibc 2.28 上的便携发行继续使用 `tools/build-desktop-portable.sh` 的私有运行库，不依赖 GitHub Ubuntu 的 glibc 版本，不替换宿主机 glibc。Windows/macOS 真实结果以相应 GitHub Actions run 为准。
