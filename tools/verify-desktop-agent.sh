#!/usr/bin/env bash
# Controlled native role fixture, actual Tauri IPC and Git; no remote model calls.
set -euo pipefail
task_project=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
task_binary=${AUTO_MONITOR_VERIFY_BINARY:-$task_project/dist/native/linux-x86_64/AutoMonitor-x86_64.run}
task_wait_recovery=${AUTO_MONITOR_NATIVE_WAIT_RECOVERY:-0}
task_acceptance=${AUTO_MONITOR_NATIVE_ACCEPTANCE:-0}
task_scan_ui=${AUTO_MONITOR_NATIVE_SCAN_UI:-0}
task_supervision=${AUTO_MONITOR_NATIVE_SUPERVISION:-0}
task_metering=${AUTO_MONITOR_NATIVE_METERING:-0}
task_resources=${AUTO_MONITOR_NATIVE_RESOURCES:-0}
task_preview=${AUTO_MONITOR_NATIVE_PREVIEW:-0}
task_live_inputs=${AUTO_MONITOR_NATIVE_LIVE_INPUTS:-0}
task_management=${AUTO_MONITOR_NATIVE_TASK_MANAGEMENT:-0}
task_settings=${AUTO_MONITOR_NATIVE_PROVIDER_SETTINGS:-0}
task_execution=${AUTO_MONITOR_NATIVE_EXECUTION_SETTINGS:-0}
task_history=${AUTO_MONITOR_NATIVE_HISTORY_UI:-0}
task_evidence=${AUTO_MONITOR_NATIVE_EVIDENCE_DIR:-$(mktemp -d /tmp/auto-monitor-native-agent-window-XXXXXX)}
mkdir -p "$task_evidence/project" "$task_evidence/api" "$task_evidence/state"
task_runtime_cache=$(mktemp -d "$task_evidence/runtime-cache-XXXXXX")
trap 'rm -rf -- "$task_runtime_cache"' EXIT
sha256sum "$task_binary" > "$task_evidence/binary.sha256"
python3 "$task_project/tools/cargo.py" build --locked --offline --manifest-path "$task_project/Cargo.toml" -p auto-monitor-cli
python3 "$task_project/tools/cargo.py" test --locked --offline --manifest-path "$task_project/Cargo.toml" -p auto-monitor-core --test agent_workflow --no-run --message-format=json > "$task_evidence/build.jsonl"
task_fixture=$(python3 - "$task_evidence/build.jsonl" <<'PY'
import json,sys
for line in open(sys.argv[1]):
    value=json.loads(line)
    if value.get('executable') and value.get('target',{}).get('name')=='agent_workflow':
        print(value['executable'])
PY
)
git -C "$task_evidence/project" init -b main
git -C "$task_evidence/project" config user.name '原生桌面测试'
git -C "$task_evidence/project" config user.email test@localhost
printf 'original\n' > "$task_evidence/project/README.md"
if [[ "$task_preview" == 1 ]]; then
    test -d "${AUTO_MONITOR_REAL_VITE_ROOT:?设置已安装 Vite 的测试目录}/node_modules/vite"
    printf '%s\n' 'node_modules' > "$task_evidence/project/.gitignore"
    printf '%s\n' '{"type":"module","devDependencies":{"vite":"6"}}' > "$task_evidence/project/package.json"
    printf '%s\n' '<h1>Loading preview</h1><script type="module" src="/main.ts"></script>' > "$task_evidence/project/index.html"
    printf '%s\n' 'const title: string="Native Vite ready";document.querySelector("h1").textContent=title;' > "$task_evidence/project/main.ts"
    ln -s "$AUTO_MONITOR_REAL_VITE_ROOT/node_modules" "$task_evidence/project/node_modules"
    git -C "$task_evidence/project" add .gitignore package.json index.html main.ts
fi
if [[ "$task_scan_ui" == 1 ]]; then
    printf '%s\n' 'require("node:fs").writeFileSync("scan-executed", "must not run during discovery");' > "$task_evidence/project/test_native_scan.cjs"
fi
git -C "$task_evidence/project" add README.md
if [[ "$task_scan_ui" == 1 ]]; then git -C "$task_evidence/project" add test_native_scan.cjs; fi
git -C "$task_evidence/project" commit -m '初始化桌面验收项目'
git -C "$task_evidence/api" init -b master
git -C "$task_evidence/api" config user.name '原生桌面测试'
git -C "$task_evidence/api" config user.email test@localhost
printf 'original\n' > "$task_evidence/api/README.md"
git -C "$task_evidence/api" add README.md
git -C "$task_evidence/api" commit -m '初始化接口验收仓库'
python3 - "$task_evidence" "$task_fixture" "$task_wait_recovery" "$task_acceptance" "$task_metering" "$task_resources" "$task_live_inputs" <<'PY'
import json,pathlib,sys
root=pathlib.Path(sys.argv[1])
role={'program':sys.argv[2],'provider':'adapter','args':['--ignored','--exact','role_child','--nocapture','--quiet','--','{context}','{report}']}
task={'name':'Native agent delivery','agent':{'requirement':'multi-repository：交付接口与客户端完整业务并独立审核后合回各原分支','cwd':str(root/'project'),'repositories':{'api':str(root/'api')},'worker':role,'reviewer':role,'referee':role,'auto_merge':True}}
if sys.argv[7]=='1': task['agent']['requirement']+=' live-input-block'
if sys.argv[3]=='1':
    task['agent']['requirement']='multi-repository wait-plan-config：等待配置修复后自动完成接口与客户端交付'
if sys.argv[4]=='1':
    task['agent']['requirement']='multi-repository multi-module：交付接口与客户端两个业务模块并逐条验收'
    task['agent']['checks']={'actual-content':'role_child content assertion'}
    task['agent']['modules']=[
        {'id':'data','title':'数据模块','acceptance':['数据正确','接口可读取'],'checks':['actual-content']},
        {'id':'client','title':'客户端','acceptance':['使用接口结果'],'depends_on':['data'],'checks':['actual-content']},
    ]
    task['agent']['requirements']=[
        {'id':'r-data','text':'接口交付','module_ids':['data'],'evidence_paths':['app.txt']},
        {'id':'r-client','text':'客户端关联接口','module_ids':['data','client'],'evidence_paths':['client.txt']},
    ]
if sys.argv[5]=='1':
    task['agent']['requirement']+=' metered-usage'
    task['agent']['max_tokens']=10000
    task['agent']['max_cost_usd']=10
if sys.argv[6]=='1':
    task['agent']['file_size_mb']=16
    task['agent']['max_history_mb']=16
    task['agent']['max_shared_cache_mb']=64
(root/'input.json').write_text(json.dumps(task,ensure_ascii=False))
PY
"$task_project/target/debug/auto-monitor-cli" tasks create --data-dir "$task_evidence/state" --file "$task_evidence/input.json" > "$task_evidence/created.json"
if [[ "$task_wait_recovery" == 1 ]]; then
    if "$task_project/target/debug/auto-monitor-cli" tasks run --data-dir "$task_evidence/state" --task task-1 > "$task_evidence/initial-wait.log" 2>&1; then
        printf '%s\n' '等待场景在配置修复前意外完成。' >&2
        exit 1
    fi
    "$task_project/target/debug/auto-monitor-cli" tasks detail --data-dir "$task_evidence/state" --task task-1 > "$task_evidence/initial-wait.json"
    python3 - "$task_evidence" <<'PY'
import json,pathlib,sys
root=pathlib.Path(sys.argv[1]);detail=json.loads((root/'initial-wait.json').read_text())
state=detail['workflow']
assert state['calls']==1
assert detail['checkpoint']['phase']=='waiting'
role=state['config']['reviewer'];role['model']='after-config'
(root/'roles.json').write_text(json.dumps({'reviewer':role}))
PY
    "$task_project/target/debug/auto-monitor-cli" tasks roles --data-dir "$task_evidence/state" --task task-1 --file "$task_evidence/roles.json" > "$task_evidence/config-repaired.json"
fi
if [[ "$task_scan_ui" == 1 ]]; then
    cat > "$task_evidence/clipboard.py" <<'CLIPBOARD'
import sys,gi
gi.require_version("Gtk","3.0")
from gi.repository import Gtk,Gdk,GLib
Gtk.init(None)
Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).set_text(sys.argv[1],-1)
GLib.timeout_add(4000,Gtk.main_quit)
Gtk.main()
CLIPBOARD
fi
export AUTO_MONITOR_AGENT_EVIDENCE="$task_evidence" AUTO_MONITOR_AGENT_BINARY="$task_binary" AUTO_MONITOR_AGENT_CLI="$task_project/target/debug/auto-monitor-cli"
export AUTO_MONITOR_NATIVE_WAIT_RECOVERY="$task_wait_recovery"
export AUTO_MONITOR_NATIVE_SCAN_UI="$task_scan_ui"
if [[ "$task_supervision" == 1 ]]; then
    python3 "$task_project/tools/cargo.py" test --locked --offline --manifest-path "$task_project/Cargo.toml" -p auto-monitor-core --test native_supervision --no-run --message-format=json > "$task_evidence/supervision-build.jsonl"
    python3 - "$task_evidence" <<'SUPERVISION'
import json,pathlib,shlex,os,sys
root=pathlib.Path(sys.argv[1]);fixture=None
for line in (root/'supervision-build.jsonl').read_text().splitlines():
    row=json.loads(line)
    if row.get('executable') and row.get('target',{}).get('name')=='native_supervision':fixture=row['executable']
assert fixture
wrapper=root/'paseo-fixture'
wrapper.write_text('#!/bin/sh\nreport="$PWD/reply-$$.json"\n'+shlex.quote(fixture)+' --ignored --exact paseo_child --quiet --nocapture -- "$report" "$@" > "$PWD/paseo-child.log" 2>&1\nstatus=$?\nif [ "$status" -ne 0 ]; then exit "$status"; fi\ncat "$report"\n')
wrapper.chmod(0o755)
(root/'state/agent-settings.json').write_text(json.dumps({'agents':{'paseo':{'executable':str(wrapper)}}}))
SUPERVISION
fi
if [[ "$task_settings" == 1 ]]; then
    python3 - "$task_evidence" <<'SETTINGS'
import json,pathlib,sys
root=pathlib.Path(sys.argv[1]);program=root/'settings-agent'
program.write_text('#!/bin/sh\nif [ "$1" = --version ]; then echo "settings-agent 1.0"; else echo "[]"; fi\n');program.chmod(0o755)
profiles={name:{'executable':str(program)} for name in ('codex','claude','grok','gemini','cursor','antigravity','copilot','kimi','hermes','codebuddy','glm','deepseek','paseo')}
profiles['codex'].update(model='native-before-edit',endpoint='https://settings.example/v1',auth_mode='api_key',api_key='synthetic-native-settings-key',private_extension='keep-native-field')
profiles['kimi'].update(model='native-kimi',endpoint='https://kimi.example/v1',auth_mode='api_key',provider_type='anthropic',api_key='synthetic-native-kimi-key')
(root/'state/agent-settings.json').write_text(json.dumps({'agents':profiles}))
(root/'settings-before.json').write_text(json.dumps({'agents':profiles}))
SETTINGS
    cat > "$task_evidence/verify-settings.py" <<'VERIFY_SETTINGS'
import json,pathlib,sys,time
root=pathlib.Path(sys.argv[1]);before=json.loads((root/'settings-before.json').read_text())
for _ in range(150):
    saved=json.loads((root/'state/agent-settings.json').read_text())
    if saved['agents']['codex'].get('model')=='native-after-edit': break
    time.sleep(.1)
else: raise AssertionError('原生窗口未保存模型修改')
before['agents']['codex']['model']='native-after-edit'
assert saved['agents']==before['agents'], '修改模型时意外改变其他配置或密钥'
VERIFY_SETTINGS
fi
export AUTO_MONITOR_NATIVE_PROVIDER_SETTINGS="$task_settings"
export AUTO_MONITOR_NATIVE_EXECUTION_SETTINGS="$task_execution"
export AUTO_MONITOR_NATIVE_HISTORY_UI="$task_history"
export AUTO_MONITOR_NATIVE_SUPERVISION="$task_supervision" AUTO_MONITOR_NATIVE_RESOURCES="$task_resources"
export AUTO_MONITOR_NATIVE_PREVIEW="$task_preview"
export AUTO_MONITOR_NATIVE_LIVE_INPUTS="$task_live_inputs"
export AUTO_MONITOR_NATIVE_TASK_MANAGEMENT="$task_management"
if [[ "$task_preview" == 1 ]]; then
    cat > "$task_evidence/verify-preview.py" <<'PREVIEW'
import json,pathlib,sys,time,urllib.request
root=pathlib.Path(sys.argv[1]);mode=sys.argv[2]
record=root/'state/native-previews/task-1/state.json'
for _ in range(200):
    try: state=json.loads(record.read_text())
    except (OSError,ValueError): state={}
    if state.get('status')==('ready' if mode=='ready' else 'idle'): break
    time.sleep(.1)
else: raise AssertionError(state)
if mode=='ready':
    url=state['url'];(root/'preview-url.txt').write_text(url)
    module=urllib.request.urlopen(url+'main.ts',timeout=5).read().decode()
    assert 'Native Vite ready' in module and 'title: string' not in module
    (root/'preview-module.js').write_text(module)
else:
    url=(root/'preview-url.txt').read_text()
    try: urllib.request.urlopen(url,timeout=2)
    except OSError: pass
    else: raise AssertionError('停止后预览端口仍可访问')
    caches=list((root/'project/target/auto-monitor-shared').glob('*/vite-cache'))
    assert caches and all(not (p.parent/'source').exists() for p in caches)
    with (root/'result.txt').open('a') as output:
        output.write('native_vite_preview=passed\nnative_preview_stop_cleanup=passed\n')
PREVIEW
fi
if [[ "$task_live_inputs" == 1 ]]; then
    cat > "$task_evidence/verify-live-inputs.py" <<'INPUTS'
import json,pathlib,sys
root=pathlib.Path(sys.argv[1]);run=root/'state/native-runs/task-1'
inbox=json.loads((run/'input-inbox.json').read_text());workflow=json.loads((run/'workflow.json').read_text())
if sys.argv[2]=='saved':
    assert len(inbox['messages'])==1
    assert inbox['messages'][0]['text']=='Native window direction: preserve delivered behavior'
    assert workflow['calls']==3 and workflow['last_input_id']==0
    assert json.loads((root/'state/native-tasks/task-1.json').read_text())['task']['status']=='Running'
else:
    assert workflow['last_input_id']==1
    assert workflow['config']['requirement'].count('Native window direction: preserve delivered behavior')==1
    assert not inbox['messages']
    assert any(row['kind']=='candidate' and row.get('call')==3 for row in workflow['deliveries'])
INPUTS
fi
if [[ "$task_execution" == 1 ]]; then
    cat > "$task_evidence/verify-doctor.py" <<'DOCTOR'
import json,pathlib,sys,gi
gi.require_version('Gtk','3.0')
from gi.repository import Gtk,Gdk
root=pathlib.Path(sys.argv[1]);Gtk.init(None)
text=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).wait_for_text() or ''
(root/'native-doctor-selection.txt').write_text(text)
assert 'Git' in text and 'Node.js' in text and '未实测' in text and '存在性不代表' in text and str(root/'state') in text, text
assert 'synthetic-native-settings-key' not in text
result=json.loads((root/'native-doctor.json').read_text())
assert result['processes_started']==result['model_calls']==0
assert len(result['roles'])==3 and result['project']==str(root/'project')
with (root/'result.txt').open('a') as output:
    output.write('native_offline_doctor=passed\nnative_doctor_window=passed\n')
DOCTOR
fi
if [[ "$task_history" == 1 ]]; then
    cat > "$task_evidence/verify-history.py" <<'HISTORY'
import json,pathlib,sys
root=pathlib.Path(sys.argv[1]);progress=json.loads((root/'native-business-progress.json').read_text());rows=progress['assignments']
assert len(rows)==3 and all(row['status']=='available' and row['accepted_at'] for row in rows)
if sys.argv[2]=='prepare':
    (root/'git-selection.json').write_text(json.dumps({'delivery_id':rows[0]['delivery_id']}))
else:
    import gi
    gi.require_version('Gtk','3.0')
    from gi.repository import Gtk,Gdk
    Gtk.init(None)
    import time
    text=''
    for _ in range(10):
        text=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).wait_for_text() or ''
        if 'Git 交付详情' in text: break
        time.sleep(.1)
    (root/'native-git-selection.txt').write_text(text)
    record=json.loads((root/'native-git-record.json').read_text())
    assert record['audit']['status']=='verified' and record['audit']['content']['reviewer']['action']=='accept'
    assert 'Git 交付详情' in text and 'Worker' in text and 'Reviewer' in text and '已校验' in text and record['commit'] in text, text
    assert record['present_in_source'] and record['delivery_id']==rows[0]['delivery_id']
    with (root/'result.txt').open('a') as output:
        output.write('native_business_history=passed\nnative_git_details=passed\nnative_immutable_conclusions=passed\ninstalled_readonly_history=passed\n')
HISTORY
fi
export XDG_CACHE_HOME="$task_runtime_cache" LIBGL_ALWAYS_SOFTWARE=1
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' sh -c '
    set -eu
    task_root="$AUTO_MONITOR_AGENT_EVIDENCE"
    "$AUTO_MONITOR_AGENT_BINARY" --data-dir "$task_root/state" > "$task_root/app.log" 2>&1 &
    task_pid=$!
    trap '\''kill "$task_pid" 2>/dev/null || true'\'' EXIT
    task_window=$(timeout 25 xdotool search --sync --onlyvisible --name "Auto Monitor$" | head -n 1)
    test -n "$task_window"
    sleep 5
    xdotool windowfocus "$task_window"
    if [ "$AUTO_MONITOR_NATIVE_WAIT_RECOVERY" != 1 ]; then
        # A visible WebKit window can precede the initial task snapshot.
        task_input_ready=0
        while grep -q '\''"status":"Pending"'\'' "$task_root/state/native-tasks/task-1.json" && [ "$task_input_ready" -lt 20 ]; do
            xdotool key --window "$task_window" ctrl+Return
            sleep 1; task_input_ready=$((task_input_ready+1))
        done
    fi
    if [ "$AUTO_MONITOR_NATIVE_LIVE_INPUTS" = 1 ]; then
        task_ready=0
        while [ ! -f "$task_root/state/native-runs/task-1/turns/000003/live-input-ready" ] && [ "$task_ready" -lt 20 ]; do
            sleep 1; task_ready=$((task_ready+1))
        done
        test -f "$task_root/state/native-runs/task-1/turns/000003/live-input-ready"
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 900
        xdotool mousemove --window "$task_window" 750 560 click --repeat 3 --delay 200 5
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-inputs-before.png"
        xdotool mousemove --window "$task_window" 350 516 click 1
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-inputs-form.png"
        xdotool key Tab
        xdotool type --clearmodifiers "Native window direction: preserve delivered behavior"
        xdotool key Tab Tab Tab Return
        task_saved=0
        while [ ! -f "$task_root/state/native-runs/task-1/input-inbox.json" ] && [ "$task_saved" -lt 8 ]; do
            sleep 1; task_saved=$((task_saved+1))
        done
        /usr/bin/python3 "$task_root/verify-live-inputs.py" "$task_root" saved
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-inputs-saved.png"
        touch "$task_root/state/native-runs/task-1/turns/000003/live-input-release"
    fi
    task_ready=0
    while ! grep -q '\''"status":"Succeeded"'\'' "$task_root/state/native-tasks/task-1.json" && [ "$task_ready" -lt 30 ]; do
        sleep 1; task_ready=$((task_ready+1))
    done
    grep -q '\''"status":"Succeeded"'\'' "$task_root/state/native-tasks/task-1.json"
    test "$(cat "$task_root/project/app.txt")" = delivered
    test "$(cat "$task_root/api/app.txt")" = delivered
    test "$(cat "$task_root/project/client.txt")" = "uses delivered API"
    git -C "$task_root/api" log --oneline > "$task_root/api-git.log"
    grep -q "交付原生任务" "$task_root/api-git.log"
    git -C "$task_root/project" log --oneline > "$task_root/git.log"
    grep -q "交付原生任务" "$task_root/git.log"
    sleep 2
    ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/agent-delivery.png"
    printf "tauri_ipc=passed\nrole_loop=passed\nreview_isolation=passed\ngit_delivery=passed\nmulti_repository_delivery=passed\nremote_model_calls=0\n" > "$task_root/result.txt"
    if [ "$AUTO_MONITOR_NATIVE_LIVE_INPUTS" = 1 ]; then
        /usr/bin/python3 "$task_root/verify-live-inputs.py" "$task_root" applied
        printf "native_running_input=passed\nnative_input_candidate_preserved=passed\n" >> "$task_root/result.txt"
    fi
    if [ "$AUTO_MONITOR_NATIVE_WAIT_RECOVERY" = 1 ]; then
        printf "automatic_wait_recovery=passed\nmanual_start_clicks=0\n" >> "$task_root/result.txt"
    fi
    task_before_watch=$(sha256sum "$task_root/state/native-tasks/task-1.json")
    DISPLAY= "$AUTO_MONITOR_AGENT_BINARY" watch --data-dir "$task_root/state" --task task-1 --iterations 1 > "$task_root/native-watch.json"
    test "$task_before_watch" = "$(sha256sum "$task_root/state/native-tasks/task-1.json")"
    printf "installed_readonly_watch=passed\n" >> "$task_root/result.txt"
    if [ "$AUTO_MONITOR_NATIVE_HISTORY_UI" = 1 ]; then
        "$AUTO_MONITOR_AGENT_CLI" tasks business-progress --data-dir "$task_root/state" --task task-1 > "$task_root/native-business-progress.json"
        sha256sum "$task_root/state/native-runs/task-1/workflow.json" > "$task_root/workflow-before-history.sha256"
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 900
        xdotool mousemove --window "$task_window" 350 720 click 1
        sleep 2
        xdotool mousemove --window "$task_window" 750 700 click --repeat 6 --delay 70 5
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-history-form.png"
        /usr/bin/python3 "$task_root/verify-history.py" "$task_root" prepare
        "$AUTO_MONITOR_AGENT_CLI" tasks git-record --data-dir "$task_root/state" --task task-1 --file "$task_root/git-selection.json" > "$task_root/native-git-record.json"
        xdotool mousemove --window "$task_window" 490 375 click 1
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-git-detail.png"
        xdotool windowfocus "$task_window"
        xdotool mousemove --window "$task_window" 300 170 click 1
        xdotool key --clearmodifiers ctrl+a
        sleep .2
        xdotool key --clearmodifiers ctrl+c
        sleep .3
        /usr/bin/python3 "$task_root/verify-history.py" "$task_root" window
        xdotool key Escape
        sha256sum -c "$task_root/workflow-before-history.sha256"
    fi
    if [ "$AUTO_MONITOR_NATIVE_PROVIDER_SETTINGS" = 1 ]; then
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 900
        xdotool mousemove --window "$task_window" 90 157 click 1
        sleep 3
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-settings-form.png"
        xdotool windowfocus "$task_window"
        xdotool mousemove --window "$task_window" 420 410 click 1
        xdotool key ctrl+a
        xdotool type --clearmodifiers "native-after-edit"
        sleep 1
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-settings-edited.png"
        xdotool key Return
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-settings-save-result.png"
        /usr/bin/python3 "$task_root/verify-settings.py" "$task_root"
        sleep 2
        xdotool key Escape
        sleep 1
        xdotool mousemove --window "$task_window" 90 157 click 1
        sleep 3
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-settings-reopened.png"
        /usr/bin/python3 "$task_root/verify-settings.py" "$task_root"
        xdotool key Escape
        printf "native_provider_settings=passed\nprovider_other_fields_preserved=passed\n" >> "$task_root/result.txt"
    fi
    if [ "$AUTO_MONITOR_NATIVE_EXECUTION_SETTINGS" = 1 ]; then
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 900
        DISPLAY= "$AUTO_MONITOR_AGENT_BINARY" doctor --data-dir "$task_root/state" --task task-1 > "$task_root/native-doctor.json"
        xdotool mousemove --window "$task_window" 90 157 click 1
        sleep 2
        xdotool mousemove --window "$task_window" 700 700 click --repeat 18 --delay 70 5
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-doctor-before.png"
        xdotool mousemove --window "$task_window" 210 790 click 1
        sleep 1
        xdotool mousemove --window "$task_window" 700 700 click --repeat 12 --delay 70 5
        sleep 1
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-doctor-form.png"
        xdotool mousemove --window "$task_window" 230 770 click 1
        sleep 2
        xdotool mousemove --window "$task_window" 700 700 click --repeat 20 --delay 70 5
        sleep 1
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-doctor-result.png"
        xdotool key ctrl+a ctrl+c
        /usr/bin/python3 "$task_root/verify-doctor.py" "$task_root"
        xdotool key Escape
    fi
    if [ "$AUTO_MONITOR_NATIVE_TASK_MANAGEMENT" = 1 ]; then
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 900
        xdotool mousemove --window "$task_window" 750 700 click --repeat 30 --delay 60 5
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-management-before.png"
        sha256sum "$task_root/state/native-runs/task-1/workflow.json" > "$task_root/workflow-before-archive.sha256"
        xdotool mousemove --window "$task_window" 350 821 click 1
        xdotool key Tab Return
        task_archived=0
        while [ ! -f "$task_root/state/native-archive/task-1.json" ] && [ "$task_archived" -lt 10 ]; do
            sleep 1; task_archived=$((task_archived+1))
        done
        test -f "$task_root/state/native-archive/task-1.json"
        test ! -f "$task_root/state/native-tasks/task-1.json"
        sha256sum -c "$task_root/workflow-before-archive.sha256"
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-archives.png"
        xdotool mousemove --window "$task_window" 947 183 click 1
        task_restored=0
        while [ ! -f "$task_root/state/native-tasks/task-1.json" ] && [ "$task_restored" -lt 10 ]; do
            sleep 1; task_restored=$((task_restored+1))
        done
        test -f "$task_root/state/native-tasks/task-1.json"
        test ! -f "$task_root/state/native-archive/task-1.json"
        sha256sum -c "$task_root/workflow-before-archive.sha256"
        grep -q '\''"status":"Succeeded"'\'' "$task_root/state/native-tasks/task-1.json"
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-restored.png"
        printf "native_archive_restore=passed\narchive_workflow_unchanged=passed\n" >> "$task_root/result.txt"
    fi
    if [ "$AUTO_MONITOR_NATIVE_PREVIEW" = 1 ]; then
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 900
        xdotool mousemove --window "$task_window" 750 560 click --repeat 3 --delay 200 5
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-preview-before.png"
        # Coordinates are recorded for the fixed native viewport; HTTP browser tests
        # cover the same actions with semantic selectors at wide and narrow sizes.
        xdotool mousemove --window "$task_window" 350 324 click 1
        sleep 2
        xdotool mousemove --window "$task_window" 750 700 click --repeat 3 --delay 200 5
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-preview-form.png"
        xdotool key Tab Tab Tab Tab Tab Return
        /usr/bin/python3 "$task_root/verify-preview.py" "$task_root" ready
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-preview-ready.png"
        xdotool mousemove --window "$task_window" 774 537 click 1
        /usr/bin/python3 "$task_root/verify-preview.py" "$task_root" stopped
        sleep 1
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-preview-stopped.png"
    fi
    if [ "$AUTO_MONITOR_NATIVE_RESOURCES" = 1 ]; then
        "$AUTO_MONITOR_AGENT_CLI" tasks resource-usage --data-dir "$task_root/state" --task task-1 > "$task_root/cli-resource-usage.json"
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 900
        xdotool mousemove --window "$task_window" 350 550 click 1
        sleep 1
        xdotool mousemove --window "$task_window" 350 595 click 1
        sleep 4
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-resources.png"
    fi
    if [ "$AUTO_MONITOR_NATIVE_SUPERVISION" = 1 ]; then
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 900
        xdotool mousemove --window "$task_window" 75 110 click 1
        sleep 2
        xdotool mousemove --window "$task_window" 450 328 click 1
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/supervision-form.png"
        xdotool key --repeat 4 --delay 100 Tab
        xdotool key Return
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x900 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-supervision.png"
        test -s "$task_root/state/mock-schedules.json"
    fi
    if [ "$AUTO_MONITOR_NATIVE_SCAN_UI" = 1 ]; then
        # Fixed 1040x720 native WebKit viewport; browser checks use semantic selectors.
        xdotool windowmove "$task_window" 0 0
        xdotool windowsize "$task_window" 1040 720
        xdotool key --window "$task_window" ctrl+k
        sleep 1
        xdotool key Tab Home Down Tab
        sleep 2
        xdotool mousemove --window "$task_window" 919 150
        xdotool mousedown 1
        sleep .3
        xdotool mousemove --window "$task_window" 919 300
        sleep .3
        xdotool mouseup 1
        sleep 2
        /usr/bin/python3 "$task_root/clipboard.py" "$task_root/project" > "$task_root/clipboard.log" 2>&1 &
        task_clipboard=$!
        sleep .5
        xdotool mousemove --window "$task_window" 400 274 click 1
        xdotool key ctrl+v
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/scan-project-input.png"
        wait "$task_clipboard"
        xdotool mousemove --window "$task_window" 919 300
        xdotool mousedown 1
        sleep .3
        xdotool mousemove --window "$task_window" 919 617
        sleep .3
        xdotool mouseup 1
        sleep 2
        xdotool mousemove --window "$task_window" 195 395 click 1
        sleep 3
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-scan-options.png"
        xdotool mousemove --window "$task_window" 164 543 click 1
        sleep 1
        xdotool mousemove --window "$task_window" 310 395 click 1
        sleep 2
        ffmpeg -hide_banner -loglevel error -f x11grab -video_size 1040x720 -i "$DISPLAY+0,0" -frames:v 1 -y "$task_root/native-check-preflight.png"
        test ! -e "$task_root/project/scan-executed"
        test "$(find "$task_root/state/native-tasks" -maxdepth 1 -name "*.json" | wc -l)" -eq 1
        printf "native_scan_preflight_screenshot=native-check-preflight.png\nscan_executed_tests=0\n" >> "$task_root/result.txt"
    fi
'
python3 - "$task_evidence" "$task_supervision" "$task_binary" "$task_metering" "$task_resources" <<'WATCH'
import json,pathlib,sys
root=pathlib.Path(sys.argv[1]);rows=json.loads((root/'native-watch.json').read_text());assert len(rows)==1 and rows[0]['id']=='task-1' and rows[0]['status']=='Succeeded'
if sys.argv[5]=='1':
    workflow=rows[0]['workflow']
    assert workflow['file_size_mb']==16 and workflow['max_history_mb']==16
    assert workflow['resource_usage']['history']['complete']
    assert workflow['resource_usage']['history']['bytes']>0
    assert json.loads((root/'cli-resource-usage.json').read_text())['history']['complete']
    context=json.loads((root/'state/native-runs/task-1/turns/000003/context.json').read_text())
    execution=json.loads((root/'state/native-runs/task-1/turns/000003/execution.json').read_text())
    assert context['resource_limits']['file_size_mb']==execution['file_size_mb']==16
    with (root/'result.txt').open('a') as output:output.write('native_resource_limits=passed\nshared_storage_observation=passed\n')
if sys.argv[4]=='1':
    workflow=rows[0]['workflow'];meter=workflow['provider_usage']
    assert meter['tokens']==workflow['calls']*12 and meter['cost_usd']==round(workflow['calls']*.02,8)
    assert meter['accounted_calls']==workflow['calls'] and meter['unknown_token_turns']==meter['unknown_cost_turns']==0
    assert workflow['max_tokens']==10000 and workflow['max_cost_usd']==10
    with (root/'result.txt').open('a') as output:output.write('native_usage_accounting=passed\n')
if sys.argv[2]=='1':
    schedules=json.loads((root/'state/mock-schedules.json').read_text());assert len(schedules)==1
    prompt=schedules[0]['prompt'];command=prompt.splitlines()[1]
    assert str(pathlib.Path(sys.argv[3]).resolve()) in command and 'watch --data-dir' in command
    assert 'target/desktop-local' not in command and '/auto-monitor/native/' not in command and '/.cache/' not in command
    with (root/'result.txt').open('a') as output:output.write('native_supervision_binding=passed\n')
WATCH
if [[ "$task_acceptance" == 1 ]]; then
    python3 - "$task_evidence" <<'PY'
import json,pathlib,sys
root=pathlib.Path(sys.argv[1]);manifest=json.loads((root/'state/native-runs/task-1/delivery-manifest.json').read_text())
for field in ('modules','requirements'):
    assert len(manifest['acceptance'][field])==2
    assert all(item['status']=='accepted' and item['deliveries'] for item in manifest['acceptance'][field])
with (root/'result.txt').open('a') as output:
    output.write('multi_module_acceptance=passed\nrequirement_evidence=passed\n')
PY
fi
printf '原生 AI 桌面闭环验收通过：%s\n' "$task_evidence"
