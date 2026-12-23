import subprocess,pathlib,json,re
root=pathlib.Path('/tmp/am-chat-observability'); llvm=pathlib.Path('/tmp/am-first-party-rust-20261221/llvm/bin')
subprocess.run([str(llvm/'llvm-profdata'),'merge','-sparse',*[str(p) for p in (root/'profiles-delivery').glob('*.profraw')],'-o',str(root/'delivery.profdata')],check=True)
deps=pathlib.Path('/tmp/auto-monitor-handoff-coverage.H9fWZi/target/debug/deps'); bins=[max([p for p in deps.glob(name+'-*') if p.is_file() and p.stat().st_mode&0o111],key=lambda p:p.stat().st_mtime) for name in ['auto_monitor_core','agent_workflow']]
with (root/'delivery.lcov').open('w') as out:subprocess.run([str(llvm/'llvm-cov'),'export','--format=lcov','--instr-profile='+str(root/'delivery.profdata'),str(bins[0]),'-object',str(bins[1])],stdout=out,check=True)
records={}
for rec in (root/'delivery.lcov').read_text().split('end_of_record'):
 m=re.search(r'^SF:(.*)',rec,re.M)
 if m:
  values=records.setdefault(m[1],{})
  for a,b in re.findall(r'^DA:(\d+),(\d+)',rec,re.M): values[int(a)]=max(values.get(int(a),0),int(b))
result={}
for file in subprocess.check_output(['git','diff','--name-only'],text=True).splitlines():
 if not file.startswith('crates/auto-monitor-core/src/') or not file.endswith('.rs'):continue
 changed=set();line=0
 for row in subprocess.check_output(['git','diff','-U0','--',file],text=True).splitlines():
  if row.startswith('@@'):line=int(re.search(r'\+(\d+)',row)[1])
  elif row.startswith('+') and not row.startswith('+++'):changed.add(line);line+=1
  elif not row.startswith('-'):line+=1
 src=pathlib.Path(file).read_text().splitlines();limit=next((i+1 for i,s in enumerate(src) if s.strip().startswith('#[cfg(') and 'test' in s and i+1<len(src) and src[i+1].strip().startswith('mod ')),len(src)+1);data=records.get(str(pathlib.Path.cwd()/file),{});measured={n for n in changed if n<limit and n in data};missing=sorted(n for n in measured if data[n]==0)
 result[file]={'measured':len(measured),'covered':len(measured)-len(missing),'missing':missing}
(root/'rust-changed-delivery.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result,indent=2))
