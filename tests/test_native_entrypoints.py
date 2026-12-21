import json
import os
from pathlib import Path
import re
import select
import shutil
import subprocess
import sys
import tempfile
import unittest
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
TARGET = Path(os.environ.get('CARGO_TARGET_DIR', ROOT / 'target'))
CLI = Path(os.environ.get('AUTO_MONITOR_NATIVE_CLI', TARGET / 'debug/auto-monitor-cli')).resolve()
WEB = Path(os.environ.get('AUTO_MONITOR_NATIVE_WEB', TARGET / 'debug/auto-monitor-web')).resolve()


@unittest.skipUnless(sys.platform == 'linux' and CLI.is_file() and WEB.is_file(),
                     'build native CLI and Web for public entry tests')
class NativeEntrypointTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix='native-entrypoint-')
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.repo = self.root / 'project'
        self.repo.mkdir()
        self.git('init', '-b', 'main')
        (self.repo / 'baseline.txt').write_text('baseline\n')
        self.git('add', 'baseline.txt')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@localhost',
                 'commit', '-m', '初始化测试仓库')
        self.data = self.root / 'native-data'
        self.binary = self.root / 'codex'
        # Real native call and checkpoint, with a controlled executable and no paid calls.
        self.binary.write_text('#!/bin/sh\nexit 1\n')
        self.binary.chmod(0o755)
        self.env = dict(os.environ, AUTO_MONITOR_NATIVE_CLI=str(CLI),
                        AUTO_MONITOR_NATIVE_WEB=str(WEB),
                        PATH=str(self.root) + os.pathsep + os.environ.get('PATH', ''))
        self.env.pop('AUTO_MONITER_AGENT_SETTINGS', None)

    def git(self, *args):
        return subprocess.run(['git', '-C', str(self.repo), *args], capture_output=True,
                              text=True, check=True).stdout.strip()

    def command(self, *args):
        return subprocess.run([sys.executable, '-m', 'auto_monitor', *map(str, args)],
                              env=self.env, capture_output=True, text=True)

    def test_common_arguments_use_native_controller_and_reject_unsupported_contracts(self):
        run = self.root / 'run'
        args = ('run', '更新文档', '-C', self.repo, '--provider', 'codex', '--reviewer', 'codex',
                '--task-type', 'documentation', '--max-agent-calls', '1', '--max-runtime', '60s',
                '--native-data-dir', self.data, '--run-dir', run)
        rejected = self.command(*args, '--check-timeout', '10s')
        self.assertEqual(rejected.returncode, 2, rejected.stderr)
        self.assertIn('--check-timeout', rejected.stderr)
        self.assertFalse(run.exists())
        actual = self.command(*args, '--check', 'true')
        self.assertEqual(actual.returncode, 1, actual.stderr)
        binding = json.loads((run / 'native-task.json').read_text())
        workflow = self.data / 'native-runs' / binding['task'] / 'workflow.json'
        state = json.loads(workflow.read_text())
        self.assertEqual(state['calls'], 1)
        self.assertEqual(state['config']['max_agent_calls'], 1)
        self.assertEqual(state['config']['max_runtime_seconds'], 60)
        self.assertEqual(state['config']['checks'], {'check:1': 'true'})
        self.assertEqual(state['config']['worker']['program'], str(self.binary))
        self.assertFalse((run / 'protocol-pipeline.json').exists())
        resumed = self.command('run', '--resume', '--run-dir', run)
        self.assertEqual(resumed.returncode, 1, resumed.stderr)
        self.assertEqual(json.loads(workflow.read_text())['calls'], 1)
        legacy = self.command('run', '--legacy', '--resume', '--run-dir', run)
        self.assertEqual(legacy.returncode, 2, legacy.stderr)
        self.assertIn('未迁移', legacy.stderr)
        self.assertEqual(json.loads(workflow.read_text())['calls'], 1)

    def test_native_evolve_plan_uses_native_evidence_selection_without_creating_tasks(self):
        result = self.command('evolve', '--plan-only', '-C', self.repo, '--provider', 'codex',
                              '--reviewer', 'codex', '--native-data-dir', self.data)
        self.assertEqual(result.returncode, 0, result.stderr)
        plan = json.loads(result.stdout)
        self.assertEqual(plan['status'], 'planned')
        self.assertEqual(plan['source_head'], self.git('rev-parse', 'HEAD'))
        self.assertEqual(plan['calls'], 0)
        self.assertFalse(self.data.exists())
        blocked = self.command('evolve', '--recover', self.root, '--native-data-dir', self.data)
        self.assertEqual(blocked.returncode, 2, blocked.stderr)
        self.assertIn('旧演进会话', blocked.stderr)
        self.assertFalse(self.data.exists())
        config = self.root / 'evolution.json'
        role = {'provider': 'codex', 'program': str(self.binary)}
        config.write_text(json.dumps({'name': '原生演进', 'agent': {
            'cwd': str(self.repo), 'requirement': '核对项目行为', 'auto_merge': True,
            'worker': role, 'reviewer': role,
        }, 'verification': {'checks': [{'id': 'baseline', 'program': '/usr/bin/true', 'timeout_seconds': 10}]}}))
        configured = self.command('evolve', '--native-task', config, '--plan-only', '--native-data-dir', self.data)
        self.assertEqual(configured.returncode, 0, configured.stderr)
        self.assertTrue(json.loads(configured.stdout)['independent_verification'])
        self.assertFalse(self.data.exists())

    def test_console_adapter_executes_the_native_web_service(self):
        process = subprocess.Popen(
            [sys.executable, '-m', 'console',
             '--port', '0', '--cwd', str(self.repo), '--data-dir', str(self.data)],
            env=self.env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
        try:
            self.assertTrue(select.select([process.stdout], [], [], 10)[0])
            line = process.stdout.readline()
            found = re.search(r'127\.0\.0\.1:(\d+)', line)
            self.assertIsNotNone(found, line)
            with urllib.request.urlopen(f'http://127.0.0.1:{found[1]}/api/tasks', timeout=5) as reply:
                self.assertEqual(json.load(reply), [])
            watch = self.command('watch', '--console-port', found[1])
            self.assertEqual(watch.returncode, 0, watch.stderr)
            self.assertEqual(json.loads(watch.stdout)['tasks'], [])
            missing = self.command('watch', '--console-port', found[1], '--task-id', 'task-1')
            self.assertEqual(missing.returncode, 2, missing.stderr)
            self.assertIn('原生控制台中没有任务 task-1', missing.stderr)
            self.assertFalse((self.data / 'console-process.json').exists())
            self.assertFalse((self.data / 'console.lock').exists())
        finally:
            process.terminate()
            process.communicate(timeout=10)
