#!/usr/bin/env bash
set -euo pipefail
export AUTO_MONITOR_FOCUS_EVIDENCE=/tmp/staged-focus-native-long
export XDG_CONFIG_HOME="$AUTO_MONITOR_FOCUS_EVIDENCE/config" XDG_CACHE_HOME="$AUTO_MONITOR_FOCUS_EVIDENCE/cache" XDG_DATA_HOME="$AUTO_MONITOR_FOCUS_EVIDENCE/data" LIBGL_ALWAYS_SOFTWARE=1
mkdir -p "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' sh -c '
set -eu
root="$AUTO_MONITOR_FOCUS_EVIDENCE"
/home/skn/code/auto_moniter/dist/native/linux-x86_64/auto-monitor-desktop --data-dir "$root/state" --task-file "$root/task.json" --module-config "$root/commands.json" > "$root/app.log" 2>&1 &
app=$!
trap '\''kill "$app" 2>/dev/null || true'\'' EXIT
window=$(timeout 25 xdotool search --sync --onlyvisible --name "^Auto Monitor$" | head -n 1)
xdotool windowsize "$window" 1180 860
xdotool windowfocus "$window"
sleep 5
xdotool mousemove 1090 20 click 1
for attempt in $(seq 1 50); do test ! -f "$root/work/started" || break;sleep .1;done
test -f "$root/work/started"
xmessage -title "Foreground covering window" -geometry 1280x900+0+0 -buttons "Close:0" "Auto Monitor remains behind this window while its task completes." > "$root/cover.log" 2>&1 &
cover=$!
cover_window=$(timeout 10 xdotool search --sync --onlyvisible --name "^Foreground covering window$" | head -n 1)
xdotool windowraise "$cover_window"
xdotool windowfocus "$cover_window"
xdotool mousemove 1275 895
sleep 1
xdotool getwindowfocus > "$root/focus-before.txt"
ffmpeg -hide_banner -loglevel error -f x11grab -framerate 10 -video_size 1280x900 -i "$DISPLAY+0,0" -t 45 -c:v ffv1 -y "$root/covered.mkv"
test -f "$root/work/finished"
xdotool getwindowfocus > "$root/focus-after.txt"
test "$(cat "$root/focus-before.txt")" = "$cover_window"
test "$(cat "$root/focus-after.txt")" = "$cover_window"
kill "$cover"
xdotool windowraise "$window"
xdotool windowfocus "$window"
sleep 2
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$root/returned.png"
printf "app_window=%s\ncover_window=%s\nbackend_completed=true\n" "$window" "$cover_window" > "$root/result.txt"
'
ffmpeg -hide_banner -loglevel error -i "$AUTO_MONITOR_FOCUS_EVIDENCE/covered.mkv" -f framemd5 -y "$AUTO_MONITOR_FOCUS_EVIDENCE/covered.framemd5"
