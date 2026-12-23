from pathlib import Path
import json,hashlib,shutil,subprocess
r=Path('/tmp/am-output-format-recovery');d=Path('docs/evidence/output-message-format-2026-12-23')
for f in r.iterdir():
 if f.is_file() and f.suffix in ['.txt','.json','.log','.mjs','.sh','.py']:shutil.copy2(f,d/f.name)
for folder in ['native','screenshots']:
 (d/folder).mkdir(exist_ok=True)
 for f in (r/folder).iterdir():
  if f.is_file() and f.suffix in ['.png','.log']:shutil.copy2(f,d/folder/f.name)
shutil.make_archive(str(d/'v8-final'),'gztar',r/'v8-final')
files=['web/workspace-ui.js','web/style.css','web/tests/output-format.spec.mjs'];(d/'candidate.json').write_text(json.dumps({'base':subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip(),'files':{f:hashlib.sha256(Path(f).read_bytes()).hexdigest() for f in files}},indent=2))
(d/'manifest.json').write_text(json.dumps({str(f.relative_to(d)):hashlib.sha256(f.read_bytes()).hexdigest() for f in sorted(d.rglob('*')) if f.is_file() and f.name!='manifest.json'},indent=2))
