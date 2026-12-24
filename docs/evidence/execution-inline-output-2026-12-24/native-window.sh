#!/usr/bin/env bash
set -euo pipefail
task_root=/tmp/task-context-pointer-evidence/native
/home/skn/code/auto_moniter/dist/native/linux-x86_64/auto-monitor-desktop --data-dir "$task_root/tasks" > "$task_root/app.log" 2>&1 &
task_pid=$!
trap 'kill "$task_pid" 2>/dev/null || true' EXIT
task_window=$(timeout 30 xdotool search --sync --onlyvisible --pid "$task_pid" | head -n 1)
xdotool windowfocus "$task_window"
sleep 7
xdotool key --clearmodifiers ctrl+Return
for task_try in $(seq 1 20); do
 if python3 -c 'import json;assert json.load(open("/tmp/task-context-pointer-evidence/native/tasks/native-tasks/task-1.json"))["task"]["status"]=="Succeeded"' 2>/dev/null; then break; fi
 sleep 1
done
python3 -c 'import json;assert json.load(open("/tmp/task-context-pointer-evidence/native/tasks/native-tasks/task-1.json"))["task"]["status"]=="Succeeded"'
sleep 2
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/output.png"
xdotool mousemove --window "$task_window" 90 450 click 3
sleep 2
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/menu.png"
xdotool key Escape
printf 'native_command=passed
window=%s
menu_pointer=90,450
' "$task_window" > "$task_root/result.txt"
