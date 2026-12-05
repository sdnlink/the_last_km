#!/usr/bin/env bash
set -euo pipefail
task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
if [[ ${1:-} == --help || ${1:-} == -h ]]; then
    printf '%s\n' '用法：tools/run-desktop.sh [桌面程序参数...]' '直接运行原生图形程序，不使用 Docker。'
    exit 0
fi
if [[ ${1:-} == --container ]]; then
    printf '%s\n' '容器运行方式已移除，请直接运行 tools/run-desktop.sh。' >&2
    exit 2
fi
task_platform=$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)
task_binary="$task_project/dist/native/$task_platform/auto-monitor-desktop"
task_portable="$task_project/dist/native/$task_platform/AutoMonitor-x86_64.run"
if [[ -x "$task_portable" && "$task_portable" -nt "$task_project/dist/native/$task_platform/libexec/auto-monitor-desktop-core" ]]; then
    exec "$task_portable" "$@"
fi
if [[ ! -x "$task_binary" ]]; then
    printf '尚未生成图形程序：%s\n请先运行 tools/build-desktop.sh。\n' "$task_binary" >&2
    exit 2
fi
exec "$task_binary" "$@"
