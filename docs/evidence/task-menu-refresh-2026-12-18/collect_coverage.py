"""Collect actual V8 line hits for this change against the recorded base commit."""
from pathlib import Path
import hashlib
import json
import re
import subprocess
import sys

root = Path(__file__).resolve().parents[3]
evidence = Path(sys.argv[1])
sources = ['web/app.js', 'web/workspace-ui.js', 'web/task-management-ui.js']
observations = {name: [] for name in sources}
for observation in evidence.glob('*.json'):
    try:
        entries = json.loads(observation.read_text())
    except ValueError:
        continue
    if not isinstance(entries, list):
        continue
    for entry in entries:
        name = 'web/' + entry.get('url', '').split('/')[-1]
        if name in observations and entry.get('source') == (root / name).read_text():
            observations[name].append(entry)
files = {}
for name in sources:
    text = (root / name).read_text()
    lines = text.splitlines(keepends=True)
    changed = set()
    diff = subprocess.check_output(['git', 'diff', '--unified=0', '86c3488', '--', name], cwd=root, text=True)
    for match in re.finditer(r'^@@ .*?\+(\d+)(?:,(\d+))? @@', diff, re.M):
        changed.update(range(int(match[1]), int(match[1]) + int(match[2] or 1)))
    offsets = [0]
    for line in lines:
        offsets.append(offsets[-1] + len(line.encode('utf-16-le')) // 2)
    measured = {number: False for number in changed
                if re.search(r'[A-Za-z0-9_\u4e00-\u9fff]', lines[number - 1])
                and not lines[number - 1].lstrip().startswith('//')}
    for entry in observations[name]:
        ranges = [span for function in entry['functions'] for span in function['ranges']]
        for number in measured:
            if measured[number]:
                continue
            start, end = offsets[number - 1:number + 1]
            positions = {start + len(lines[number - 1]) - len(lines[number - 1].lstrip())}
            positions.update(span['startOffset'] for span in ranges if start <= span['startOffset'] < end)
            for position in positions:
                applicable = [span for span in ranges if span['startOffset'] <= position < span['endOffset']]
                if applicable and min(applicable, key=lambda span: span['endOffset'] - span['startOffset'])['count'] > 0:
                    measured[number] = True
                    break
    files[name] = {'sha256': hashlib.sha256((root / name).read_bytes()).hexdigest(),
                   'hit': sum(measured.values()), 'measured': len(measured),
                   'matching_observations': len(observations[name]),
                   'missing': {number: lines[number - 1].strip() for number, hit in measured.items() if not hit}}
result = {'base_commit': subprocess.check_output(['git', 'rev-parse', '86c3488'], cwd=root, text=True).strip(),
          'scope': '本次增改JS非注释生产行；当前源码逐字匹配的V8观测，UTF-16偏移及最内层范围行命中；不代表分支覆盖。',
          'files': files, 'hit': sum(row['hit'] for row in files.values()),
          'measured': sum(row['measured'] for row in files.values())}
print(json.dumps(result, ensure_ascii=False, indent=2))
raise SystemExit(any(row['missing'] for row in files.values()))
