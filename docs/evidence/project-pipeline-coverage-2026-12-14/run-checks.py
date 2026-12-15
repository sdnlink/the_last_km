import hashlib,json,os,subprocess,time
from pathlib import Path
root=Path.cwd();out=Path('/tmp/am-resume-coverage/fixed');out.mkdir(exist_ok=True);(out/'profiles').mkdir(exist_ok=True)
objects={}
for manifest in ['/tmp/am-resume-fixed-build.jsonl','/tmp/am-resume-cli-build.jsonl']:
 for line in open(manifest):
  r=json.loads(line)
  if r.get('reason')=='compiler-artifact' and r.get('executable'):objects[r['target']['name']]=r['executable']
(out/'objects.json').write_text(json.dumps(objects,indent=2))
def hashes(paths):return {str(p):hashlib.sha256(Path(p).read_bytes()).hexdigest() for p in paths}
sources=sorted(root.glob('crates/auto-monitor-core/src/*.rs'))+sorted(root.glob('crates/auto-monitor-cli/src/*.rs'))
receipt={'head':subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip(),'sources_before':hashes(sources),'binaries_before':hashes(objects.values()),'runs':[]}
def run(name,args,log):
 command=[objects[name],*args];started=time.monotonic()
 with (out/log).open('w') as stream:
  r=subprocess.run(command,stdout=stream,stderr=subprocess.STDOUT,env={**os.environ,'LLVM_PROFILE_FILE':str(out/'profiles/%m-%p.profraw')})
 receipt['runs'].append({'command':command,'log':log,'exit_code':r.returncode,'seconds':round(time.monotonic()-started,3)})
 (out/'receipt.json').write_text(json.dumps(receipt,ensure_ascii=False,indent=2)+'\n')
 print(name,args,r.returncode,flush=True)
run('auto_monitor_core',['--test-threads=2'],'unit.log')
run('design_pipeline',[],'design.log')
run('structured_workflow',['--test-threads=2'],'structured.log')
for test in ['native_llvm_profiles_produce_candidate_bound_incremental_coverage','project_policy_measures_changed_code_without_a_reviewer_coverage_rule']:
 run('structured_workflow',['--ignored','--exact',test],test+'.log')
for name in ['plan_coverage','referee_routing','retry_budget','native_supervision','native_tasks']:
 run(name,['--test-threads=2'],name+'.log')
run('agent_workflow',['--test-threads=2','--skip','a_native_file_limit_failure_waits_for_configuration_instead_of_spending_referee_calls'],'workflow.log')
receipt['sources_after']=hashes(sources);receipt['binaries_after']=hashes(objects.values())
receipt['sources_unchanged']=receipt['sources_before']==receipt['sources_after'];receipt['binaries_unchanged']=receipt['binaries_before']==receipt['binaries_after']
(out/'receipt.json').write_text(json.dumps(receipt,ensure_ascii=False,indent=2)+'\n')
