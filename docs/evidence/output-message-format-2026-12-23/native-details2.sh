#!/bin/bash
set -eu
root=/tmp/am-output-format-recovery/native
export XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data" XDG_CACHE_HOME="$root/cache"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' bash -c '
 /home/skn/code/auto_moniter/dist/native/linux-x86_64/auto-monitor-desktop --data-dir /tmp/am-output-format-recovery/native/tasks > /tmp/am-output-format-recovery/native/app.log 2>&1 &
 app=$!;trap "kill $app 2>/dev/null || true" EXIT
 sleep 15
 win=$(xdotool search --onlyvisible --pid "$app" | head -1);xdotool windowfocus "$win"
 xdotool mousemove 120 360 click 1
 sleep 2
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-output-format-recovery/native/initial.png
 xdotool mousemove 760 350 click --repeat 30 --delay 12 4
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-output-format-recovery/native/top.png
 xdotool mousemove 920 125 click 1
 xdotool mousemove 430 208 click 1
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-output-format-recovery/native/details2.png
 xdotool mousemove 620 355 click --repeat 4 --delay 120 5
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-output-format-recovery/native/details2-wheel.png
 xdotool mousemove 620 355 click 1
 xdotool key Next
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-output-format-recovery/native/details2-key.png
'
