"""Run the instrumented native tests recorded by Cargo JSON output.

Build first as documented in README.md beside this script.
"""
import hashlib,json,os,shutil,subprocess,sys,uuid
from pathlib import Path
root=Path.cwd(); evidence=root/'docs/evidence/development-sequence-2026-12-16'
base=Path('/tmp/development-stage-coverage'); (base/'bin').mkdir(parents=True,exist_ok=True);(base/'profiles').mkdir(exist_ok=True)
profiles=base/'profiles'/uuid.uuid4().hex;profiles.mkdir()
objects={}
for line in Path('/tmp/development-sequence-coverage-build.jsonl').read_text().splitlines():
 try: item=json.loads(line)
 except ValueError: continue
 if item.get('reason')=='compiler-artifact' and item.get('executable'):
  name=item['target']['name'];target=base/'bin'/name;shutil.copy2(item['executable'],target);objects[name]=str(target)
sources=['crates/auto-monitor-core/src/development_sequence.rs','crates/auto-monitor-core/src/agent_workflow.rs','crates/auto-monitor-core/src/agent_turn.rs','crates/auto-monitor-core/src/agent_report_correction.rs','crates/auto-monitor-core/src/agent_delivery.rs','crates/auto-monitor-core/src/agent_verification.rs','crates/auto-monitor-core/src/planning.rs','crates/auto-monitor-core/src/supervisor.rs','crates/auto-monitor-core/src/workflow_contract.rs','crates/auto-monitor-core/src/lib.rs']
inputs={'scope':'本轮Rust生产文件相对992f225的新增和修改可执行行；planning.rs排除预存integration_check_ids和after_accept修改；protocol.rs与pipeline_policy.rs均属预存修改不计入', 'source_root':str(root),'baseline_repository':str(Path(sys.argv[1]).resolve()) if len(sys.argv)>1 else str(root),'sources':{name:hashlib.sha256((root/name).read_bytes()).hexdigest() for name in sources},'profile_directory':str(profiles),'objects':objects,'binary_hashes':{name:hashlib.sha256(Path(binary).read_bytes()).hexdigest() for name,binary in objects.items()},'profile_pids':{},'results':{}}
for name,binary in objects.items():
 with (evidence/f'native-{name}.log').open('w') as log:
  env={**os.environ,'LLVM_PROFILE_FILE':str(profiles/'%m-%p.profraw')}
  proc=subprocess.Popen([binary,'--test-threads=4'],stdout=log,stderr=subprocess.STDOUT,env=env)
  inputs['profile_pids'][name]=proc.pid
  inputs['results'][name]=proc.wait()
(evidence/'rust-inputs.json').write_text(json.dumps(inputs,ensure_ascii=False,indent=2)+'\n')
print(json.dumps(inputs['results']))
raise SystemExit(any(inputs['results'].values()))
