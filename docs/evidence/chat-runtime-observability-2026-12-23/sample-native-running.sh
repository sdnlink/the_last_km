#!/bin/bash
set -eu
root=/tmp/am-chat-observability/x11-running
mkdir -p "$root"
export XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data" XDG_CACHE_HOME="$root/cache"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' bash -c '
 dist=/home/skn/code/auto_moniter/dist/native/linux-x86_64
 "$dist/auto-monitor-desktop" --data-dir /tmp/am-chat-observability/x11-running/task-data > /tmp/am-chat-observability/x11-running/window.log 2>&1 &
 app=$!
 trap "kill $app 2>/dev/null || true" EXIT
 sleep 7
 xdotool key --clearmodifiers ctrl+Return
 sleep 2
 python3 /tmp/am-chat-observability/sample-x11.py > /tmp/am-chat-observability/x11-running/cpu.json
 xdotool search --onlyvisible --pid "$app" > /tmp/am-chat-observability/x11-running/windows.txt || true
'
