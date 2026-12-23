from pathlib import Path
import shutil,json,hashlib,subprocess
root=Path('/tmp/am-process-error-tail');dest=Path('docs/evidence/unified-execution-2026-12-23');dest.mkdir(exist_ok=True)
for p in root.iterdir():
 if p.is_file() and p.suffix in ('.log','.txt','.json','.mjs','.sh','.py'):shutil.copy2(p,dest/p.name)
for name in ['native','native-bundle']:
 for p in (root/name).glob('*.png'):
  out=dest/name;out.mkdir(exist_ok=True);shutil.copy2(p,out/p.name)
 for p in (root/name).glob('*.log'):
  out=dest/name;out.mkdir(exist_ok=True);shutil.copy2(p,out/p.name)
for p in (root/'screenshots').glob('*.png'):
 out=dest/'screenshots';out.mkdir(exist_ok=True);shutil.copy2(p,out/p.name)
shutil.copy2(root/'standalone/help.log',dest/'standalone-help.log')
shutil.copy2(root/'standalone/host-glibc.txt',dest/'host-glibc.txt')
shutil.make_archive(str(dest/'v8-final'),'gztar',root/'v8-final')
files=['web/workspace-ui.js','web/supervision-ui.js','web/style.css','web/tests/unified-execution.spec.mjs','web/tests/unified-chat-runtime.spec.mjs','web/tests/unified-chat-rendering.spec.mjs']
candidate={'base':subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip(),'files':{p:hashlib.sha256(Path(p).read_bytes()).hexdigest() for p in files}}
(dest/'candidate.json').write_text(json.dumps(candidate,indent=2))
manifest={str(p.relative_to(dest)):hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(dest.rglob('*')) if p.is_file() and p.name!='manifest.json'}
(dest/'manifest.json').write_text(json.dumps(manifest,indent=2))
