#!/usr/bin/env bash
set -euo pipefail
task_project=/home/skn/code/auto_moniter
task_evidence=/tmp/decision-entry-native
mkdir -p "$task_evidence/project" "$task_evidence/config" "$task_evidence/cache" "$task_evidence/data"
git -C "$task_evidence/project" init -b main
git -C "$task_evidence/project" -c user.name=Test -c user.email=test@localhost commit --allow-empty -m '准备原生需求入口验收'
python3 - <<'PY'
from pathlib import Path
import json
root=Path('/tmp/decision-entry-native')
role={'program':'/usr/bin/true','provider':'adapter','args':['{context}','{report}']}
(root/'task.json').write_text(json.dumps({'name':'原生需求与审批入口','agent':{'cwd':str(root/'project'),'task_type':'documentation','requirement':'核对补充决定入口，本次不执行角色','worker':role,'reviewer':role}},ensure_ascii=False))
PY
if [[ ! -f "$task_evidence/state/native-tasks/task-1.json" ]]; then
"$task_project/target/debug/auto-monitor-cli" tasks create --data-dir "$task_evidence/state" --file "$task_evidence/task.json" > "$task_evidence/created.json"
fi
export AUTO_MONITOR_ENTRY_EVIDENCE="$task_evidence" XDG_CONFIG_HOME="$task_evidence/config" XDG_CACHE_HOME="$task_evidence/cache" XDG_DATA_HOME="$task_evidence/data" LIBGL_ALWAYS_SOFTWARE=1
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' sh -c '
set -eu
root="$AUTO_MONITOR_ENTRY_EVIDENCE"
/home/skn/code/auto_moniter/dist/native/linux-x86_64/auto-monitor-desktop --data-dir "$root/state" > "$root/app.log" 2>&1 &
pid=$!
trap '\''kill "$pid" 2>/dev/null || true'\'' EXIT
window=$(timeout 25 xdotool search --sync --onlyvisible --name "^Auto Monitor$" | head -n 1)
xdotool windowfocus "$window"
sleep 8
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$root/entry.png"
xdotool mousemove 407 20 click 1
sleep 1
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$root/requirements.png"
xdotool mousemove 440 215 click 1
sleep 1
ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1280x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$root/approval.png"
printf "window=%s\n" "$window" > "$root/result.txt"
'
