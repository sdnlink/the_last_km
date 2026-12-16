import collections, hashlib, json, re, subprocess
from pathlib import Path
root=Path.cwd()
out=root/'docs/evidence/conveyor-followup-2026-12-16'
inputs=json.loads((out/'measurement-inputs.json').read_text())
llvm=Path('/tmp/auto-monitor-codex-coverage/llvm-tools-1.97.1-x86_64-unknown-linux-gnu/llvm-tools-preview/lib/rustlib/x86_64-unknown-linux-gnu/bin')
profiles=sorted(Path('/tmp/conveyor-followup-coverage/release-profiles').glob('*-2.profraw'))
subprocess.run([str(llvm/'llvm-profdata'),'merge','-sparse','-o','/tmp/conveyor-followup-coverage/merged.profdata',*map(str,profiles)],check=True,capture_output=True)
command=[str(llvm/'llvm-cov'),'export','--format=lcov','--instr-profile=/tmp/conveyor-followup-coverage/merged.profdata']
for index,binary in enumerate(inputs['objects'].values()):
 if index: command.append('--object')
 command.append(binary)
result=subprocess.run(command,check=True,capture_output=True,text=True)
Path('/tmp/conveyor-followup-coverage/current.lcov').write_text(result.stdout)
patch=(out/'source.patch').read_text()
changed=collections.defaultdict(set)
file=None
for line in patch.splitlines():
 if line.startswith('+++ b/'): file=line[6:]
 elif file and line.startswith('@@ '):
  match=re.search(r'\+(\d+)(?:,(\d+))? @@',line)
  start,count=match.groups()
  changed[file].update(range(int(start),int(start)+int(count or 1)))
counts=collections.defaultdict(dict)
file=None
for line in result.stdout.splitlines():
 if line.startswith('SF:'):
  source=Path(line[3:])
  file=str(source)[len(str(root))+1:] if str(source).startswith(str(root)+'/') else str(source)
 elif file in changed and line.startswith('DA:'):
  number,count,*_=line[3:].split(',')
  number,count=int(number),int(count)
  counts[file][number]=max(counts[file].get(number,0),count)
files={}
for file,lines in changed.items():
 source=Path(file).read_text().splitlines()
 boundary=next((i+1 for i,s in enumerate(source) if s.strip()=='#[cfg(test)]' and i+1<len(source) and source[i+1].strip()=='mod tests {'),len(source)+1)
 data={n:c for n,c in counts[file].items() if n in lines and n<boundary and n not in inputs.get('excluded_preexisting_lines',{}).get(file,[])}
 files[file]={'measured':len(data),'hit':sum(c>0 for c in data.values()),'missing':[n for n,c in data.items() if c==0],'counts':data}
summary={'scope':inputs['scope'],'measured':sum(row['measured'] for row in files.values()),'hit':sum(row['hit'] for row in files.values()),'files':files,'diagnostics':result.stderr,'sources_unchanged':all(hashlib.sha256(Path(name).read_bytes()).hexdigest()==digest for name,digest in inputs['sources'].items()),'binaries_unchanged':all(hashlib.sha256(Path(inputs['objects'][name]).read_bytes()).hexdigest()==digest for name,digest in inputs['binary_hashes'].items()),'profile_count':len(profiles),'profile_scope':'各执行沙箱中测试主进程 PID 2 的原始数据，测量协调器生产源码；不使用故障注入子进程的损坏或中断数据','profile_hashes':{str(path):hashlib.sha256(path.read_bytes()).hexdigest() for path in profiles},'llvm_profdata_sha256':hashlib.sha256((llvm/'llvm-profdata').read_bytes()).hexdigest(),'llvm_cov_sha256':hashlib.sha256((llvm/'llvm-cov').read_bytes()).hexdigest()}
(out/'diff-coverage.json').write_text(json.dumps(summary,ensure_ascii=False,indent=2)+'\n')
print(summary['hit'],summary['measured'])
for file,row in files.items():
 if row['missing']:print(file,row['missing'])
