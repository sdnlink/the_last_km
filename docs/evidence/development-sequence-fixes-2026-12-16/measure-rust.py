"""Measure this change against fixed sources and recorded native test binaries."""
import collections
import difflib
import hashlib
import json
from pathlib import Path
import re
import subprocess

root = Path.cwd()
out = root/'docs/evidence/development-sequence-fixes-2026-12-16'
inputs = json.loads((out/'rust-inputs.json').read_text())
measured_root = Path(inputs['source_root'])
assert all(hashlib.sha256((root/name).read_bytes()).hexdigest() == digest for name,digest in inputs['sources'].items())
assert all(hashlib.sha256(Path(inputs['objects'][name]).read_bytes()).hexdigest() == digest for name,digest in inputs['binary_hashes'].items())
llvm = Path('/tmp/auto-monitor-codex-coverage/llvm-tools-1.97.1-x86_64-unknown-linux-gnu/llvm-tools-preview/lib/rustlib/x86_64-unknown-linux-gnu/bin')
base = Path('/tmp/development-fixes-coverage')
profiles = sorted(path for path in Path(inputs['profile_directory']).glob('*.profraw') if any(path.name.endswith(f'-{pid}.profraw') for pid in inputs['profile_pids'].values()))
assert profiles
subprocess.run([str(llvm/'llvm-profdata'),'merge','-sparse','-o',str(base/'merged.profdata'),*map(str,profiles)],check=True,capture_output=True)
command=[str(llvm/'llvm-cov'),'export','--format=lcov','--instr-profile='+str(base/'merged.profdata')]
for index,binary in enumerate(inputs['objects'].values()):
    if index: command.append('--object')
    command.append(binary)
result = subprocess.run(command,check=True,capture_output=True,text=True)
(base/'current.lcov').write_text(result.stdout)
changed=collections.defaultdict(set)
patches=[]
for name in inputs['sources']:
    path=root/name
    after=path.read_text()
    previous=subprocess.run(['git','-C',inputs.get('baseline_repository',str(root)),'show',f'4f04b70:{name}'],capture_output=True,text=True)
    before=previous.stdout if previous.returncode==0 else ''
    patch=list(difflib.unified_diff(before.splitlines(keepends=True),after.splitlines(keepends=True),fromfile='a/'+name,tofile='b/'+name,n=0))
    patches.extend(patch)
    for line in patch:
        if line.startswith('@@ '):
            start,count=re.search(r'\+(\d+)(?:,(\d+))? @@',line).groups()
            changed[name].update(range(int(start),int(start)+int(count or 1)))
(out/'rust-source.patch').write_text(''.join(patches))
counts=collections.defaultdict(dict)
name=None
for line in result.stdout.splitlines():
    if line.startswith('SF:'):
        path=Path(line[3:]); name=str(path.relative_to(measured_root)) if path.is_relative_to(measured_root) else str(path)
    elif name in changed and line.startswith('DA:'):
        number,count,*_=line[3:].split(',');number,count=int(number),int(count)
        counts[name][number]=max(count,counts[name].get(number,0))
files={}
for name,lines in changed.items():
    measured={number:count for number,count in counts[name].items() if number in lines}
    files[name]={'measured':len(measured),'hit':sum(count>0 for count in measured.values()),
                 'missing':[number for number,count in measured.items() if count==0],'counts':measured}
summary={'scope':inputs['scope'],'files':files,'measured':sum(row['measured'] for row in files.values()),
         'hit':sum(row['hit'] for row in files.values()),'diagnostics':result.stderr,
         'profiles':{str(path):hashlib.sha256(path.read_bytes()).hexdigest() for path in profiles},
         'llvm_tools':{name:hashlib.sha256((llvm/name).read_bytes()).hexdigest() for name in ['llvm-cov','llvm-profdata']}}
(out/'rust-coverage.json').write_text(json.dumps(summary,ensure_ascii=False,indent=2)+'\n')
assert summary['measured'] > 0, 'LLVM coverage did not map to the bound production sources'
print(f"Changed Rust lines: {summary['hit']}/{summary['measured']}")
for name,row in files.items():
    if row['missing']: print(name,row['missing'])
raise SystemExit(summary['hit'] != summary['measured'])
