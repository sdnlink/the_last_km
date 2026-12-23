#!/bin/bash
set -eu
root=/tmp/am-blocker-visibility/native
mkdir -p "$root"
export XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data" XDG_CACHE_HOME="$root/cache"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' bash -c '
 /home/skn/code/auto_moniter/dist/native/linux-x86_64/auto-monitor-desktop --data-dir /tmp/am-blocker-visibility/native-data > /tmp/am-blocker-visibility/native/app.log 2>&1 &
 app=$!;trap "kill $app 2>/dev/null || true" EXIT
 sleep 7
 win=$(xdotool search --onlyvisible --pid "$app" | head -1);xdotool windowfocus "$win"
 xdotool mousemove 760 350 click --repeat 100 --delay 12 4
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-blocker-visibility/native/top.png
 xdotool mousemove 760 400 click --repeat 8 --delay 80 5
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-blocker-visibility/native/down.png
 xdotool click --repeat 8 --delay 80 4
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-blocker-visibility/native/up.png
 xdotool mousemove 600 210 click --repeat 30 --delay 40 5
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-blocker-visibility/native/error-wheel.png
'
