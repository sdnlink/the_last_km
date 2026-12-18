"""Run the instrumented regression binaries and measure changed production LLVM DA lines."""
from pathlib import Path
import hashlib
import json
import os
import re
import subprocess
import uuid

root = Path(__file__).resolve().parents[3]
output = Path('/tmp/t8-acceptance-evidence')
profiles = output / ('profiles-' + uuid.uuid4().hex)
profiles.mkdir()
llvm = next(Path('/tmp/t3-plan-repair-evidence/llvm-tools').rglob('bin/llvm-cov')).parent
objects = {}
for line in (output / 'coverage-build-final.jsonl').read_text().splitlines():
    item = json.loads(line)
    if item.get('reason') == 'compiler-artifact' and item.get('executable'):
        objects[item['target']['name']] = item['executable']
assert len(objects) == 3, objects
results = []
for name, binary in objects.items():
    command = [binary, '--test-threads=2']
    if name == 'agent_workflow':
        command += ['corrected_report_keeps_original_output_requires_current_binding_and_resumes_the_candidate', '--exact']
    with (output / f'coverage-{name}.log').open('w') as log:
        result = subprocess.run(command, cwd=root, stdout=log, stderr=subprocess.STDOUT,
                                env={**os.environ, 'LLVM_PROFILE_FILE': str(profiles / '%m-%p.profraw')}, timeout=360)
    results.append({'name': name, 'command': command, 'exit_code': result.returncode})
    print(name, result.returncode, flush=True)
merged = profiles / 'merged.profdata'
subprocess.run([str(llvm / 'llvm-profdata'), 'merge', '-sparse', '-o', str(merged),
                *map(str, profiles.glob('*.profraw'))], check=True)
command = [str(llvm / 'llvm-cov'), 'export', '--format=lcov', '--instr-profile=' + str(merged)]
for i, binary in enumerate(objects.values()):
    command += [binary] if i == 0 else ['--object', binary]
export = subprocess.run(command, capture_output=True, text=True, check=True)
(output / 'coverage.lcov').write_text(export.stdout)
counts = {}
source = ''
for line in export.stdout.splitlines():
    if line.startswith('SF:'):
        source = line[3:]
    elif line.startswith('DA:'):
        number, count, *_ = line[3:].split(',')
        rows = counts.setdefault(source, {})
        rows[int(number)] = max(int(count), rows.get(int(number), 0))
files = {}
for name in ['development_sequence.rs', 'agent_workflow.rs']:
    filename = 'crates/auto-monitor-core/src/' + name
    text = (root / filename).read_text()
    patch = subprocess.check_output(['git', 'diff', '--unified=0', 'c9163f1', '--', filename], cwd=root, text=True)
    changed = set()
    for match in re.finditer(r'^@@ .*?\+(\d+)(?:,(\d+))? @@', patch, re.M):
        changed.update(range(int(match[1]), int(match[1]) + int(match[2] or 1)))
    measured = {number: count for number, count in counts[str(root / filename)].items() if number in changed}
    files[filename] = {'sha256': hashlib.sha256((root / filename).read_bytes()).hexdigest(),
                      'hit': sum(count > 0 for count in measured.values()), 'measured': len(measured),
                      'missing': {number: text.splitlines()[number - 1] for number, count in measured.items() if not count}}
receipt = {'base_commit': subprocess.check_output(['git', 'rev-parse', 'c9163f1'], cwd=root, text=True).strip(),
           'scope': '本次两个Rust生产文件增改LLVM DA行；不等于分支覆盖、全仓覆盖或业务App验收。',
           'files': files, 'hit': sum(row['hit'] for row in files.values()), 'measured': sum(row['measured'] for row in files.values()),
           'profile_directory': str(profiles), 'objects': objects,
           'object_sha256': {name: hashlib.sha256(Path(binary).read_bytes()).hexdigest() for name, binary in objects.items()}, 'results': results}
(output / 'coverage.json').write_text(json.dumps(receipt, ensure_ascii=False, indent=2) + '\n')
print(json.dumps(receipt, ensure_ascii=False, indent=2))
raise SystemExit(any(row['exit_code'] for row in results) or receipt['hit'] != receipt['measured'])
