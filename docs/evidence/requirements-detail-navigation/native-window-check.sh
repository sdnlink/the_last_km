#!/usr/bin/env bash
set -euo pipefail
task_evidence=/tmp/requirements-pages-native
mkdir -p "$task_evidence/config" "$task_evidence/cache" "$task_evidence/data"
export AUTO_MONITOR_DELIVERY_EVIDENCE="$task_evidence" XDG_CONFIG_HOME="$task_evidence/config" XDG_CACHE_HOME="$task_evidence/cache" XDG_DATA_HOME="$task_evidence/data" LIBGL_ALWAYS_SOFTWARE=1
getconf GNU_LIBC_VERSION > "$task_evidence/host-glibc.txt"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' sh -c '
set -eu
root="$AUTO_MONITOR_DELIVERY_EVIDENCE"
/home/skn/code/auto_moniter/dist/native/linux-x86_64/auto-monitor-desktop --data-dir "$root/state" > "$root/app.log" 2>&1 &
pid=$!
trap '\''kill "$pid" 2>/dev/null || true'\'' EXIT
window=$(timeout 25 xdotool search --sync --onlyvisible --name "^Auto Monitor$" | head -n 1)
xdotool windowfocus "$window"
sleep 6
xdotool mousemove 450 20 click 1
xdotool windowsize "$window" 1180 860
sleep 2
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$root/delivery.png"
xdotool mousemove 440 20 click 1
sleep 2
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$root/requirements.png"
xdotool mousemove 490 452 click 1
sleep 1
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$root/queue-detail.png"
xdotool mousemove 370 80 click 1
sleep 1
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$root/requirements-return.png"
printf "window=%s\n" "$window" > "$root/window-result.txt"
'
