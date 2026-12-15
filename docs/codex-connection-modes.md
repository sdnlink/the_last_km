# 界面区分本机 CLI 与 API 接口

“接入方式”移到模型和凭据之前，明确显示“本机 CLI · 沿用登录和配置”和“API 接口 · 在应用中配置”。两者始终显示可执行路径，说明 API 模式也通过该本机 CLI 执行。

本机 CLI 模式隐藏应用 API Key 与 API 测试，显示共享登录管理；模型和服务地址进入可选覆盖区域。已有覆盖自动展开，并提示其优先于 CLI 默认值。API 模式直接显示模型、地址、Key 和接口测试，状态按钮只说明本应用 Key 是否保存。两种方式切换不删除密钥、不丢失模型/地址，不修改已有后端认证约定。

验证从设置正常入口执行：Chrome 1100px / 390px 共 [4 项通过](evidence/codex-connection-modes/browser.log)，包含本机字段折叠、展开、API 模式字段与按钮、切换后配置保留、保存重开，以及此前的 Key 替换与错误恢复。Linux 真实 WebView [通过](evidence/codex-connection-modes/native.json)，同时核对两种模式标签和字段。新版原生普通构建已生成，未使用 Docker，沿用私有运行库与宿主 glibc 2.28；Windows/macOS 实际窗口未验证。

[前端覆盖](evidence/codex-connection-modes/frontend-coverage.json)：设置增改行与授权模块共 57/57 行命中，以真实 Chrome V8 非空白字符执行判断，部分行仍有分支缺口，不能当作分支全覆盖。HTML/CSS 通过正常页面交互、宽度断言和截图核对。共享桌面资源检查、JS 语法检查和 `git diff --check` 通过。源码与制品摘要见[回执](evidence/codex-connection-modes/receipt.json)。

![本机 CLI 模式](evidence/codex-connection-modes/local-cli-390.png)

![API 接口模式](evidence/codex-connection-modes/api-390.png)
