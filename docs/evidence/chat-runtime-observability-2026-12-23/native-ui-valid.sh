#!/bin/bash
set -eu
root=/tmp/am-chat-observability/native-ui
mkdir -p "$root"
export XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data" XDG_CACHE_HOME="$root/cache"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' bash -c '
 /home/skn/code/auto_moniter/dist/native/linux-x86_64/auto-monitor-desktop --data-dir /tmp/am-chat-observability/native-ui/tasks-valid > /tmp/am-chat-observability/native-ui/app.log 2>&1 &
 app=$!;trap "kill $app 2>/dev/null || true" EXIT
 sleep 7
 win=$(xdotool search --onlyvisible --pid "$app" | head -1);xdotool windowfocus "$win"
 xdotool key --clearmodifiers ctrl+k
 sleep 2
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-observability/native-ui/create.png
 xdotool mousemove 10 10 click 1
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-observability/native-ui/dismissed.png
 xdotool key Escape ctrl+k
 sleep 1
 xdotool type --delay 85 --clearmodifiers "Native direct check"
 xdotool mousemove 520 235 click 1
 xdotool key Home Return
 sleep 1
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-observability/native-ui/command.png
 sleep 0.4
 xdotool key Tab
 sleep 0.4
 xdotool type --delay 85 --clearmodifiers "native module"
 sleep 0.4
 xdotool key Tab
 sleep 0.4
 xdotool type --delay 85 --clearmodifiers "/bin/pwd"
 sleep 0.4
 xdotool key Tab
 sleep 0.4
 xdotool type --delay 85 --clearmodifiers "/tmp"
 sleep 1
 xdotool mousemove 875 658 click 1
 sleep 3
 xdotool key --clearmodifiers ctrl+Return
 sleep 4
 ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y /tmp/am-chat-observability/native-ui/finished.png
'
