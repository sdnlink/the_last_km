# Codex 更换 Key 后的模型目录与 503 显示修复

问题来自两条链路：直连网关目录与 Paseo 自己账号的模型目录被合并；保存新配置后，上一次版本的失败结果仍显示。503 详情又取了第一条重试通知，长地址超出设置窗口。

现在保存新 Key 会重新获取 `/models`，完整替换直连候选。Codex 缓存、Paseo 目录以及不在新目录中的已填模型，不再进入可用模型列表。Paseo 的目录保留在其独立后端。旧模型输入保持原值并提示重新选择；新列表读取失败时清空候选，不回退到旧 Key 列表。晚到的旧窗口读取结果会被丢弃。

已完成的旧授权/连接结果在配置改变后隐藏，提示重新测试。最终失败优先使用最后的 `turn.failed`；503 明确提示“网关暂时不可用，请稍后重试”，不误导用户替换密钥。错误详情在宽窄窗口内换行并继续脱敏。这些修复不保证上游网关持续可用；503 当次配置的 `gpt-6.1-sol` 重试曾成功返回 `OK`。

- [当前 Key 的网关目录对照](evidence/codex-key-rotation/current-key-models.json)：返回 7 个 ID，与修复后列表完全一致，全部来源为 `gateway_api`，已排除先前 Key 的 `gpt-6.2-astra` 和 `gpt-6.2-sol`。本次目录对照只做 GET，不修改用户配置，不发起模型推理。
- [核心回归](evidence/codex-key-rotation/core-tests.log)：13 项通过、1 个隔离子进程入口由父测试显式调用。验证同一网关更换 Key、缓存/Paseo 隔离、失败不保留旧候选、最终错误优先与脱敏。
- [Chrome 页面](evidence/codex-key-rotation/browser.log)：1100px、390px 共 4 项通过，包含 Key 替换、候选列表替换、旧模型提示、新模型保存与调用，以及 503 长文本不溢出和过期结果隐藏。
- [真实 Linux WebView](evidence/codex-key-rotation/native.json)：19 项操作通过，包含换 Key 后目录替换和新模型连接。
- [Clippy](evidence/codex-key-rotation/clippy.log)、共享资源检查、`git diff --check` 通过。原生构建不使用 Docker，沿用私有运行库与宿主 glibc 2.28；本次未验收 Windows/macOS 窗口。

[源码与制品摘要](evidence/codex-key-rotation/receipt.json)。Rust 的本次错误选择和目录隔离区域实测行命中见[逐文件覆盖](evidence/codex-key-rotation/rust-coverage.json)；前端改动及授权模块共 42/42 行命中，按 V8 非空白字符执行判断，仍保留部分行的分支缺口，不等同于分支全覆盖，见[前端覆盖](evidence/codex-key-rotation/js-coverage.json)。CSS 通过截图与真实页面宽度断言核对，不计入可执行行分母。

重新启动 [auto-monitor-desktop](../dist/native/linux-x86_64/auto-monitor-desktop)，设置中保存 Key 后会自动刷新目录，也可以点击“重新读取”。模型若被提示不在当前目录，从新列表选择后保存，再测试连接。
