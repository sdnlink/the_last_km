import pathlib,json,subprocess,re
import os
r=pathlib.Path(os.environ.get('AM_GATE_EVIDENCE_ROOT','/tmp/am-gate-recovery-fix'));root=pathlib.Path.cwd();llvm=pathlib.Path(os.environ.get('AM_GATE_LLVM_BIN','/tmp/am-first-party-rust-20261221/llvm/bin'))
bins=json.loads((r/'binaries.json').read_text());profiles=list((r/'profiles').glob('test-*.profraw'));print('profiles',len(profiles))
subprocess.run([str(llvm/'llvm-profdata'),'merge','-sparse',*[str(p) for p in profiles],'-o',str(r/'merged.profdata')],check=True)
cmd=[str(llvm/'llvm-cov'),'export','--format=lcov','--instr-profile='+str(r/'merged.profdata'),bins['auto_monitor_core']]
for name,b in bins.items():
 if name!='auto_monitor_core':cmd+=['--object',b]
with (r/'current.lcov').open('w') as f:subprocess.run(cmd,stdout=f,check=True)
records={}
for rec in (r/'current.lcov').read_text().split('end_of_record'):
 m=re.search(r'^SF:(.*)',rec,re.M)
 if m:
  data=records.setdefault(m[1],{})
  for a,b in re.findall(r'^DA:([0-9]+),([0-9]+)',rec,re.M):data[int(a)]=max(data.get(int(a),0),int(b))
files=subprocess.check_output(['git','diff','--name-only','--','crates/auto-monitor-core/src'],text=True).splitlines()+['crates/auto-monitor-core/src/agent_candidate_gates.rs']
results={}
for file in files:
 if 'tests.rs' in file:continue
 if file.endswith('agent_candidate_gates.rs'):changed=set(range(1,len(pathlib.Path(file).read_text().splitlines())+1))
 else:
  changed=set();line=0
  for row in subprocess.check_output(['git','diff','--unified=0','--',file],text=True).splitlines():
   if row.startswith('@@'):line=int(re.search(r'[+]([0-9]+)',row)[1])
   elif row.startswith('+') and not row.startswith('+++'):changed.add(line);line+=1
   elif not row.startswith('-'):line+=1
 data=records.get(str(root/file),{});mapped={i:data[i] for i in sorted(changed) if i in data and not (file.endswith('execution_configuration.rs') and i >= next(n for n,line in enumerate(pathlib.Path(file).read_text().splitlines(),1) if line == '#[cfg(test)]'))}
 results[file]={'measured':len(mapped),'hit':sum(v>0 for v in mapped.values()),'missed':[i for i,v in mapped.items() if not v],'mapped':mapped}
(r/'changed-line-coverage.json').write_text(json.dumps(results,indent=2))
print(json.dumps({k:{x:v[x] for x in ['measured','hit','missed']} for k,v in results.items()},indent=2))
