import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor import check_git_tree, field_executors
from auto_monitor.automatic_checks import CONFIG, publication_checks
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.test_business_recovery import SnapshotReviewer
from tests.test_function_dispatch import CHECK, FunctionWorker, plan, result, verification_task


class AutomaticChecksTests(unittest.TestCase):
    def test_approved_test_runs_in_the_saved_tree_before_review(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            project = root / 'project'
            project.mkdir()
            registry = root / 'console'
            registry.mkdir()
            run = root / ('a' * 32)
            path = 'tests/test_baseline.py'
            (project / path).parent.mkdir()
            (project / path).write_text(
                'import unittest\nfrom app import parse_input\n'
                'class Baseline(unittest.TestCase):\n'
                '    def test_saved_value(self):\n'
                '        self.assertEqual(parse_input(), 42)\n'
            )
            (project / 'app.py').write_text('def parse_input():\n    return 42\n')

            def git(*args):
                return subprocess.check_output(['git', '-C', str(project), *args], text=True).strip()

            git('init', '-q')
            git('add', '.')
            git('-c', 'user.name=Test', '-c', 'user.email=test@local', 'commit', '-qm', '测试基线')
            tree = git('rev-parse', 'HEAD^{tree}')
            blob = git('rev-parse', f'HEAD:{path}')
            spec = {'workspace': str(project), 'task_id': run.name, 'module_id': 'main',
                    'path': path, 'test_blob': blob}
            write_json(registry / CONFIG, {'checks': [spec]})
            task = verification_task()
            worker = FunctionWorker('worker', [result('VERIFY', 'done', status='done')])
            reviewer = SnapshotReviewer('reviewer', [plan(task), result('VERIFY', 'accepted', status='done')])
            monitor = Supervisor(RunConfig('Verify saved baseline', project, worker, reviewer=reviewer,
                                 workflow='review-first', git_history='required', run_dir=run, retry_delay_s=0,
                                 function_dispatch=True, checks=[CHECK]), log=lambda _: None)
            with patch.dict('os.environ', {field_executors.ENV: str(registry)}):
                self.assertEqual(publication_checks(project, run, 'other', tree, 1), [])
                write_json(registry / CONFIG, {'checks': [{**spec, 'from_round': 2}]})
                self.assertEqual(publication_checks(project, run, 'main', tree, 1), [])
                write_json(registry / CONFIG, {'checks': [{**spec, 'test_blob': '0' * 40}]})
                with self.assertRaisesRegex(ValueError, '与自动授权登记不一致'):
                    publication_checks(project, run, 'main', tree, 1)
                write_json(registry / CONFIG, {'checks': [spec]})
                report = monitor.run()

            self.assertEqual(report.status, 'done', report.summary)
            state = json.loads((run / 'state.json').read_text())
            record = next(row for row in state['rounds'] if row['role'] == 'worker')
            receipt = record['watcher_result']['candidate_checks']
            self.assertTrue(receipt['passed'])
            automatic = receipt['context']['automatic_checks']
            self.assertEqual(len(automatic), 1)
            self.assertEqual(automatic[0]['git_tree'], tree)
            args = check_git_tree.registered_runner(project, automatic[0]['command'])
            self.assertEqual(args.path, path)
            self.assertEqual(args.test_blob, blob)
            log = run / receipt['checks'][-1]['log']
            self.assertIn(f'git_tree={tree} exit_code=0 source_verified=true', log.read_text())
            self.assertIn('test:' + path, reviewer.calls[-1]['prompt'])
