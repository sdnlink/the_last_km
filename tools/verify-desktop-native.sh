#!/usr/bin/env bash
set -euo pipefail
task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
task_binary=${AUTO_MONITOR_VERIFY_BINARY:-$task_project/dist/native/linux-x86_64/auto-monitor-desktop}
task_evidence=${AUTO_MONITOR_NATIVE_EVIDENCE_DIR:-$(mktemp -d /tmp/auto-monitor-native-window-XXXXXX)}
mkdir -p "$task_evidence/config" "$task_evidence/data"
task_runtime_cache=$(mktemp -d "$task_evidence/runtime-cache-XXXXXX")
trap 'rm -rf -- "$task_runtime_cache"' EXIT
sha256sum "$task_binary" > "$task_evidence/binary.sha256"
task_state=$(mktemp -d "$task_evidence/tasks-XXXXXX")
export AUTO_MONITOR_VERIFY_BINARY="$task_binary" AUTO_MONITOR_NATIVE_EVIDENCE_DIR="$task_evidence"
export AUTO_MONITOR_VERIFY_STATE="$task_state"
export XDG_CACHE_HOME="$task_runtime_cache" XDG_CONFIG_HOME="$task_evidence/config" XDG_DATA_HOME="$task_evidence/data"
# Software rendering is limited to the virtual display. The product does not
# disable the WebKit process sandbox, and this check does not use a container.
export LIBGL_ALWAYS_SOFTWARE=1
for task_command in xvfb-run xdotool ffmpeg dbus-run-session; do
    command -v "$task_command" >/dev/null || { printf '缺少窗口检查工具：%s\n' "$task_command" >&2; exit 2; }
done
getconf GNU_LIBC_VERSION > "$task_evidence/host-glibc.txt"
"$task_binary" --help > "$task_evidence/help.txt"
readelf --version-info "$task_binary" > "$task_evidence/entry-symbols.txt"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' sh -c '
    set -eu
    task_evidence="$AUTO_MONITOR_NATIVE_EVIDENCE_DIR"
    task_state="$AUTO_MONITOR_VERIFY_STATE"
    env -u WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS PATH="${AUTO_MONITOR_VERIFY_PATH:-$PATH}" \
        "$AUTO_MONITOR_VERIFY_BINARY" --data-dir "$task_state" > "$task_evidence/app.log" 2>&1 &
    task_pid=$!
    trap '\''kill "$task_pid" 2>/dev/null || true'\'' EXIT
    task_window=$(timeout 25 xdotool search --sync --onlyvisible --name "^Auto Monitor$" | head -n 1)
    test -n "$task_window"
    sleep 6
    xdotool windowfocus "$task_window"
    xdotool key --clearmodifiers ctrl+k
    sleep 1
    xdotool type --clearmodifiers "Native direct check"
    xdotool key Tab Home Return Tab
    xdotool type --clearmodifiers "Local output"
    xdotool key Tab
    xdotool type --clearmodifiers /usr/bin/printf
    xdotool key Tab
    xdotool type --clearmodifiers /tmp
    xdotool key Tab ctrl+a
    xdotool type --clearmodifiers '\''["native direct verified\n"]'\''
    # Cross the module actions and the collapsed supervision/retention sections,
    # then submit through the actual Create button.
    xdotool key Tab Tab Tab Tab Tab Tab Return
    task_ready=0
    while [ ! -f "$task_state/native-tasks/task-1.json" ] && [ "$task_ready" -lt 15 ]; do
        sleep 1
        task_ready=$((task_ready+1))
    done
    test -f "$task_state/native-tasks/task-1.json"
    sleep 1
    xdotool key --clearmodifiers ctrl+Return
    task_ready=0
    while ! grep -q '\''"status":"Succeeded"'\'' "$task_state/native-tasks/task-1.json" && [ "$task_ready" -lt 15 ]; do
        sleep 1
        task_ready=$((task_ready+1))
    done
    grep -q '\''"status":"Succeeded"'\'' "$task_state/native-tasks/task-1.json"
    grep -q "native direct verified" "$task_state/native-logs/task-1/module-1/1.stdout"
    sleep 2
    ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_evidence/executed-task.png"
    printf "window=%s\nstate=%s\ncreate_task=passed\nstart_task=passed\nstdout=passed\n" "$task_window" "$task_state" > "$task_evidence/result.txt"
'
printf '原生窗口验收通过：%s\n' "$task_evidence"
