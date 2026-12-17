"""Execute the recorded candidate test binaries and retain their real receipts."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import uuid

out = Path(__file__).resolve().parent
candidate = Path('/tmp/acceptance-coverage-handoff-candidate')
profiles = Path('/tmp/acceptance-handoff-profiles') / uuid.uuid4().hex
profiles.mkdir(parents=True)
objects = {}
for line in Path('/tmp/acceptance-handoff-build.jsonl').read_text().splitlines():
    try:
        item = json.loads(line)
    except ValueError:
        continue
    if item.get('reason') == 'compiler-artifact' and item.get('executable'):
        objects[item['target']['name']] = item['executable']
assert len(objects) == 7, objects
sources = ['pipeline_policy.rs', 'supervisor.rs', 'agent_workflow.rs', 'agent_turn.rs',
           'planning.rs', 'protocol.rs', 'agent_report_correction.rs']
inputs = {'source_root': str(candidate), 'profile_directory': str(profiles),
          'sources': {f'crates/auto-monitor-core/src/{name}': hashlib.sha256(
              (candidate / 'crates/auto-monitor-core/src' / name).read_bytes()).hexdigest()
              for name in sources},
          'objects': objects, 'binary_hashes': {}, 'results': {}}
for name, binary in objects.items():
    inputs['binary_hashes'][name] = hashlib.sha256(Path(binary).read_bytes()).hexdigest()
    selections = [''] if name != 'agent_workflow' else [
        'publication_and_acceptance_resume_directly_at_coverage_without_repeating_worker',
        'invalid_terminal_handoff_is_rejected_before_final_publication']
    for selection in selections:
        args = [binary, '--test-threads=2']
        if selection:
            args += [selection, '--exact']
        label = selection or name
        with (out / f'{label}.log').open('w') as log:
            result = subprocess.run(args, cwd=candidate, stdout=log, stderr=subprocess.STDOUT,
                                    env={**os.environ, 'LLVM_PROFILE_FILE': str(profiles / '%p-%m.profraw')})
        inputs['results'][label] = {'command': args, 'exit_code': result.returncode}
(out / 'coverage-inputs.json').write_text(json.dumps(inputs, ensure_ascii=False, indent=2) + '\n')
print(json.dumps(inputs['results']))
raise SystemExit(any(row['exit_code'] for row in inputs['results'].values()))
