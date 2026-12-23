import json,pathlib,subprocess,re
root=pathlib.Path('/tmp/am-chat-observability');samples=[]
for p in (root/'v8-final').glob('*.json'):samples+=json.loads(p.read_text())
result={}
for name in ['app.js','layout.js','supervision-ui.js','workspace-ui.js','task-management-ui.js']:
 file='web/'+name;src=pathlib.Path(file).read_text();rows=src.splitlines(True);offsets=[];offset=0
 for row in rows:offsets.append((offset,offset+len(row)));offset+=len(row)
 changed=set();line=0
 for row in subprocess.check_output(['git','diff','-U0','--',file],text=True).splitlines():
  if row.startswith('@@'):line=int(re.search(r'\+(\d+)',row)[1])
  elif row.startswith('+') and not row.startswith('+++'):changed.add(line);line+=1
  elif not row.startswith('-'):line+=1
 measured=set();hit=set()
 for sample in samples:
  if not sample['url'].endswith('/'+name) or sample['source']!=src:continue
  for n in changed:
   row=rows[n-1]
   if not row.strip() or row.lstrip().startswith('//'):continue
   start,end=offsets[n-1];points=[start+len(row)-len(row.lstrip())]
   for point in points:
    candidates=[r for f in sample['functions'] for r in f['ranges'] if r['startOffset']<=point<r['endOffset']]
    if candidates:
     measured.add(n)
     if min(candidates,key=lambda r:r['endOffset']-r['startOffset'])['count']>0:hit.add(n)
 result[file]={'measured':len(measured),'covered':len(measured&hit),'missing':sorted(measured-hit)}
(root/'js-changed-lines.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result,indent=2))
