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
out = root / 'docs/evidence/conveyor-contract-2026-12-16'
inputs = json.loads((out / 'python-inputs.json').read_text())
assert all(hashlib.sha256((root / name).read_bytes()).hexdigest() == digest
           for name, digest in inputs['sources'].items())
# Trace imports too: module-level capability tables are executable production lines.
tracer = trace.Trace(count=True, trace=False, ignoredirs=[sys.prefix, sys.base_prefix])
def exercise():
    suite = unittest.defaultTestLoader.loadTestsFromNames(['tests.test_pipeline_protocol_contract', 'tests.test_candidate_checks.CandidateCheckReuseTests.test_native_role_schemas_require_all_object_properties', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_worker_cannot_smuggle_a_plan_in_submit_and_correction_keeps_source', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_reviewer_accept_cannot_replace_plan_before_acceptance', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_worker_wait_does_not_invoke_accepting_reviewer', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_accept_entry_rejects_legacy_wait_replan_or_missing_submit_before_publication', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_wait_resume_preserves_budget_and_accepted_protocol_records', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_referee_recovery_instructions_are_forwarded_to_worker', 'tests.test_protocol_pipeline.ProtocolPipelineTests.test_referee_elapsed_time_survives_resume', 'tests.test_main_merge.MainMergePipelineTests.test_merge_reviewer_foreign_fields_and_unknown_ids_cannot_publish_or_reuse'])
    return unittest.TextTestRunner(verbosity=2).run(suite)
result = tracer.runfunc(exercise)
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
