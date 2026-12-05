#!/usr/bin/env bash
set -euo pipefail
task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
task_prefix=${AUTO_MONITOR_INSTALL_PREFIX:-$HOME/.local}
if [[ ${1:-} == --help ]]; then
    printf '%s\n' '用法：AUTO_MONITOR_INSTALL_PREFIX=目录 tools/install-native.sh' '复制原生 CLI、Web 和已有 Tauri 便携包，不启动服务。'
    exit 0
fi
if (($#)); then printf '未知参数：%s\n' "$1" >&2; exit 2; fi
cargo build --locked --offline --manifest-path "$task_project/Cargo.toml" -p auto-monitor-cli -p auto-monitor-web
install -d "$task_prefix/bin" "$task_prefix/share/auto-monitor"
for task_name in auto-monitor-cli auto-monitor-web; do
    install -m 755 "$task_project/target/debug/$task_name" "$task_prefix/bin/$task_name"
done
task_portable="$task_project/dist/native/linux-x86_64/AutoMonitor-x86_64.run"
if [[ -f "$task_portable" ]]; then install -m 755 "$task_portable" "$task_prefix/bin/auto-monitor-desktop"; fi
install -m 644 "$task_project/deploy/auto-monitor-native.service" "$task_prefix/share/auto-monitor/auto-monitor-native.service"
printf '已安装至 %s/bin；服务文件位于 %s/share/auto-monitor/auto-monitor-native.service\n' "$task_prefix" "$task_prefix"
