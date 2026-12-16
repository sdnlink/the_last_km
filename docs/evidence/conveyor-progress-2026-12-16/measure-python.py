"""Measure changed executable production lines while running behavior checks."""
import difflib
import dis
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import trace
import types
import unittest

root = Path.cwd()
sys.path.insert(0, str(root))
out = root / 'docs/evidence/conveyor-progress-2026-12-16'
sources = ['auto_monitor/controller_environment.py', 'auto_monitor/controller_checks.py', 'auto_monitor/protocol_pipeline.py',
           'auto_monitor/main_merge_flow.py', 'auto_monitor/pending_publication.py',
           'auto_monitor/protocol_support.py']
tests = ['tests.test_controller_checks', 'tests.test_controller_progress',
         'tests.test_protocol_pipeline.ProtocolPipelineTests.test_new_rust_package_assignment_reaches_worker_before_manifest_exists',
         'tests.test_protocol_pipeline.ProtocolPipelineTests.test_approved_candidate_is_published_once_and_staging_is_preserved',
         'tests.test_main_merge.MainMergePipelineTests.test_resume_reuses_saved_merge_acceptance_after_report_validation_interruption',
         'tests.test_protocol_evolution']
base = 'f420e2f38668e4db061f6122265ca8628cd66a7d'
inputs = {'scope': '本次提交六个 Python 生产文件相对 f420e2f 的新增和修改可执行行；不含预存 Rust 修改',
          'base': base,
          'sources': {name: hashlib.sha256((root/name).read_bytes()).hexdigest() for name in sources},
          'tests': tests}
(out/'python-inputs.json').write_text(json.dumps(inputs, ensure_ascii=False, indent=2)+'\n')
patches = []
changed = {}
for name in sources:
    previous = subprocess.run(['git', 'show', f'{base}:{name}'], capture_output=True, text=True)
    before = previous.stdout if previous.returncode == 0 else ''
    diff = list(difflib.unified_diff(before.splitlines(keepends=True), (root/name).read_text().splitlines(keepends=True),
                                  fromfile='a/'+name, tofile='b/'+name, n=0))
    patches.extend(diff)
    changed[name] = set()
    for line in diff:
        if line.startswith('@@ '):
            match = re.search(r'\+(\d+)(?:,(\d+))? @@', line)
            start, count = match.groups()
            changed[name].update(range(int(start), int(start)+int(count or 1)))
(out/'python-source.patch').write_text(''.join(patches))
tracer = trace.Trace(count=True, trace=False, ignoredirs=[sys.prefix, sys.base_prefix])
def exercise():
    return unittest.TextTestRunner(verbosity=2).run(unittest.defaultTestLoader.loadTestsFromNames(tests))
result = tracer.runfunc(exercise)
counts = tracer.results().counts

def executable(code):
    lines = {line for _, line in dis.findlinestarts(code) if line > 0}
    for child in code.co_consts:
        if isinstance(child, types.CodeType):
            lines.update(executable(child))
    return lines

files = {}
for name, lines in changed.items():
    path = root/name
    measured = sorted(lines & executable(compile(path.read_text(), str(path), 'exec')))
    hits = {number: counts.get((str(path), number), 0) for number in measured}
    files[name] = {'measured': len(hits), 'hit': sum(value > 0 for value in hits.values()),
                   'missing': [number for number, count in hits.items() if not count], 'counts': hits}
summary = {'scope': inputs['scope'], 'python': sys.version, 'tests_run': result.testsRun,
           'failures': len(result.failures), 'errors': len(result.errors), 'skipped': len(result.skipped),
           'measured': sum(row['measured'] for row in files.values()),
           'hit': sum(row['hit'] for row in files.values()), 'files': files,
           'sources_unchanged': all(hashlib.sha256((root/name).read_bytes()).hexdigest() == digest
                                    for name, digest in inputs['sources'].items())}
(out/'python-coverage.json').write_text(json.dumps(summary, ensure_ascii=False, indent=2)+'\n')
print(f"Changed production lines: {summary['hit']}/{summary['measured']}")
for name, data in files.items():
    if data['missing']:
        print(name, data['missing'])
raise SystemExit(not result.wasSuccessful() or summary['hit'] != summary['measured'] or not summary['sources_unchanged'])
