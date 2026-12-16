from pathlib import Path
import subprocess,json,collections,re
root=Path('/tmp/staged-focus-coverage');llvm=next(Path('/tmp/auto-monitor-codex-coverage').rglob('llvm-profdata')).parent
subprocess.check_call([str(llvm/'llvm-profdata'),'merge','-sparse','-o',str(root/'merged.profdata')]+list(map(str,(root/'profiles').glob('*.profraw'))))
objects=[]
for name in ['auto_monitor_core','structured_workflow','role_routing']:
 candidates=[p for p in Path('/tmp/auto-monitor-codex-coverage/target/debug/deps').glob(name+'-*') if p.is_file() and p.stat().st_mode&0o111]
 if candidates:objects.append(str(max(candidates,key=lambda p:p.stat().st_mtime)))
cmd=[str(llvm/'llvm-cov'),'export','--format=lcov','--instr-profile='+str(root/'merged.profdata'),objects[0]]
for p in objects[1:]:cmd+=['--object',p]
r=subprocess.run(cmd,stdout=subprocess.PIPE,stderr=subprocess.PIPE,universal_newlines=True);(root/'lcov').write_text(r.stdout);(root/'export.log').write_text(r.stderr);counts=collections.defaultdict(dict);f=None
for line in r.stdout.splitlines():
 if line.startswith('SF:'):f=line[3:]
 elif line.startswith('DA:'):
  n,c,*_=line[3:].split(',');n=int(n);counts[f][n]=max(counts[f].get(n,0),int(c))
changed=collections.defaultdict(set);f=None
for line in subprocess.check_output(['git','diff','--unified=0','87d5f7d','--','crates/auto-monitor-core/src/agent_turn.rs','crates/auto-monitor-core/src/agent_verification.rs','crates/auto-monitor-core/src/agent_workflow.rs','crates/auto-monitor-core/src/workflow_contract.rs'],universal_newlines=True).splitlines():
 if line.startswith('+++ b/'):f=line[6:]
 elif line.startswith('@@'):
  m=re.search(r'\+(\d+)(?:,(\d+))? @@',line);start,count=m.groups();changed[f].update(range(int(start),int(start)+int(count if count is not None else 1)))
result={}
for p,lines in changed.items():
 source=Path(p).read_text().splitlines();end=len(source)+1
 data={n:c for n,c in counts[str(Path(p).resolve())].items() if n in lines and n<end}
 if data:result[p]={'hit':sum(c>0 for c in data.values()),'measured':len(data),'missing':[n for n,c in data.items() if not c]}
report={'scope':'本次 Rust 核心增改生产源码 LLVM DA 行，排除测试代码；仅运行所列定向检查，行命中不代表分支全覆盖。','files':result,'hit':sum(v['hit'] for v in result.values()),'measured':sum(v['measured'] for v in result.values()),'objects':objects}
(root/'rust-coverage.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');print(json.dumps(report,ensure_ascii=False,indent=2))
