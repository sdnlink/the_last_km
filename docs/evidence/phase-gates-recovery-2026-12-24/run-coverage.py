import json,pathlib,subprocess,os
r=pathlib.Path(os.environ.get('AM_GATE_EVIDENCE_ROOT','/tmp/am-gate-recovery-fix'))
artifacts={}
for line in (r/'coverage-artifacts-current.jsonl').read_text().splitlines():
 try:d=json.loads(line)
 except:continue
 if d.get('executable') and d.get('profile',{}).get('test'):artifacts[d['target']['name']]=d['executable']
(r/'binaries.json').write_text(json.dumps(artifacts,indent=2))
env=dict(os.environ,LLVM_PROFILE_FILE=str(r/'profiles/test-%p-%m.profraw'))
cases=[('auto_monitor_core',[]),('agent_workflow',['unmanaged_referee_escalates']),('agent_workflow',['exhausted_assignment_']),('development_sequence',[]),('structured_workflow',['refactor_checks_green_baseline']),('structured_workflow',['feature_uses_frozen']),('structured_workflow',['exhausted_code_attempts']),('structured_workflow',['managed_plan_lock'])]
results=[]
for n,(name,filters) in enumerate(cases):
 log=r/f'coverage-{n}-{name}.log'
 with log.open('w') as out:p=subprocess.run([artifacts[name],*filters,'--test-threads=2'],stdout=out,stderr=subprocess.STDOUT,env=env)
 results.append({'binary':name,'filters':filters,'exit_code':p.returncode,'log':str(log)})
 (r/'coverage-tests.json').write_text(json.dumps(results,indent=2))
 print(name,filters,p.returncode,flush=True)
