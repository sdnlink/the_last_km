"""Exercise the installed protocol pipeline with real subprocesses and no model access."""
import json
import shlex
import sys
import tempfile
from pathlib import Path

from auto_monitor import pipeline_protocol
from auto_monitor.providers import Provider, PreparedCommand
from auto_monitor.supervisor import RunConfig, Supervisor


class FixtureProvider(Provider):
    def __init__(self, reviewer=False):
        super().__init__('codex', sys.executable, True)
        self.reviewer = reviewer
        self.calls = 0
        self.requirement_calls = 0

    def start_command(self, prompt_file, cwd, schema_file, **kwargs):
        if kwargs.get('read_only', False) != self.reviewer:
            raise ValueError('Fixture role boundary lost')
        context = json.JSONDecoder().raw_decode(prompt_file.read_text().split('本轮结构化输入：\n', 1)[1])[0]
        code = 'from pathlib import Path; import json, subprocess; '
        stage = context['stage']
        if stage == 'plan':
            self.requirement_calls += 1
            task = {'id': 'FINAL', 'module_id': 'fixture', 'file': 'fixture.txt', 'symbol': 'content',
                    'objective': 'Write and verify exact content', 'inputs': 'incomplete content', 'outputs': 'ok',
                    'boundaries': ['Only edit fixture.txt'], 'verification': ['Read exact content and execute check'],
                    'depends_on': [], 'delivery_scope': 'requirement', 'criterion_ids': ['fixture:1'],
                    'check_ids': ['check:1'], 'test_files': [], 'edit_files': ['fixture.txt']}
            value = pipeline_protocol.empty('dispatch', 'Plan exact content verification', plan=[task], modules=[{
                'id': 'fixture', 'title': 'Fixture', 'acceptance': ['content is ok'], 'depends_on': [], 'files': ['fixture.txt']}])
        elif self.reviewer:
            self.calls += 1
            if self.calls == 1:
                code += "assert Path('fixture.txt').read_text() == 'incomplete'; "
                value = pipeline_protocol.empty('revise', 'Fixture requires correction', requests=['fixture must contain ok'])
            else:
                code += "assert Path('fixture.txt').read_text() == 'ok'; "
                value = pipeline_protocol.empty('accept', 'Verified exact content and Worker check', module_ids=['fixture'],
                                                evidence=['fixture.txt', context['worker_report']['execution_results'][0]['stdout']])
        else:
            self.calls += 1
            content = 'incomplete' if self.calls == 1 else 'ok'
            if self.calls > 1:
                code += f"assert 'fixture must contain ok' in Path({str(prompt_file)!r}).read_text(); "
            code += f"Path('fixture.txt').write_text({content!r}); "
            command = context['approved_check_commands'][0]
            output = Path(context['execution_root'])/'check.txt'
            code += f"result = subprocess.run({command!r}, shell=True, capture_output=True, text=True); Path({str(output)!r}).write_text(result.stdout + result.stderr); assert result.returncode == {int(self.calls == 1)}; "
            value = pipeline_protocol.empty('submit', 'Executed content check', execution_results=[{
                'check_id': 'check:1', 'command': command, 'status': 'failed' if self.calls == 1 else 'passed',
                'exit_code': int(self.calls == 1), 'stdout': str(output), 'stderr': '', 'artifacts': []}])
        value.update(task_id=context['task_id'], candidate_id=context['candidate_id'], input_revision=context['input_revision'])
        payload = {'type': 'result', 'result': json.dumps(value)}
        code += f'print(json.dumps({payload!r}))'
        return PreparedCommand([sys.executable, '-c', code])


def selftest() -> dict:
    with tempfile.TemporaryDirectory(prefix='auto-moniter-selftest-') as directory:
        root = Path(directory)
        worker, reviewer = FixtureProvider(), FixtureProvider(True)
        check = shlex.join([sys.executable, '-c', "from pathlib import Path; assert Path('fixture.txt').read_text() == 'ok'"])
        result = Supervisor(RunConfig('Write fixture.txt with exactly ok and verify it', root, worker,
            reviewer=reviewer, checks=[check], max_rounds=2, max_runtime_s=20, retry_delay_s=0,
            git_history='off', run_dir=root/'run'), log=lambda _: None).run()
        path = root/'run/report.json'
        report = json.loads(path.read_text()) if path.exists() else {}
        passed = (result.status == 'done' and worker.calls == reviewer.calls == 2 and reviewer.requirement_calls == 1
                  and report.get('modules', [{}])[0].get('status') == 'accepted'
                  and not (root/'run/process.json').exists())
        return {'passed': passed, 'status': result.status, 'summary': result.summary,
                'checks': ['read-only planning', 'Worker executes checks', 'independent review', 'revision to Worker',
                           'protocol binding', 'module ledger', 'report persistence', 'child cleanup'],
                'paid_model_calls': 0, 'worker_calls': worker.calls, 'reviewer_calls': reviewer.calls,
                'requirement_review_calls': reviewer.requirement_calls,
                'scope': 'Offline protocol flow; authentication and OS isolation require separate verification.'}
