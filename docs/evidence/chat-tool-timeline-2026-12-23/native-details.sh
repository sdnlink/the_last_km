#!/bin/bash
set -eu
root=/tmp/am-chat-timeline/native
export XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data" XDG_CACHE_HOME="$root/cache"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' bash -c '
 /home/skn/code/auto_moniter/dist/native/linux-x86_64/auto-monitor-desktop --data-dir /tmp/am-chat-timeline/native/tasks > /tmp/am-chat-timeline/native/app.log 2>&1 &
 app=$!;trap "kill $app 2>/dev/null || true" EXIT
 sleep 12
 win=$(xdotool search --onlyvisible --pid "$app" | head -1);xdotool windowfocus "$win"
 xdotool mousemove 115 448 click 1
 sleep 3
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-timeline/native/initial.png
 xdotool mousemove 740 320 click --repeat 24 --delay 15 4
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-timeline/native/top.png
 xdotool mousemove 500 438 click 1
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-timeline/native/details.png
 xdotool mousemove 600 488 click --repeat 3 --delay 120 5
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-timeline/native/details-wheel.png
 xdotool mousemove 600 488 click 1
 xdotool key Next
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-timeline/native/details-key.png
'
