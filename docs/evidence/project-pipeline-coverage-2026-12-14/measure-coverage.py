import collections,hashlib,json,re,subprocess
from pathlib import Path
root=Path.cwd();out=Path('/tmp/am-resume-coverage/fixed')
llvm=next(Path('/tmp/am-rust-llvm-197').rglob('llvm-profdata')).parent
objects=json.loads((out/'objects.json').read_text())
profiles=sorted((out/'profiles').glob('*.profraw'))
merge=subprocess.run([llvm/'llvm-profdata','merge','--failure-mode=all','-sparse','-o',out/'merged.profdata',*profiles],capture_output=True,text=True,check=True)
command=[llvm/'llvm-cov','export','--format=lcov','--instr-profile='+str(out/'merged.profdata'),*[]]
for i,obj in enumerate(objects.values()):
 if i:command.append('--object')
 command.append(obj)
r=subprocess.run(command,capture_output=True,text=True,check=True)
(out/'current.lcov').write_text(r.stdout)
changed=collections.defaultdict(set);file=None
base='92aaf28b3ba77318e674ba3a4ea78820a786c4c9'
patch=subprocess.check_output(['git','diff',base,'--unified=0','--','crates/auto-monitor-core/src','crates/auto-monitor-cli/src'],text=True)
for line in patch.splitlines():
 if line.startswith('+++ b/'):file=line[6:]
 elif file and line.startswith('@@ '):
  m=re.search(r'\+(\d+)(?:,(\d+))? @@',line);start,count=m.groups()
  changed[file].update(range(int(start),int(start)+int(count if count is not None else 1)))
counts=collections.defaultdict(dict);file=None
for line in r.stdout.splitlines():
 if line.startswith('SF:'):
  p=Path(line[3:]);file=str(p.relative_to(root)) if p.is_relative_to(root) else str(p)
 elif file in changed and line.startswith('DA:'):
  n,c,*_=line[3:].split(',');n=int(n);counts[file][n]=max(counts[file].get(n,0),int(c))
files={}
for file,lines in changed.items():
 source=Path(file).read_text().splitlines()
 end=next((i+1 for i,s in enumerate(source) if s.strip()=='#[cfg(test)]' and i+1<len(source) and source[i+1].strip()=='mod tests {'),len(source)+1)
 data={n:c for n,c in counts[file].items() if n in lines and n<end}
 if data:files[file]={'measured':len(data),'hit':sum(c>0 for c in data.values()),'missing':[n for n,c in data.items() if not c],'counts':data}
summary={'baseline':base,'scope':'Rust 核心与 CLI 自流水线基线以来增改生产行（含后续角色交接），仅计 LLVM DA 行，排除测试模块。','hit':sum(v['hit'] for v in files.values()),'measured':sum(v['measured'] for v in files.values()),'files':files,'merge_diagnostics':merge.stderr,'export_diagnostics':r.stderr,'objects':{p:hashlib.sha256(Path(p).read_bytes()).hexdigest() for p in objects.values()}}
(out/'diff-coverage.json').write_text(json.dumps(summary,ensure_ascii=False,indent=2)+'\n')
print(summary['hit'],summary['measured'])
for f,v in files.items():
 if v['missing']:
  print(f,v['missing'])
