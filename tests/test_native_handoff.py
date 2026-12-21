from contextlib import redirect_stderr
import fcntl
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor import cli, native_handoff


TARGET = Path(os.environ.get('CARGO_TARGET_DIR', Path(__file__).resolve().parents[1] / 'target'))
CANDIDATE = Path(os.environ.get('AUTO_MONITOR_NATIVE_CLI', TARGET / 'debug/auto-monitor-cli')).resolve()


@unittest.skipUnless(sys.platform == 'linux' and (CANDIDATE.is_file() or shutil.which('auto-monitor-cli')),
                     'build auto-monitor-cli to exercise the real native controller')
class NativeCompatibilityTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='native-compat-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        program = Path(shutil.which('true')).resolve()
        self.config = {'name': '兼容入口交接测试', 'agent': {
            'cwd': str(self.root / 'project'), 'task_type': 'documentation',
            'requirement': '保留原有说明并核对实际交付。',
            'worker': {'provider': 'adapter', 'program': str(program), 'args': ['{context}', '{report}']},
            'reviewer': {'provider': 'adapter', 'program': str(program), 'args': ['{context}', '{report}']},
            'max_agent_calls': 1, 'max_runtime_seconds': 120,
        }}
        (self.root / 'project').mkdir()
        self.native = CANDIDATE if CANDIDATE.is_file() else Path(shutil.which('auto-monitor-cli'))
        self.env = patch.dict(os.environ, AUTO_MONITOR_NATIVE_CLI=str(self.native))
        self.env.start()
        self.addCleanup(self.env.stop)
        self.input = self.root / 'task.json'
        self.data = self.root / 'shared-native'
        self.run = self.root / 'old-run'

    def invoke(self, *args):
        return subprocess.run([sys.executable, '-m', 'auto_monitor', *map(str, args)],
                              capture_output=True, text=True, check=False)

    def test_migrates_an_exhausted_run_preserving_its_budget_and_original_checkpoint(self):
        self.run.mkdir()
        original = self.run / 'state.json'
        original.write_text(json.dumps({'status': 'stopped', 'requirement': '历史需求',
                                        'cwd': str(self.root / 'project'),
                                        'checks': ['true'],
                                        'usage': {'agent_calls': 1, 'elapsed_s': 8.0, 'max_agent_calls': 1}}))
        raw = original.read_bytes()
        self.config['agent']['max_agent_calls'] = 20
        self.input.write_text(json.dumps(self.config, ensure_ascii=False))
        (self.run / 'supervisor.lock').touch()
        with (self.run / 'supervisor.lock').open() as held:
            fcntl.flock(held.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            blocked = self.invoke('run', '--resume', '--run-dir', self.run,
                                  '--native-task', self.input, '--native-data-dir', self.data)
        self.assertEqual(blocked.returncode, 2, blocked.stderr)
        self.assertIn('旧 Python 控制器仍持有', blocked.stderr)
        self.assertFalse(self.data.exists())
        args = ('run', '--resume', '--run-dir', self.run, '--native-task', self.input,
                '--native-data-dir', self.data)
        migrated = self.invoke(*args)
        self.assertEqual(migrated.returncode, 1, migrated.stderr)
        binding = native_handoff.read_binding(self.run)
        self.assertIsNotNone(binding, migrated.stderr)
        status = self.invoke('status', self.run)
        self.assertEqual(status.returncode, 0, status.stderr)
        row = json.loads(status.stdout)[0]
        self.assertEqual(row['id'], binding['task'])
        self.assertEqual(row['workflow']['calls'], 1)
        self.assertEqual(row['workflow']['elapsed_seconds'], 8.0)
        self.assertEqual(row['workflow']['max_agent_calls'], 1)
        stored = self.data / 'native-runs' / binding['task'] / 'workflow.json'
        self.assertEqual(json.loads(stored.read_text())['config']['checks'], {'check:1': 'true'})
        self.assertEqual(original.read_bytes(), raw)
        (self.run / native_handoff.BINDING).unlink()
        repeated = self.invoke(*args)
        self.assertEqual(repeated.returncode, 1, repeated.stderr)
        self.assertEqual(native_handoff.read_binding(self.run), binding)
        self.assertEqual(self.invoke('watch', self.run, '--once').returncode, 0)

    def test_reuses_native_creation_and_rejects_changed_input_for_the_same_directory(self):
        self.run.mkdir()
        self.input.write_text(json.dumps(self.config, ensure_ascii=False))
        args = ('run', '--run-dir', self.run, '--native-task', self.input, '--native-data-dir', self.data)
        started = self.invoke(*args)
        self.assertEqual(started.returncode, 1, started.stderr)
        binding = native_handoff.read_binding(self.run)
        self.assertIsNotNone(binding, started.stderr)
        self.assertFalse((self.run / 'protocol-pipeline.json').exists())
        removed = self.run / native_handoff.BINDING
        removed.unlink()
        self.config['agent']['requirement'] = '另一份需求'
        self.input.write_text(json.dumps(self.config, ensure_ascii=False))
        changed = self.invoke(*args)
        self.assertEqual(changed.returncode, 2, changed.stderr)
        self.assertIn('已绑定', changed.stderr)
        self.assertFalse(removed.exists())
        rows = subprocess.run([str(self.native), 'tasks', 'list', '--data-dir', str(self.data)],
                              capture_output=True, text=True, check=True)
        self.assertEqual([row['id'] for row in json.loads(rows.stdout)], [binding['task']])

    def test_bad_binding_does_not_fall_back(self):
        self.run.mkdir()
        (self.run / native_handoff.BINDING).write_text('{"version": 55}')
        with redirect_stderr(io.StringIO()) as err:
            self.assertEqual(cli.main(['status', str(self.run)]), 2)
        self.assertIn('原生任务映射无效', err.getvalue())
