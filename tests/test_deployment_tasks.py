"""Deployment tasks run operational work and require run-specific remote evidence."""

import copy
import contextlib
import io
import json
import os
import subprocess
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor.cli import build_parser
from auto_monitor.cli import _run
from auto_monitor.requirements_review import requirement_hash
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.preflight import validate_task_type
from console.acceptance import scan
from console.tasks import TaskError, TaskStore
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict


class DeploymentTaskTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.project = self.root / 'project'
        self.project.mkdir()
        self.run = self.root / 'run'
        self.requirement = 'Build on build.example in /srv/build and deploy to target.example'
        self.env = patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(self.root / 'state')})
        self.env.start()
        self.addCleanup(self.env.stop)
        self.store = TaskStore(self.root / 'console', self.project)


    def create(self, **extra):
        return self.store.create({'title': 'Deploy project', 'requirement': self.requirement,
                                  'task_type': 'deployment', 'verification_mode': 'executable', **extra})

    def test_creation_without_local_checks_disables_code_dispatch_and_persists_type(self):
        task = self.create(function_dispatch=True, full_function_plan=True)
        self.assertEqual(task['task_type'], 'deployment')
        self.assertFalse(task['function_dispatch'])
        self.assertEqual(task['checks'], [])
        meta = self.store._get(task['id'])
        self.assertFalse(meta['full_function_plan'])
        args = build_parser().parse_args(self.store._new_args(meta))
        self.assertEqual(args.task_type, 'deployment')
        self.assertEqual(args.git_history, 'off')
        self.assertFalse(args.function_dispatch)
        self.assertFalse(args.full_function_plan)
        restored = TaskStore(self.store.data_dir, self.project).detail(task['id'])
        self.assertEqual(restored['task_type'], 'deployment')

    def test_guided_deployment_does_not_require_or_recommend_unrelated_local_tests(self):
        (self.project / 'test_app.mjs').write_text("import {test} from 'node:test'; test('ok',()=>{});")
        with patch('subprocess.Popen', side_effect=AssertionError('Scan must not execute anything')):
            found = scan(self.project, 'deployment')
        self.assertTrue(found['checks'])
        self.assertTrue(all(not c['recommended'] for c in found['checks']))
        plan = {**found, 'criteria': 'Target runs the requested version', 'selected_ids': []}
        task = self.create(acceptance_plan=plan)
        self.assertEqual(self.store._get(task['id'])['acceptance'], plan['criteria'])
        self.assertEqual(task['checks'], [])
        # Older clients may carry the category only in the scan plan.
        inferred = self.store.create({'title': 'Deploy', 'requirement': self.requirement,
                                     'acceptance_plan': plan, 'verification_mode': 'executable'})
        self.assertEqual(inferred['task_type'], 'deployment')

    def test_cli_deployment_disables_default_function_dispatch_and_requires_review(self):
        args = build_parser().parse_args(['run', self.requirement, '--cwd', str(self.project),
                                         '--task-type=deployment', '--reviewer=claude'])
        with patch('auto_monitor.cli.resolve_provider', return_value=ScriptedProvider('worker', [])), \
                patch('auto_monitor.cli.Supervisor') as runner, contextlib.redirect_stdout(io.StringIO()):
            runner.return_value.run.return_value.status = 'done'
            runner.return_value.run.return_value.stop_reason = 'done'
            runner.return_value.run.return_value.rounds = 1
            runner.return_value.run.return_value.summary = 'Fixture deployment'
            self.assertEqual(_run(args), 0)
            config = runner.call_args.args[0]
        self.assertEqual(config.task_type, 'deployment')
        self.assertFalse(config.function_dispatch)
        validate_task_type(config)
        self.assertEqual(config.git_history, 'off')
        config.reviewer = None
        with self.assertRaisesRegex(ValueError, 'independent reviewer'):
            validate_task_type(config)

    def test_invalid_categories_and_conflicting_execution_modes_are_rejected_before_save(self):
        for extra in ({'task_type': 'unknown'}, {'task_type': []}, {'workflow': 'legacy'},
                      {'parallel_project': True}, {'verification_mode': 'planning'},
                      {'verification_mode': 'review_only'}):
            with self.subTest(extra=extra), patch.object(self.store, '_save') as save:
                with self.assertRaises(TaskError):
                    self.create(**extra)
                save.assert_not_called()
        found = scan(self.project, 'code')
        with self.assertRaisesRegex(TaskError, '不一致'):
            self.create(acceptance_plan={**found, 'criteria': 'done', 'selected_ids': []})
