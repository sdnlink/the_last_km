"""Map real LLVM line hits to the final candidate's changed production lines."""
import collections
import difflib
import hashlib
import json
from pathlib import Path
import re
import subprocess

out = Path(__file__).resolve().parent
repository = out.parents[2]
inputs = json.loads((out / 'coverage-inputs.json').read_text())
root = Path(inputs['source_root'])
manifest = json.loads((out / 'candidate-files.json').read_text())
llvm = Path('/tmp/auto-monitor-codex-coverage/llvm-tools-1.97.1-x86_64-unknown-linux-gnu/llvm-tools-preview/lib/rustlib/x86_64-unknown-linux-gnu/bin')
assert all(hashlib.sha256((root / name).read_bytes()).hexdigest() == digest
           for name, digest in inputs['sources'].items())
assert all(hashlib.sha256(Path(inputs['objects'][name]).read_bytes()).hexdigest() == digest
           for name, digest in inputs['binary_hashes'].items())
profiles = list(Path(inputs['profile_directory']).glob('*.profraw'))
assert profiles
merged = Path(inputs['profile_directory']) / 'merged.profdata'
subprocess.run([str(llvm / 'llvm-profdata'), 'merge', '-sparse', '-o', str(merged),
                *map(str, profiles)], check=True, capture_output=True)
command = [str(llvm / 'llvm-cov'), 'export', '--format=lcov', '--instr-profile=' + str(merged)]
for index, binary in enumerate(inputs['objects'].values()):
    command += (['--object', binary] if index else [binary])
result = subprocess.run(command, check=True, capture_output=True, text=True)
(out / 'llvm-diagnostics.log').write_text(result.stderr)
changed = {}
patches = []
for name in inputs['sources']:
    old = subprocess.check_output(['git', '-C', str(repository), 'show', manifest['base'] + ':' + name], text=True)
    patch = list(difflib.unified_diff(old.splitlines(keepends=True), (root / name).read_text().splitlines(keepends=True),
                                    fromfile='a/' + name, tofile='b/' + name, n=0))
    patches += patch
    changed[name] = set()
    for line in patch:
        if line.startswith('@@ '):
            start, count = re.search(r'\+(\d+)(?:,(\d+))? @@', line).groups()
            changed[name].update(range(int(start), int(start) + int(count or 1)))
(out / 'production-source.patch').write_text(''.join(patches))
counts = collections.defaultdict(dict)
name = None
for line in result.stdout.splitlines():
    if line.startswith('SF:'):
        path = Path(line[3:])
        name = str(path.relative_to(root)) if path.is_relative_to(root) else str(path)
    elif name in changed and line.startswith('DA:'):
        number, count, *_ = line[3:].split(',')
        number, count = int(number), int(count)
        if number in changed[name]:
            counts[name][number] = max(count, counts[name].get(number, 0))
files = {name: {'measured': len(counts[name]), 'hit': sum(value > 0 for value in counts[name].values()),
                'missing': [line for line, count in counts[name].items() if not count],
                'counts': counts[name]} for name in changed}
summary = {'scope': '相对8339883，本轮七个Rust生产文件增改的LLVM可执行行；排除测试、文档和两处无关预存解析片段。',
           'files': files, 'measured': sum(row['measured'] for row in files.values()),
           'hit': sum(row['hit'] for row in files.values()),
           'profiles': {str(path): hashlib.sha256(path.read_bytes()).hexdigest() for path in profiles}}
(out / 'coverage.json').write_text(json.dumps(summary, ensure_ascii=False, indent=2) + '\n')
print('Changed production lines:', summary['hit'], '/', summary['measured'])
for name, row in files.items():
    if row['missing']:
        print(name, row['missing'])
raise SystemExit(summary['measured'] == 0 or summary['hit'] != summary['measured'])
