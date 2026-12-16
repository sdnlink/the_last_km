# 候选输入绑定更新后的阶段复验

基线 504c56e。只读核对 task-3：状态 Failed，T-3/execute，当前轮数 calls=55；全局调用上限为1000，停止原因为重复阶段检查失败。A-10 与 git-diff-check 已通过，A-11–A-20 为未来 App 阶段入口失败。没有待确认方案，也没有待补充输入；D01–D12 已确认。

旧回执的 candidate_id=4be2f6574282fdae364b5274f1f56830e1ec5f4f，实际 tree=b572f9b0a5fe087303213e36c316274dc138e11a，当前 candidate_id 已更新为该 tree；run_id、input_revision、任务与 spec 一致。通过 git ls-tree 的对象摘要与当前3个文件逐一比较，并核对 tracked+untracked 文件集合，内容全部匹配；没有写入真实项目、Git 或任务记录。

在同一输入/任务/spec/仓库内，按实际检查 tree 核对候选，而不因协议输入候选编号更新而丢弃有效检查。不同 run、输入版本、仓库或源码树拒绝复用。gate:A-2:3 等重复问题也随旧观察保留为 superseded。实际复验仍校验保存源码树。

- `python3 tools/cargo.py test --offline -p auto-monitor-core --lib`：101通过，1个子进程辅助入口跳过。保存候选场景使用旧输入绑定、当前已提交树和重复问题编号，实际从 Execute 沿检查进入 Review，暂停前断言模型调用数没有增加；最终业务验收与生产行覆盖阻断仍测试。
- `CARGO_BUILD_JOBS=1 RUSTFLAGS='-C instrument-coverage' LLVM_PROFILE_FILE='/tmp/staged-current-binding-coverage/profiles/%p-%m.profraw' python3 tools/cargo.py test --offline --target-dir /tmp/auto-monitor-codex-coverage/target -p auto-monitor-core --lib -- --test-threads=1`：同样101通过、1个辅助入口跳过。LLVM DA报告仅统计本次增改生产可执行行，不计测试代码。
- `python3 tools/cargo.py clippy --offline -p auto-monitor-core --lib -- -D warnings`、`node tools/verify-desktop-assets.mjs`、源码 `git diff --check` 通过。
- `tools/build-desktop.sh` 构建0.4.7 Linux x86_64 debug原生目录制品，配套私有运行库；原有.run安装包未重打包。

使用方式：退出旧程序，重新打开目录发行入口；选“大富翁运动”，在 Failed 状态点击右上角“运行任务”。当前无需重复提交需求、再次确认D01–D12或提高总预算。当前修复不等于iOS工具链已经可用。

Rust本次增改生产可执行行命中8/8。当前宿主glibc 2.28，私有loader解析GTK/WebKit等全部核心依赖成功，退出状态0且无缺失库。
