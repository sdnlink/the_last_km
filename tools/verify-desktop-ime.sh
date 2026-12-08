#!/bin/bash
set -euo pipefail
if [[ ${1:-} != --inner ]]; then
task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
export AUTO_MONITOR_VERIFY_BINARY=${AUTO_MONITOR_VERIFY_BINARY:-$task_project/dist/native/linux-x86_64/auto-monitor-desktop}
for task_command in fcitx fcitx-remote xvfb-run xdotool ffmpeg dbus-run-session; do
    command -v "$task_command" >/dev/null || { printf '缺少中文输入检查工具：%s\n' "$task_command" >&2; exit 2; }
done
probe_root=${AUTO_MONITOR_NATIVE_EVIDENCE_DIR:-$(mktemp -d /tmp/auto-monitor-ime-XXXXXX)}
export AUTO_MONITOR_IME_PROBE="$probe_root"
trap 'rm -rf -- "$AUTO_MONITOR_IME_PROBE/cache" "$AUTO_MONITOR_IME_PROBE/runtime"' EXIT
mkdir -p "$probe_root/config/fcitx" "$probe_root/data" "$probe_root/cache" "$probe_root/runtime"
chmod 700 "$probe_root/runtime"
cat > "$probe_root/config/fcitx/profile" <<'PROFILE'
[Profile]
IMName=pinyin
EnabledIMList=fcitx-keyboard-us:True,pinyin:True
PROFILE
export XDG_CONFIG_HOME="$probe_root/config" XDG_DATA_HOME="$probe_root/data" XDG_CACHE_HOME="$probe_root/cache" XDG_RUNTIME_DIR="$probe_root/runtime"
export GTK_IM_MODULE=fcitx XMODIFIERS=@im=fcitx GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1
printf '%s\n' "$probe_root"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' bash "$0" --inner
printf '中文输入及任务创建验收通过：%s\n' "$probe_root"
exit 0
fi
probe_root=$AUTO_MONITOR_IME_PROBE
fcitx -D -s 0 > "$probe_root/fcitx.log" 2>&1 &
ime_pid=$!
"$AUTO_MONITOR_VERIFY_BINARY" --data-dir "$probe_root/state" > "$probe_root/app.log" 2>&1 &
app_pid=$!
trap 'kill "$app_pid" "$ime_pid" 2>/dev/null || true' EXIT
window=$(timeout 25 xdotool search --sync --onlyvisible --name "^Auto Monitor$" | head -n1)
sleep 5
xdotool windowfocus "$window"
xdotool key --clearmodifiers ctrl+k
sleep 1
fcitx-remote -s pinyin
fcitx-remote -o
sleep 1
xdotool type --clearmodifiers --delay 180 nihao
sleep 1
xdotool key space
sleep 1
fcitx-remote -c
xdotool key Tab Home Return Tab
xdotool type --clearmodifiers module
xdotool key Tab
xdotool type --clearmodifiers /usr/bin/printf
xdotool key Tab
xdotool type --clearmodifiers /tmp
xdotool key Tab ctrl+a
xdotool type --clearmodifiers '["ime verified"]'
xdotool key Tab Tab Tab Tab Tab Tab Return
sleep 3
grep -q '"name":"你好"' "$probe_root/state/native-tasks/task-1.json"
xdotool key --clearmodifiers ctrl+Return
for attempt in $(seq 1 15); do
    grep -q '"status":"Succeeded"' "$probe_root/state/native-tasks/task-1.json" && break
    sleep 1
done
grep -q '"status":"Succeeded"' "$probe_root/state/native-tasks/task-1.json"
grep -q "ime verified" "$probe_root/state/native-logs/task-1/module-1/1.stdout"
printf "input_method=fcitx\ncomposition=pinyin\nname=你好\ncreate=passed\nrun=passed\n" > "$probe_root/result.txt"
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y "$probe_root/ime.png"
