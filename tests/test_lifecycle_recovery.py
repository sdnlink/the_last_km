import errno
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from auto_monitor import candidate_checks, dispatch_inputs, recovery_wait
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor
from console import lifecycle
from console.tasks import TaskError, TaskStore
from tests.support import FunctionWorker
from tests.support import final_task, planning
from tests.support import ScriptedProvider, _verdict
from tests.support import CHECK, result, verification_task


class LifecycleRecoveryTests(unittest.TestCase):
    def test_run_storage_recovers_after_owned_cache_cleanup_and_keeps_limit(self):
        with TemporaryDirectory() as tmp:
            run=Path(tmp)/'run';run.mkdir()
            cache=run/'worker-cache/cargo-target/debug/incremental';cache.mkdir(parents=True)
            (cache/'regenerable').write_bytes(b'x'*12000)
            output=run/'worker-execution/1/stdout';output.parent.mkdir(parents=True);output.write_text('real output')
            state={'status':'budget_exceeded','summary':'Run directory storage budget exhausted',
                   'cwd':tmp,'pipeline_mode':'protocol','usage':{'max_run_bytes':10000}}
            write_json(run/'state.json',state)
            wait=recovery_wait.schedule(run,'run_storage','resume',detail=state['summary'])
            write_json(run/recovery_wait.FILE,{**wait,'retry_at':0})
            store=Mock();store._view.return_value={'status':'budget_exceeded','actions':['resume']}
            self.assertTrue(lifecycle.recover(store,{'id':'task'},run))
            store.action.assert_called_once_with('task','resume')
            self.assertFalse(cache.exists());self.assertEqual(output.read_text(),'real output')
            self.assertEqual(json.loads((run/'state.json').read_text())['usage']['max_run_bytes'],10000)
    def test_runtime_authorization_resumes_only_the_approved_task_configuration(self):
        from console import runtime_authorization

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            store = TaskStore(root / 'console', root)
            created = store.create({'title': 'Runtime budget', 'cwd': str(root), 'requirement': 'Verify the app'})
            ident = created['id']
            run = Path(created['run_dir'])
            run.mkdir(exist_ok=True)
            state = {'status': 'budget_exceeded', 'summary': 'Total active runtime budget exhausted',
                     'cwd': str(root), 'requirement_revision': {'sha256': 'current'}, 'checks': [],
                     'usage': {'elapsed_s': 3601, 'max_runtime_s': 3600, 'agent_calls': 7, 'max_agent_calls': 1000}}
            write_json(run / 'state.json', state)
            view = {'status': 'budget_exceeded', 'actions': ['resume']}

            def arguments(meta, saved):
                return meta.get('resume_argv', ['run', '--max-runtime=3600', '--max-agent-calls=1000'])

            with patch.object(store, '_view', return_value=view), patch.object(store, '_resume_args', side_effect=arguments):
                meta = store._get(ident)
                self.assertFalse(lifecycle.recover(store, meta, run))
                with self.assertRaisesRegex(TaskError, '请确认现有模型'):
                    store.action(ident, 'runtime-authorization', {'max_runtime_minutes': 120})
                with patch.object(store, '_view', return_value={'status': 'running', 'actions': ['stop']}):
                    write_json(run / 'state.json', {**state, 'status': 'running'})
                    result = store.action(ident, 'runtime-authorization',
                                          {'allow_model_access': True, 'max_runtime_minutes': 120})
                    with patch.object(store, 'action') as action:
                        lifecycle.recover(store, store._get(ident), run)
                        action.assert_not_called()
                write_json(run / 'state.json', state)
                self.assertEqual(result, {'authorized': True, 'max_runtime_s': 7200})
                meta = store._get(ident)
                self.assertTrue(runtime_authorization.available(store, meta, state))
                self.assertFalse(runtime_authorization.available(store, meta, {**state, 'checks': ['git diff --check']}))
                self.assertFalse(runtime_authorization.available(store, meta, {**state, 'summary': 'Model call budget exhausted'}))
                self.assertFalse(runtime_authorization.available(
                    store, {**meta, 'resume_argv': [*meta['resume_argv'], '--reviewer-model=changed']}, state))
                write_json(run / 'control.json', {'action': 'stop'})
                self.assertFalse(lifecycle.recover(store, meta, run))
                (run / 'control.json').unlink()
                with patch.object(store, 'action') as action:
                    self.assertTrue(lifecycle.recover(store, meta, run))
                    with patch.object(store, '_view', return_value={'status': 'starting', 'actions': []}):
                        self.assertTrue(lifecycle.recover(store, meta, run))
                    action.assert_called_once_with(ident, 'resume')
                self.assertEqual(store.action(ident, 'runtime-authorization', {'allow_model_access': False}),
                                 {'authorized': False})
                self.assertFalse(runtime_authorization.available(store, store._get(ident), state))
                self.assertFalse(lifecycle.recover(store, store._get(ident), run))
                self.assertIn('--max-runtime=7200', store._get(ident)['resume_argv'])


    def test_project_dependency_wait_wakes_when_peer_delivers(self):
        with TemporaryDirectory() as tmp:
            run = Path(tmp)
            state = {'status': 'action_required', 'cwd': str(run), 'summary': '等待前置任务交付。'}
            write_json(run / 'state.json', state)
            wait = recovery_wait.schedule(run, 'project_dependencies', 'resume', detail=state['summary'])
            write_json(run / recovery_wait.FILE, {**wait, 'retry_at': 0})
            store = Mock()
            store._view.return_value = {'status': 'action_required', 'actions': ['resume']}
            project = Mock()
            project.waiting.side_effect = [['peer'], []]
            with patch('auto_monitor.project_workspace.ProjectWorkspace.open', return_value=project):
                self.assertTrue(lifecycle.recover(store, {'id': 'dependent'}, run))
                store.action.assert_not_called()
                self.assertTrue(lifecycle.recover(store, {'id': 'dependent'}, run))
                store.action.assert_called_once_with('dependent', 'resume')

    def test_agent_storage_wait_resumes_after_space_is_reclaimed(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            store = Mock()
            meta = {'id': 'task'}
            state = {'cwd': str(root), 'status': 'budget_exceeded', 'summary': '会话目录已满',
                     'usage': {'max_agent_state_bytes': 100}}
            run.mkdir()
            write_json(run / 'state.json', state)
            wait = recovery_wait.schedule(run, 'agent_storage', 'resume', detail=state['summary'])
            write_json(run / recovery_wait.FILE, {**wait, 'retry_at': 0})
            store._view.return_value = {'status': 'budget_exceeded', 'actions': ['resume']}
            with (patch('auto_monitor.quota.agent_roots', return_value=[root]),
                  patch('auto_monitor.quota.tree_bytes', side_effect=[100, 75])):
                self.assertTrue(lifecycle.recover(store, meta, run))
                store.action.assert_not_called()
                self.assertTrue(lifecycle.recover(store, meta, run))
                store.action.assert_called_once_with('task', 'resume')


    def test_console_adopts_a_running_checkpoint_after_both_processes_exit(self):
        for with_old_start in (False, True):
            with self.subTest(with_old_start=with_old_start), TemporaryDirectory() as tmp:
                run = Path(tmp)
                state = {'status': 'running', 'next_round': 1}
                if with_old_start:
                    recovery_wait.starting(run, {'action': 'start', 'condition': 'startup'}, {})
                state.update(next_round=10, usage={'agent_calls': 12})
                write_json(run / 'state.json', state)
                write_json(run / 'control.json', {'action': 'stop'})
                store = Mock()
                meta = {'id': 'task', 'managed': True}
                store._view.return_value = {'status': 'interrupted', 'actions': ['resume']}
                lifecycle.recover(store, meta, run)
                store.action.assert_not_called()
                (run / 'control.json').unlink()
                store._view.return_value = {'status': 'running', 'actions': ['pause', 'stop']}
                lifecycle.recover(store, meta, run)
                store.action.assert_not_called()
                store._view.return_value = {'status': 'interrupted', 'actions': ['resume']}
                self.assertTrue(lifecycle.recover(store, meta, run))
                store.action.assert_called_once_with('task', 'resume')
                intent = json.loads((run / recovery_wait.FILE).read_text())
                self.assertEqual(intent['condition'], 'orphaned_monitor')
                self.assertEqual(intent['progress'], recovery_wait.progress(run, state))


    def test_paused_time_is_excluded_from_runtime_and_restored_after_exit(self):
        from auto_monitor.run_timing import restore

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            run.mkdir()
            monitor = Supervisor(RunConfig('Wait for continuation', root, ScriptedProvider('worker', []),
                                            run_dir=run, git_history='off', max_runtime_s=5), log=lambda _: None)
            monitor._started = 10.0
            write_json(run / 'state.json', {})
            write_json(run / 'control.json', {'action': 'pause'})
            now = [20.0]

            def advance(_):
                now[0] += 3600
                usage = json.loads((run / 'state.json').read_text())['usage']
                self.assertTrue(usage['paused'])
                self.assertEqual(restore(usage, monitor._heartbeat), 10.0)
                self.assertEqual(monitor._elapsed(), 10.0)
                write_json(run / 'control.json', {'action': 'continue'})

            with patch('auto_monitor.run_timing.time.monotonic', side_effect=lambda: now[0]), \
                 patch.object(monitor._stop_event, 'wait', side_effect=advance):
                monitor._process_control()
                self.assertEqual(monitor._elapsed(), 10.0)
            self.assertFalse(json.loads((run / 'state.json').read_text())['usage']['paused'])

    def test_start_wait_is_durable_and_retries_after_release(self):
        with TemporaryDirectory() as tmp:
            run = Path(tmp)
            store = object.__new__(TaskStore)
            store._view = Mock(return_value={'status': 'queued', 'actions': ['start']})
            store.action = Mock(side_effect=[TaskError('工作区暂时占用', 409, retryable=True), {}])
            store._save = Mock()
            with patch('auto_monitor.recovery_wait.time.time', return_value=100) as clock:
                recovery_wait.schedule(run, 'startup', 'start')
                self.assertFalse(lifecycle.recover(store, {'id': 'task'}, run))
                clock.return_value = 115
                self.assertTrue(lifecycle.recover(store, {'id': 'task'}, run))
                self.assertEqual(store.action.call_count, 1)
                self.assertFalse(lifecycle.recover(store, {'id': 'task'}, run))
                clock.return_value = 145
                self.assertTrue(lifecycle.recover(store, {'id': 'task'}, run))
            self.assertEqual(store.action.call_count, 2)


    def test_temporary_spawn_failure_keeps_start_intent_and_queued_status(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            store = TaskStore(root / 'console', root)
            with patch.object(store, '_check_start'), patch('console.tasks.subprocess.Popen',
                                                            side_effect=OSError(errno.EAGAIN, 'temporarily busy')):
                task = store.create({'title': 'Queued App', 'cwd': str(root), 'requirement': 'Validate the app',
                                     'auto_start': True})
            self.assertEqual(task['status'], 'queued')
            self.assertTrue(store._get(task['id'])['auto_start_pending'])
            wait = json.loads((Path(task['run_dir']) / recovery_wait.FILE).read_text())
            self.assertEqual(wait['condition'], 'startup')

    def test_new_checkpoint_invalidates_old_model_recovery_even_with_same_summary(self):
        with TemporaryDirectory() as tmp:
            run = Path(tmp)
            state = {'status': 'action_required', 'summary': 'unavailable', 'next_round': 3}
            write_json(run / 'state.json', state)
            with patch('auto_monitor.recovery_wait.time.time', side_effect=[100, 200]):
                recovery_wait.schedule(run, 'model_transport', 'resume', detail=state['summary'])
                self.assertEqual(lifecycle.presentation(run, 'action_required', '')['retry_at'], 115)
                self.assertEqual(lifecycle.presentation(run, 'action_required', 'pause'), {})
                write_json(run / 'state.json', {**state, 'next_round': 4})
                self.assertEqual(lifecycle.presentation(run, 'action_required', ''), {})
                store = object.__new__(TaskStore)
                store.action = Mock()
                self.assertFalse(lifecycle.recover(store, {'id': 'task'}, run))
                store.action.assert_not_called()

    def test_queued_requirement_changes_invalidate_pending_recovery(self):
        from auto_monitor.requirement_queue import RequirementQueue

        with TemporaryDirectory() as tmp:
            run = Path(tmp)
            write_json(run / 'state.json', {'status': 'action_required', 'summary': 'unavailable'})
            recovery_wait.schedule(run, 'model_transport', 'resume', detail='unavailable')
            self.assertTrue(lifecycle.presentation(run, 'action_required', ''))
            RequirementQueue(run).append('保留当前任务并追加导出验证。')
            self.assertFalse(lifecycle.presentation(run, 'action_required', ''))
