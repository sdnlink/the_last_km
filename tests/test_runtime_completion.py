import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from auto_monitor.cli import build_parser
from auto_monitor.locking import workspace_lease, workspaces_overlap
from auto_monitor.providers import resolve_provider
from auto_monitor.selftest import selftest
from auto_monitor.storage import write_json
from auto_monitor.supervisor import Supervisor, RunConfig
from auto_monitor.workspace import LockError
from tests.support import ScriptedProvider
from console.tasks import TaskStore, TaskError


class RuntimeCompletionTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.project = self.root / 'project'
        self.project.mkdir()
        self.env = patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(self.root / 'state')})
        self.env.start()

    def tearDown(self):
        self.env.stop()
        self.temp.cleanup()

    def test_parent_child_conflict_in_both_orders_and_siblings_remain_independent(self):
        child = self.project / 'docs'
        sibling = self.project / 'other'
        child.mkdir(); sibling.mkdir()
        for first, second in [(self.project, child), (child, self.project)]:
            with workspace_lease(first), self.assertRaises(LockError):
                with workspace_lease(second): pass
        with workspace_lease(child), workspace_lease(sibling): pass
        self.assertTrue(workspaces_overlap(self.project, child))
        self.assertFalse(workspaces_overlap(child, sibling))

    def test_same_git_worktree_conflicts_but_linked_worktree_is_independent(self):
        subprocess.run(['git', 'init', '-q', str(self.project)], check=True)
        subprocess.run(['git', '-C', str(self.project), '-c', 'user.name=Test', '-c', 'user.email=t@local',
                        'commit', '--allow-empty', '-qm', 'initial'], check=True)
        child = self.project / 'docs'; child.mkdir()
        linked = self.root / 'linked'
        subprocess.run(['git', '-C', str(self.project), 'worktree', 'add', '-qb', 'linked', str(linked)], check=True)
        with workspace_lease(self.project):
            with self.assertRaises(LockError):
                with workspace_lease(child): pass
            with workspace_lease(linked): pass

    def test_different_state_directories_still_conflict(self):
        child = self.project/'docs'; child.mkdir()
        with workspace_lease(self.project), patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(self.root/'other-state')}):
            with self.assertRaises(LockError):
                with workspace_lease(child): pass

    def create(self, **extra):
        store = TaskStore(self.root / 'data', self.project)
        task = store.create({'title': 'fixture', 'requirement': 'implement fixed plan',
                             'provider': 'codex', 'reviewer': 'codex', 'workflow':'review-first', **extra})
        return store, task

    def test_web_plan_isolation_and_quotas_reach_real_cli_parser(self):
        (self.project / 'tests').mkdir()
        plan = [{'id': 'A', 'title': 'API', 'acceptance': ['negative inputs rejected'], 'checks': ['true']}]
        store, task = self.create(modules=plan, worker_isolation='strict', protect_paths=['tests'], turn_timeout=9,
                                  max_history_bytes=1234, max_agent_state_bytes=5678)
        meta = store._get(task['id'])
        args = build_parser().parse_args(store._new_args(meta))
        self.assertEqual(args.review_isolation, 'strict')
        self.assertEqual(args.worker_isolation, 'strict')
        self.assertEqual(args.protect, ['tests'])
        self.assertEqual(args.turn_timeout, '9')
        self.assertEqual(args.max_history_bytes, 1234)
        self.assertEqual(args.max_agent_state_bytes, 5678)
        self.assertEqual(meta['modules'], plan)
        self.assertEqual(args.modules, Path(task['run_dir']) / 'modules.json')

    def test_invalid_module_dependency_and_daemon_strict_are_rejected_before_save(self):
        for extra in [{'modules': [{'id': 'A', 'title': 'A', 'acceptance': ['ok'], 'depends_on': ['missing']}]},
                      {'reviewer': 'paseo'}, {'worker_isolation': 'provider', 'protect_paths': ['tests']},
                      {'max_history_bytes': True}, {'reviewer': 'paseo', 'review_isolation': 'provider', 'paseo_backend': 'codex'}]:
            with self.subTest(extra=extra), self.assertRaises(TaskError): self.create(**extra)

    def test_mb_storage_settings_convert_once_to_cli_bytes_and_reject_invalid_limits(self):
        store, task = self.create(max_run_mb=64, max_history_mb=20480, max_agent_state_mb=0)
        args=build_parser().parse_args(store._new_args(store._get(task['id'])))
        self.assertEqual(args.max_run_bytes,64*1024**2)
        self.assertEqual(args.max_history_bytes,20*1024**3)
        self.assertEqual(args.max_agent_state_bytes,0)
        for values in ({'max_history_mb':20481},{'max_history_mb':True},{'max_history_mb':1.5},
                       {'max_history_mb':-1},{'max_history_bytes':20*1024**3+1},
                       {'max_history_mb':512,'max_history_bytes':512*1024**2}):
            with self.subTest(values=values),self.assertRaises(TaskError):self.create(**values)

    def test_command_verification_can_be_planned_without_user_commands(self):
        self.assertEqual(self.create(verification_mode='executable')[1]['pipeline_mode'], 'protocol')
        store, task = self.create(verification_mode='executable', checks=['python -m unittest'])
        self.assertEqual(store._get(task['id'])['verification_mode'], 'executable')

    def test_auto_merge_main_setting_reaches_cli_and_rejects_non_boolean_values(self):
        subprocess.run(['git','init','-q',str(self.project)],check=True)
        subprocess.run(['git','-C',str(self.project),'-c','user.name=Test','-c','user.email=test@local',
                        'commit','--allow-empty','-qm','初始版本'],check=True)
        store,task=self.create(auto_merge_main=True)
        self.assertTrue(build_parser().parse_args(store._new_args(store._get(task['id']))).auto_merge_main)
        self.assertTrue(store._get(task['id'])['parallel_project'])
        self.assertNotEqual(store._get(task['id'])['cwd'],str(self.project))
        for value in ['true',1,None]:
            with self.subTest(value=value),self.assertRaises(TaskError):self.create(auto_merge_main=value)

    def checkpoint(self):
        store, task = self.create()
        run = Path(task['run_dir']); run.mkdir()
        config = RunConfig('', self.project, resolve_provider('codex'), reviewer=resolve_provider('codex'), review_isolation='strict')
        state = {'cwd': str(self.project), 'status': 'budget_exceeded', 'checks': [], 'rounds': [],
                 'provider_config': Supervisor._provider_config(SimpleNamespace(config=config)),
                 'usage': {'elapsed_s': 7201, 'agent_calls': 100, 'max_runtime_s': 7200, 'max_agent_calls': 100}}
        write_json(run / 'state.json', state)
        write_json(run / 'report.json', {'status': 'budget_exceeded', 'rounds': 0, 'summary': 'budget exhausted', 'stop_reason': 'budget_exceeded'})
        (run / 'supervisor.lock').touch(); (run / 'requirement.md').write_text('task')
        return store, task, run


    def test_installed_smoke_requires_independent_review_and_feedback(self):
        report = selftest()
        self.assertTrue(report['passed'])
        self.assertEqual(report['reviewer_calls'], 2)
        self.assertEqual(report['worker_calls'], 2)
        self.assertIn('protocol binding', report['checks'])
