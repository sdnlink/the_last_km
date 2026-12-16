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
out = root / 'docs/evidence/development-sequence-fixes-2026-12-16'
sources = ['auto_monitor/development_sequence.py','auto_monitor/source_contracts.py','auto_monitor/protocol_pipeline.py','auto_monitor/dispatch_inputs.py','auto_monitor/pipeline_protocol.py','auto_monitor/quality.py','auto_monitor/supervisor.py','auto_monitor/supervisor_checkpoint.py','console/tasks.py','tools/package-desktop-runtime.py']
tests = ['tests.test_development_sequence', 'tests.test_source_contracts', 'tests.test_reasoning_effort.ReasoningEffortTests.test_saved_task_resume_can_override_and_clear_effort_without_changing_model_or_budget', 'tests.test_desktop_runtime_packaging', 'tests.test_pipeline_protocol_contract', 'tests.test_role_handoff', 'tests.test_candidate_checks.CandidateCheckReuseTests']
base = '4f04b70'
inputs = {'scope': '本轮十个 Python 源码/构建工具文件相对4f04b70的增改可执行行；含死代码清理，不含测试/JSON合同/文档；只有删除的文件增改行计0',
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
tracer = trace.Trace(count=True, trace=False)
watched = {str(root/name) for name in sources}
def globaltrace(frame, event, arg):
    # trace._Ignore caches short module names: stdlib asyncio.tasks would
    # otherwise accidentally suppress the production console/tasks.py too.
    if event == 'call' and frame.f_code.co_filename in watched:
        return tracer.localtrace_count
tracer.globaltrace = globaltrace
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
