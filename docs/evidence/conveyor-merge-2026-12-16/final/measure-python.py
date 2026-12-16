"""Measure the saved production diff while executing the actual unittest suites."""
import dis
import hashlib
import json
from pathlib import Path
import re
import sys
import trace
import types
import unittest

root = Path.cwd()
sys.path.insert(0, str(root))
out = root / 'docs/evidence/conveyor-merge-2026-12-16/final'
inputs = json.loads((out / 'python-inputs.json').read_text())
assert all(hashlib.sha256((root / name).read_bytes()).hexdigest() == digest
           for name, digest in inputs['sources'].items())
suite = unittest.defaultTestLoader.loadTestsFromNames(['tests.test_main_merge.MainMergePipelineTests.test_readonly_merge_worker_can_request_implementation_repair_and_remerge', 'tests.test_main_merge.MainMergePipelineTests.test_merge_replan_without_referee_waits_across_restart_before_saved_ruling', 'tests.test_main_merge.MainMergePipelineTests.test_merge_worker_wait_does_not_start_review_or_advance_target', 'tests.test_main_merge.MainMergePipelineTests.test_merge_worker_format_exhaustion_persists_until_saved_valid_report', 'tests.test_main_merge.MainMergePipelineTests.test_merge_reviewer_format_exhaustion_persists_until_saved_valid_report', 'tests.test_main_merge.MainMergePipelineTests.test_repeated_merge_reviews_arbitrate_and_return_to_same_merge_candidate', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_format_exhaustion_with_referee_survives_restart_and_saved_report_recovery', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_format_exhaustion_stops_worker_reviewer_and_referee_without_new_calls'])
tracer = trace.Trace(count=True, trace=False, ignoredirs=[sys.prefix, sys.base_prefix])
result = tracer.runfunc(unittest.TextTestRunner(verbosity=2).run, suite)
counts = tracer.results().counts
changed = {}
name = None
for line in (out / 'python-source.patch').read_text().splitlines():
    if line.startswith('+++ b/'):
        name = line[6:]
        changed.setdefault(name, set())
    elif name and line.startswith('@@ '):
        match = re.search(r'\+(\d+)(?:,(\d+))? @@', line)
        start, count = match.groups()
        changed[name].update(range(int(start), int(start) + int(count or 1)))


def executable_lines(code):
    lines = {number for _, number in dis.findlinestarts(code) if number > 0}
    for child in code.co_consts:
        if isinstance(child, types.CodeType):
            lines.update(executable_lines(child))
    return lines


files = {}
for name, lines in changed.items():
    path = root / name
    executable = executable_lines(compile(path.read_text(), str(path), 'exec'))
    measured = sorted(lines & executable)
    hits = {number: counts.get((str(path), number), 0) for number in measured}
    files[name] = {'measured': len(hits), 'hit': sum(value > 0 for value in hits.values()),
                   'missing': [number for number, count in hits.items() if not count], 'counts': hits}
summary = {'scope': inputs['scope'], 'python': sys.version, 'tests_run': result.testsRun,
           'failures': len(result.failures), 'errors': len(result.errors), 'skipped': len(result.skipped),
           'measured': sum(row['measured'] for row in files.values()),
           'hit': sum(row['hit'] for row in files.values()), 'files': files,
           'sources_unchanged': all(hashlib.sha256((root / name).read_bytes()).hexdigest() == digest
                                    for name, digest in inputs['sources'].items()),
           'trace_sha256': hashlib.sha256(Path(trace.__file__).read_bytes()).hexdigest()}
(out / 'python-coverage.json').write_text(json.dumps(summary, ensure_ascii=False, indent=2) + '\n')
print(f"Changed Python production lines: {summary['hit']}/{summary['measured']}")
for name, row in files.items():
    if row['missing']:
        print(name, row['missing'])
raise SystemExit(not result.wasSuccessful())
