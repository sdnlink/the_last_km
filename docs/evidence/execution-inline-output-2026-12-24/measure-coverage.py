import json,re,subprocess,hashlib
from pathlib import Path
root=Path('/home/skn/code/auto_moniter')
files=['web/app.js','web/workspace-ui.js','web/supervision-ui.js']
samples=[]
for p in Path('/tmp/task-context-pointer-evidence/coverage').glob('*.json'):
    for s in json.loads(p.read_text()):
        if s.get('url','').split('/')[-1] in [Path(f).name for f in files]: samples.append((p.name,s))
report={}
for file in files:
    source=(root/file).read_text();lines=source.splitlines(keepends=True)
    diff=subprocess.check_output(['git','diff','--unified=0','--',file],cwd=root,text=True)
    added=[];line=0
    for text in diff.splitlines():
        if text.startswith('@@'): line=int(re.search(r'\+(\d+)',text).group(1))
        elif text.startswith('+++'): continue
        elif text.startswith('+'): added.append(line);line+=1
        elif not text.startswith('-'): line+=1
    matches=[(name,s) for name,s in samples if s['url'].split('/')[-1]==Path(file).name and s.get('source')==source]
    entries=[]
    for n in added:
        text=lines[n-1];stripped=text.strip()
        if not stripped or stripped.startswith('//') or re.fullmatch(r'[{}();,]+',stripped) or stripped.startswith('} finally'): continue
        offset=len((''.join(lines[:n-1])+text[:len(text)-len(text.lstrip())]).encode('utf-16-le'))//2
        hits=[]
        for name,s in matches:
            ranges=[r for fn in s['functions'] for r in fn['ranges'] if r['startOffset']<=offset<r['endOffset']]
            if ranges and min(ranges,key=lambda r:r['endOffset']-r['startOffset'])['count']>0: hits.append(name)
        entries.append(dict(line=n,hit=bool(hits),samples=hits,source=text.strip()))
    report[file]=dict(sha256=hashlib.sha256(source.encode()).hexdigest(),measured=len(entries),hit=sum(e['hit'] for e in entries),uncovered=[e for e in entries if not e['hit']],lines=entries)
Path('/tmp/task-context-pointer-evidence/changed-line-coverage.json').write_text(json.dumps(report,ensure_ascii=False,indent=2))
for f,r in report.items():print(f,r['hit'],r['measured'],r['uncovered'])
