# Windows 代码签名

Windows 签名目前按项目负责人要求暂缓，未配置凭据时构建及既有发布流程继续，产物仍为未签名版本。桌面安装流水线保留 SignPath 和已有可信 PFX 证书的可选接入，SignPath 优先；以后配置完成后 main、版本标签和手动运行都会签名。仅手动勾选 sign 时，缺少凭据会报错。

## 开源方案与首次开通

[SignPath Foundation](https://signpath.org/) 为审核通过的开源项目提供免费代码签名；[申请入口](https://signpath.org/apply)、[项目条件](https://signpath.org/terms)和 [GitHub 官方接入文档](https://docs.signpath.io/trusted-build-systems/github)。Apache-2.0 许可证符合其许可证类别要求，但服务方仍须核实项目控制权、维护情况、发布历史和信誉。负责人须自行申请、确认条款、设置团队角色及签名审批；本次代码接入不代表服务已经批准。

申请获批后，将 SignPath 的真实配置写入 GitHub Settings → Secrets and variables → Actions：

| 类型 | 名称 | 内容 |
| --- | --- | --- |
| Secret | SIGNPATH_API_TOKEN | 仅允许提交本项目签名请求的 token |
| Variable | SIGNPATH_ORGANIZATION_ID | 组织 ID |
| Variable | SIGNPATH_PROJECT_SLUG | 项目 slug |
| Variable | SIGNPATH_SIGNING_POLICY_SLUG | 使用可信生产证书的策略 slug |

在 SignPath 中关联本 GitHub 仓库及 GitHub.com 可信构建系统，按服务要求安装 GitHub App。注册 `windows-binary` 和 `windows-installers` 两份 artifact configuration，分别参考仓库 `.signpath/` 下的同名 XML。由 SignPath 管理方审核并补齐版本限制、仓库/分支来源和必要审批，策略不应允许外部 PR 或任意文件签名。不要使用 test-signing 策略发布，测试证书不能提供公开信任。

## 签名顺序和验收

1. Tauri 先编译 EXE，不打安装包。
2. 上传 GitHub artifact，由固定版本的 SignPath 官方 Action 提交签名请求，等待正式审批并下载签名 EXE。
3. 验证 EXE 的 Authenticode 为 Valid，且同时存在签名证书和时间戳证书，再使用该 EXE 打包 NSIS/MSI。
4. 将安装包上传 SignPath 并签名，下载至独立目录，逐格式核对唯一非空文件、签名和时间戳，再覆盖 bundle 中的安装包。
5. 安装、升级、重新安装及原候选续接验证使用这些签名安装包；release staging 和 SHA256SUMS 从最终文件生成。

NSIS 卸载器由打包器内部生成；SignPath 两阶段接入没有单独签它，不能将此描述成所有内嵌程序均签名。需要卸载器也签名时，使用现有 Tauri/PFX 完整签名入口，或另行配置经服务方认可的 NSIS 内部签名方案并实际验收。MSI 内嵌程序及 NSIS 主程序来自已验证的签名 EXE。

签名回执为 `artifacts/windows-*-signatures.json` 和 `artifacts/windows-signatures.json`，包含签名者、证书摘要、时间戳签名者及最终文件 SHA256，不包含凭据。失败不能回退成未签名发布。

## 已有可信证书

仓库 Secrets 配置 `WINDOWS_CERTIFICATE`（PFX 的 Base64）及 `WINDOWS_CERTIFICATE_PASSWORD`。流水线导入临时证书，交 Tauri 签 EXE、NSIS/MSI，并在 finally/always 清理 PFX 与证书。证书必须由 Windows 信任的代码签名 CA 签发；自签名证书不能解决公开下载时的未知发布者提示。

有效签名能提供可核验的发布者身份，但 Microsoft Defender SmartScreen 还可能依据信誉等因素提示；不能承诺签名后所有设备都不再警告。参见 [Microsoft 的应用信誉说明](https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/windows-defender-smartscreen/)。
