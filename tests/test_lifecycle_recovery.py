import errno
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from auto_monitor import candidate_checks, dispatch_inputs, field_handoff, recovery_wait, referee
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.supervisor_dispatch import FunctionDispatch
from console import lifecycle
from console.tasks import TaskError, TaskStore
from tests.test_function_dispatch import FunctionWorker
from tests.test_referee import decision, final_task, planning, review_failure
from tests.test_supervisor import ScriptedProvider, _verdict
from tests.test_function_dispatch import CHECK, result, verification_task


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

    def test_referee_wait_resumes_once_after_an_approved_registration_changes(self):
        from auto_monitor import candidate_checks, field_executors, referee_wait

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            run.mkdir()
            data = root / 'console'
            data.mkdir()
            pending = {'id': 'VERIFY', 'verification': ['Check the originally approved snapshot.']}
            state = {'status': 'action_required', 'cwd': str(root), 'tree': 'a' * 64,
                     'checks': [], 'function_tasks': {'current': {'id': 'CURRENT'}},
                     'function_plan': {'tasks': [pending]}, 'referee': {'enabled': True}}
            write_json(run / 'state.json', state)
            with patch.dict('os.environ', {field_executors.ENV: str(data)}):
                referee_wait.save(run, root, {'task': state['function_tasks']['current'], 'tree': state['tree'],
                                 'checks': [], 'pending_assignments': {'VERIFY': candidate_checks.digest(pending)}},
                                  {'instructions': '等待登记可检查冻结候选的执行器。',
                                   'prerequisite': {'owner': '测试环境管理员',
                                                    'evidence_needed': '候选专项执行能力',
                                                    'trigger': 'registration_changed', 'task_id': 'VERIFY'}})
            recovery = lifecycle.presentation(run, 'action_required', '')
            self.assertEqual(recovery['task_id'], 'VERIFY')
            self.assertEqual(recovery['owner'], '测试环境管理员')
            self.assertEqual(recovery['evidence_needed'], '候选专项执行能力')
            store = Mock(data_dir=data)
            store._view.return_value = {'status': 'action_required', 'actions': ['resume']}
            parent = {'id': 'parent'}
            with patch.object(lifecycle.stop_incident, 'capture', return_value={}):
                self.assertFalse(lifecycle.recover(store, parent, run))
                store.action.assert_not_called()
                write_json(run / 'state.json', {**state, 'checks': ['git diff --check']})
                self.assertFalse(lifecycle.recover(store, parent, run))
                write_json(data / field_executors.CONFIG, {'executors': [{
                    'workspace': str(root), 'task_id': 'c' * 32, 'kind': 'observation',
                    'capability': 'candidate-probe', 'resource': 'test-disk'}]})
                write_json(run / 'state.json', {**state, 'function_plan': {'tasks': [{'id': 'VERIFY'}]}})
                self.assertFalse(lifecycle.recover(store, parent, run))
                write_json(run / 'state.json', state)
                self.assertTrue(lifecycle.recover(store, parent, run))
                store.action.assert_called_once_with('parent', 'resume')

    def test_verification_evidence_wait_persists_operator_prerequisite(self):
        from auto_monitor import referee_wait

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            monitor = Supervisor(RunConfig('核对候选证据', root, ScriptedProvider('worker', []), run_dir=root / 'run',
                                           git_history='off'), log=lambda _: None)
            action = {'action': 'wait', 'wait_for': 'operator', 'instructions': '等待登记执行器', 'summary': '等待执行器',
                      'prerequisite': {'trigger': 'registration_changed', 'owner': '执行环境管理员',
                                       'evidence_needed': '获准执行器', 'task_id': 'VERIFY'}}
            ticket = {'id': 1, 'key': 'case', 'decision': action, 'output_file': 'referee.log'}
            monitor.run_dir.mkdir()
            monitor.function_tasks.current = {'id': 'VERIFY'}
            context = monitor._recovery_context('verification_evidence', action['instructions'])
            with (patch.object(monitor, '_referee_executor_options', return_value={}),
                  patch.object(monitor, '_write_state')):
                monitor._apply_recovery_decision(Mock(), ticket, context, [], None)
            wait = json.loads((monitor.run_dir / referee_wait.FILE).read_text())
            self.assertEqual(wait['task_id'], 'VERIFY')
            self.assertEqual(wait['trigger'], 'registration_changed')
            self.assertTrue(monitor._stop)
    def test_stopped_checkpoint_automatically_reaches_referee_and_reuses_worker(self):
        from auto_monitor import stop_incident
        from tests.test_referee import decision, planning

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            (root / 'app.py').write_text('def parse_input(): return 42\n')
            task = verification_task('FINAL')
            worker = FunctionWorker('worker', [result('FINAL', 'done', status='done')])
            first = ScriptedProvider('reviewer', [planning(task)])
            config = dict(workflow='review-first', function_dispatch=True, full_function_plan=True, referee=True,
                          git_history='off', checks=[CHECK], retry_delay_s=0, run_dir=run)
            monitor = Supervisor(RunConfig('核对原要求', root, worker, reviewer=first, **config), log=lambda _: None)
            prepare = monitor._prepare_candidate_checks

            def interrupt(record):
                prepare(record)
                raise RuntimeError('检查完成后监督器异常退出')

            with patch.object(monitor, '_prepare_candidate_checks', side_effect=interrupt):
                self.assertEqual(monitor.run().status, 'failed')
            write_json(run / 'recovery-wait.json', {'action': 'resume', 'condition': 'model_transport',
                'checkpoint': 'previous-checkpoint', 'blocked': True})
            store = Mock()
            store._view.side_effect = [{'status': 'failed', 'actions': []}, {'status': 'failed', 'actions': ['resume']}]
            self.assertTrue(lifecycle.recover(store, {'id': 'parent'}, run))
            store.action.assert_called_once_with('parent', 'resume')
            captured = json.loads((run / stop_incident.FILE).read_text())
            self.assertEqual(captured['task_id'], 'FINAL')
            self.assertIn('异常退出', captured['summary'])
            self.assertEqual(captured['original']['summary'], captured['summary'])
            resumed_worker = FunctionWorker('worker', [])
            reviewer = ScriptedProvider('reviewer', [decision('retry_reviewer'), result('FINAL', 'accepted', status='done')])
            report = Supervisor(RunConfig('', root, resumed_worker, reviewer=reviewer, resume=True, **config),
                                log=lambda _: None).run()
            self.assertEqual(report.status, 'done', report.summary)
            self.assertFalse(resumed_worker.calls)
            self.assertIn('stopped_incident', reviewer.calls[0]['prompt'])
            self.assertEqual(json.loads((run / stop_incident.FILE).read_text())['phase'], 'handled')

    def test_terminal_stop_notification_stays_handled_and_respects_explicit_pause(self):
        from auto_monitor import stop_incident

        with TemporaryDirectory() as tmp:
            run = Path(tmp)
            state = {'status': 'stalled', 'summary': '执行多轮后停滞。', 'referee': {'enabled': True}}
            write_json(run / 'state.json', state)
            write_json(run / 'control.json', {'action': 'pause'})
            store = Mock()
            store._view.return_value = {'status': 'stalled', 'actions': ['resume']}
            self.assertFalse(lifecycle.recover(store, {'id': 'parent'}, run))
            store.action.assert_not_called()
            (run / 'control.json').unlink()
            initial = stop_incident.capture(run, state, 'stalled')
            stop_incident.finish(run, initial, 'wait')
            self.assertFalse(lifecycle.recover(store, {'id': 'parent'}, run))
            store.action.assert_not_called()

    def test_referee_queues_monitor_failure_for_reviewed_evolution(self):
        from auto_monitor import stop_incident
        from auto_monitor.evolution import issues
        from tests.test_referee import decision, planning

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'runs' / 'test'
            (root / 'app.py').write_text('def parse_input(): return 42\n')
            task = verification_task('FINAL')
            worker = FunctionWorker('worker', [result('FINAL', 'done', status='done')])
            config = dict(workflow='review-first', function_dispatch=True, full_function_plan=True, referee=True,
                          git_history='off', checks=[CHECK], retry_delay_s=0, run_dir=run)
            monitor = Supervisor(RunConfig('核对原要求', root, worker,
                reviewer=ScriptedProvider('reviewer', [planning(task)]), **config), log=lambda _: None)
            with patch.object(monitor, '_prepare_candidate_checks', side_effect=NameError('监控检查入口缺失')):
                self.assertEqual(monitor.run().status, 'failed')
            store = Mock()
            store._view.return_value = {'status': 'failed', 'actions': ['resume']}
            self.assertTrue(lifecycle.recover(store, {'id': 'parent'}, run))
            reviewer = ScriptedProvider('reviewer', [decision('queue_evolution')])
            report = Supervisor(RunConfig('', root, FunctionWorker('worker', []), reviewer=reviewer,
                                          resume=True, **config), log=lambda _: None).run()
            self.assertEqual(report.status, 'action_required', report.summary)
            captured = json.loads((run / stop_incident.FILE).read_text())
            evidence = run / f'evolution-incident-{captured["key"]}.json'
            self.assertEqual(captured['action'], 'queue_evolution')
            self.assertTrue(evidence.is_file())
            self.assertIn(str(evidence), issues([run.parent])[0]['evidence'])

    def test_cross_repo_failure_wakes_parent_once_for_referee(self):
        from auto_monitor import assignment_delivery

        with TemporaryDirectory() as tmp:
            run = Path(tmp)
            child = run / 'child'
            child.mkdir()
            state = {'status': 'action_required', 'cwd': str(run), 'summary': '等待跨仓验收。',
                     'referee': {'enabled': True}, 'function_tasks': {'current': {'id': 'BACKEND'}},
                     'assignment_deliveries': [f'BACKEND={child}']}
            write_json(run / 'state.json', state)
            write_json(child / 'state.json', {'status': 'failed', 'summary': '构建环境缺少依赖。', 'updated_at': '1'})
            wait = recovery_wait.schedule(run, 'external_assignment', 'resume', detail=state['summary'])
            write_json(run / recovery_wait.FILE, {**wait, 'retry_at': 0})
            store = Mock()
            store._view.return_value = {'status': 'action_required', 'actions': ['resume']}
            with patch.object(assignment_delivery, 'run_health', return_value={'status': 'failed', 'delivery_confirmed': False}):
                self.assertTrue(lifecycle.recover(store, {'id': 'parent'}, run))
                store.action.assert_called_once_with('parent', 'resume')
                failure = assignment_delivery.linked_failure(state['assignment_deliveries'], 'BACKEND', run)
                write_json(run / assignment_delivery.FAILURE_FILE, failure)
                write_json(run / recovery_wait.FILE, {**wait, 'retry_at': 0})
                self.assertTrue(lifecycle.recover(store, {'id': 'parent'}, run))
                store.action.assert_called_once_with('parent', 'resume')

    def test_dispatch_preflight_rechecks_after_authorized_inputs_change(self):
        from auto_monitor import dispatch_preflight

        with TemporaryDirectory() as tmp:
            run = Path(tmp)
            task = {'id': 'IMPLEMENT', 'dispatch_requirements': {'workspace': 'project_worktree', 'tests': []}}
            state = {'status': 'action_required', 'cwd': str(run), 'summary': '等待独立工作区。',
                     'function_tasks': {'current': task}, 'checks': ['initial-check']}
            write_json(run / 'state.json', state)
            write_json(run / dispatch_preflight.FILE, {'binding': dispatch_preflight.binding(task, []),
                                                     'summary': state['summary']})
            wait = recovery_wait.schedule(run, 'dispatch_preflight', 'resume', detail=state['summary'])
            write_json(run / recovery_wait.FILE, {**wait, 'retry_at': 0})
            store = Mock()
            store._view.return_value = {'status': 'action_required', 'actions': ['resume']}
            with patch.object(dispatch_preflight, 'problems', side_effect=[['尚未准备'], []]) as problems:
                self.assertTrue(lifecycle.recover(store, {'id': 'parent'}, run))
                store.action.assert_not_called()
                state['checks'] = ['updated-check']
                write_json(run / 'state.json', state)
                self.assertTrue(lifecycle.recover(store, {'id': 'parent'}, run))
                self.assertEqual(problems.call_args.args[-1], state['checks'])
                store.action.assert_called_once_with('parent', 'resume')

    def test_direct_cli_waits_for_active_child_while_console_uses_persisted_recovery(self):
        from auto_monitor.supervisor_dispatch import FunctionDispatch

        monitor = Mock(_stop=False)
        monitor._unplanned_directions.return_value = False
        task = {'id': 'BACKEND'}
        with patch('auto_monitor.assignment_delivery.linked_status', side_effect=['active', 'done']) as status:
            with patch.dict('os.environ', {recovery_wait.CONTROLLER_ENV: 'console'}):
                self.assertFalse(FunctionDispatch._poll_external_assignment(monitor, task))
                status.assert_not_called()
            with patch.dict('os.environ', {recovery_wait.CONTROLLER_ENV: ''}):
                self.assertTrue(FunctionDispatch._poll_external_assignment(monitor, task))
                monitor._stop_event.wait.assert_called_once_with(5)

    def test_external_assignment_wakes_only_after_child_delivery_confirmed(self):
        with TemporaryDirectory() as tmp:
            run = Path(tmp)
            task = 'BACKEND'
            child = run / 'child'
            state = {'status': 'action_required', 'cwd': str(run), 'summary': '等待跨仓验收。',
                     'function_tasks': {'current': {'id': task}}, 'assignment_deliveries': [f'{task}={child}']}
            write_json(run / 'state.json', state)
            wait = recovery_wait.schedule(run, 'external_assignment', 'resume', detail=state['summary'])
            write_json(run / recovery_wait.FILE, {**wait, 'retry_at': 0})
            store = Mock()
            store._view.return_value = {'status': 'action_required', 'actions': ['resume']}
            with patch('auto_monitor.assignment_delivery.run_health', side_effect=[
                    {'status': 'done', 'delivery_confirmed': False}, {'status': 'done', 'delivery_confirmed': True}]):
                self.assertTrue(lifecycle.recover(store, {'id': 'parent'}, run))
                store.action.assert_not_called()
                self.assertTrue(lifecycle.recover(store, {'id': 'parent'}, run))
                store.action.assert_called_once_with('parent', 'resume')

    def test_reviewer_cleanup_reuses_the_saved_conclusion(self):
        from auto_monitor.providers import TurnResult
        from auto_monitor.supervisor_models import _CompletedTurn
        from tests.test_review_first import BRIEF

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            settings = dict(run_dir=run, git_history='off', retry_delay_s=0, workflow='review-first')
            worker = ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py']), 'touch': 'app.py'}])
            reviewer = ScriptedProvider('paseo', [])
            monitor = Supervisor(RunConfig('Deliver the requirement', root, worker, reviewer=reviewer, **settings),
                                 log=lambda _: None)
            invoke = monitor._invoke

            def elaborate(provider, prompt, session_id, **kwargs):
                if provider is reviewer:
                    monitor._last_invocation = {'requirement_revision': monitor.directions.revision('Deliver the requirement')}
                    path = run / '000-reviewer.log'
                    path.touch()
                    return _CompletedTurn(json.dumps(BRIEF), '', 0, False, 0, path, [])
                return invoke(provider, prompt, session_id, **kwargs)

            def concluded(*args, **kwargs):
                path = run / '001-reviewer.log'
                path.touch()
                return _CompletedTurn(json.dumps(_verdict('done', evidence=['app.py'])), 'review', 0, False, 0, path, [])

            with (patch.object(monitor, '_invoke', side_effect=elaborate),
                  patch.object(monitor, '_invoke_review', side_effect=concluded),
                  patch('auto_monitor.supervisor._paseo_stop', return_value=True),
                  patch('auto_monitor.supervisor._paseo_archive', return_value=False)):
                report = monitor.run()
            self.assertEqual(report.status, 'recovery_failed', report.summary)
            self.assertEqual(json.loads((run / recovery_wait.FILE).read_text())['condition'], 'session_cleanup')

            worker = ScriptedProvider('worker', [])
            reviewer = ScriptedProvider('paseo', [])
            monitor = Supervisor(RunConfig('Deliver the requirement', root, worker, reviewer=reviewer,
                                           resume=True, **settings), log=lambda _: None)
            with patch('auto_monitor.supervisor.run_command',
                       return_value=TurnResult('', exit_code=0, stdout='{"status":"archived"}')):
                report = monitor.run()
            self.assertEqual(report.status, 'done', report.summary)
            self.assertFalse(worker.calls or reviewer.calls)

    def test_module_cleanup_retries_without_replaying_accepted_work(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            implementation = [{'verdict': _verdict('done', scope='module', evidence=['app.py']), 'touch': 'app.py'}]
            review = [{'verdict': _verdict('done', scope='module', evidence=['app.py'])}]
            settings = dict(run_dir=run, git_history='off', retry_delay_s=0)
            monitor = Supervisor(RunConfig('Deliver in two stages', root, ScriptedProvider('worker', implementation),
                reviewer=ScriptedProvider('reviewer', review), **settings), log=lambda _: None)
            with patch.object(monitor, '_close_delivered_sessions', return_value=['服务暂不可用']):
                report = monitor.run()
            self.assertEqual(report.status, 'recovery_failed', report.summary)
            self.assertTrue(json.loads((run / 'state.json').read_text())['module_cleanup_pending'])
            self.assertEqual(json.loads((run / recovery_wait.FILE).read_text())['condition'], 'session_cleanup')

            worker = ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py'])}])
            reviewer = ScriptedProvider('reviewer', [{'verdict': _verdict('done', evidence=['app.py'])}])
            monitor = Supervisor(RunConfig('Deliver in two stages', root, worker,
                reviewer=reviewer, resume=True, **settings), log=lambda _: None)
            report = monitor.run()
            self.assertEqual(report.status, 'done', report.summary)
            self.assertEqual([row.index for row in report.records if row.role == 'worker'], [1, 2])
            self.assertFalse(json.loads((run / 'state.json').read_text())['module_cleanup_pending'])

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

    def test_input_wait_wakes_an_independent_ready_handoff_and_keeps_old_receipts(self):
        from auto_monitor.workspace import workspace_fingerprint

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            run.mkdir()
            store = TaskStore(root / 'console', root)
            meta = {'id': 'test', 'run_dir': str(run), 'managed': True, 'cwd': str(root)}
            store._catalog = lambda: {'test': meta}
            store._view = lambda *a, **kw: {'status': 'action_required', 'actions': ['resume']}
            current, deferred = [{**verification_task(key), 'delivery_scope': 'function'}
                                 for key in ('WAITING', 'DEFERRED')]
            tree = workspace_fingerprint(root, ignore_dir=run)
            receipt = candidate_checks.create(run, {'task': deferred, 'commands': []}, {'checks': []}, True)
            summary = '仍在等待工作区输入'
            state = {'status': 'action_required', 'cwd': str(root), 'checks': [], 'quality_policy': {},
                     'function_tasks': {'current': current, 'accepted': []}, 'summary': summary,
                     'function_plan': {'tasks': [current, deferred]}, 'rounds': [
                         {'index': 1, 'role': 'worker', 'tree': tree, 'watcher_result': {'candidate_checks': receipt}},
                         {'index': 1, 'role': 'reviewer', 'blockers': ['等待执行回执'],
                          'task_status': 'changes_required', 'watcher_result': {'status': 'blocked'}},
                     ]}
            prior = {**state, 'function_tasks': {**state['function_tasks'], 'current': deferred}}
            binding = field_handoff.binding(prior)
            revision = 'a' * 32
            filename = f'field-handoff-{revision}.json'
            request = {'binding': binding, 'revision': revision, 'id': '1',
                       'receipt': {'result': '原候选已核对'}}
            handoff = {'binding': binding, 'revision': revision, 'items': [
                {'id': '1', 'kind': 'observation', 'executor_task': 'existing-executor'},
            ]}
            write_json(run / filename, handoff)
            write_json(run / 'state.json', state)
            write_json(run / dispatch_inputs.WAIT_FILE, {'binding': dispatch_inputs.binding(current, root, [], {}, []),
                       'inputs': ['missing.json'], 'summary': summary})
            wait = recovery_wait.schedule(run, 'dispatch_inputs', 'resume', detail=summary)
            write_json(run / recovery_wait.FILE, {**wait, 'retry_at': 0})
            field_handoff.submit(run, prior, request, executor='existing-executor', filename=filename)
            with patch.object(store, 'action') as action:
                store.recover_field_handoffs()
                action.assert_called_once_with('test', 'resume', {'deferred_handoff': True})
            from auto_monitor import requirement_context
            approval = {'tree': tree, 'checks': requirement_context.checks_digest([]),
                        'approved_tasks': {'DEFERRED': binding['task_sha256']}}
            approved = {**state, 'requirements_review': {'limited_dispatch': approval}}
            self.assertTrue(lifecycle.ready_deferred_handoff(run, approved))
            approval['approved_tasks']['DEFERRED'] = 'another contract'
            self.assertFalse(lifecycle.ready_deferred_handoff(run, approved))
            approval['approved_tasks']['DEFERRED'] = binding['task_sha256']
            fallback = {**handoff, 'fallback': {'key': 'executor-failed', 'revision': revision, 'status': 'pending'}}
            write_json(run / filename, fallback)
            self.assertTrue(lifecycle.ready_deferred_handoff(run, approved))
            write_json(run / filename, {**fallback, 'fallback': {**fallback['fallback'], 'status': 'handled'}})
            self.assertFalse(lifecycle.ready_deferred_handoff(run, approved))
            field_handoff.submit(run, prior, request, executor='existing-executor', filename=filename)
            write_json(run / field_handoff.FILE, {**handoff, 'revision': 'b' * 32, 'binding': {
                **binding, 'task_id': 'OLDER',
            }})
            with patch.object(store, 'action') as action:
                store.recover_field_handoffs()
                action.assert_called_once_with('test', 'resume', {'deferred_handoff': True})
            write_json(run / filename, handoff)
            (root / 'app.py').write_text('new workspace contents\n')
            store._validate_handoff_task = Mock(return_value={'id': 'existing-executor'})
            store._executor_field_result = Mock(return_value=request)
            store._view = lambda child, *a, **kw: (
                {'status': 'done'} if child['id'] == 'existing-executor'
                else {'status': 'action_required', 'actions': ['resume']})
            with (patch.object(store, 'action') as action,
                  patch('console.lifecycle.field_executors.bind') as bind):
                store.recover_field_handoffs()
                action.assert_not_called()
                bind.assert_not_called()
            self.assertTrue(field_handoff.ready(field_handoff.read(run, filename)))
            self.assertEqual(field_handoff.read(run, filename)['resume']['status'], 'stale')

    def test_deferred_handoff_resume_checks_readiness_before_launching(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            run.mkdir()
            state = {'status': 'action_required', 'cwd': str(root), 'next_round': 1}
            write_json(run / 'state.json', state)
            store = TaskStore(root / 'console', root)
            meta = {'id': 'a' * 32, 'run_dir': str(run), 'managed': True}
            with (patch.object(store, '_get', return_value=meta),
                  patch.object(store, '_view', return_value={'status': 'action_required', 'actions': ['resume']}),
                  patch.object(store, '_check_start'), patch.object(store, 'detail'),
                  patch.object(store, '_resume_args', return_value=['run', '--cwd', str(root)]),
                  patch.object(store, '_field_handoff_view', return_value={'binding': {'directions': []}}),
                  patch.object(lifecycle, 'ready_deferred_handoff', side_effect=[False, True]) as ready,
                  patch.object(store, '_launch') as launch):
                with self.assertRaisesRegex(TaskError, '现场回执尚未齐备'):
                    store.action(meta['id'], 'resume', {'deferred_handoff': True})
                launch.assert_not_called()
                store.action(meta['id'], 'resume', {'deferred_handoff': True})
                ready.assert_called_with(run, state)
                launch.assert_called_once()
                self.assertTrue(launch.call_args.kwargs['resume'])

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

    def test_incomplete_referee_decision_resumes_without_another_referee_call(self):
        class SimulatedCrash(BaseException):
            pass

        for failure in ('process_exit', 'session_cleanup'):
            with self.subTest(failure=failure):
                self._check_referee_resume(failure, SimulatedCrash)

    def _check_referee_resume(self, failure, crash):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            (root / 'app.py').write_text('def parse_input(): return 0\n')
            worker = FunctionWorker('worker', [{**result('F1', 'done', status='done'), 'touch': 'app.py'}])
            reviewer = ScriptedProvider('reviewer', [
                planning(final_task()), review_failure(), review_failure(), decision('retry_reviewer')])
            settings = dict(referee=True, workflow='review-first', function_dispatch=True,
                            full_function_plan=True, git_history='off', run_dir=run,
                            checks=[CHECK], retry_delay_s=0, max_rounds=5)
            monitor = Supervisor(RunConfig('Complete the original requirement', root, worker, reviewer=reviewer,
                                            **settings), log=lambda _: None)
            if failure == 'process_exit':
                with patch.object(monitor, '_apply_recovery_decision', side_effect=crash), self.assertRaises(crash):
                    monitor.run()
            else:
                with patch.object(monitor, '_close_delivered_sessions', return_value=['previous session is busy']):
                    self.assertEqual(monitor.run().status, 'recovery_failed')
                state = json.loads((run / 'state.json').read_text())
                self.assertIsNone(state['referee']['decision'])
                self.assertEqual(json.loads((run / recovery_wait.FILE).read_text())['condition'], 'referee_cleanup')
            self.assertEqual(referee.Journal(run).read()['decisions'][0]['status'], 'captured')
            worker = FunctionWorker('worker', [])
            reviewer = ScriptedProvider('reviewer', [result('F1', 'accepted', status='done')])
            resumed = Supervisor(RunConfig('Complete the original requirement', root, worker, reviewer=reviewer,
                                            resume=True, **settings), log=lambda _: None).run()
            self.assertEqual(resumed.status, 'done', resumed.summary)
            self.assertEqual(len(reviewer.calls), 1)
            self.assertFalse(worker.calls)
            self.assertEqual(referee.Journal(run).read()['decisions'][0]['status'], 'applied')

    def test_committed_delivery_resumes_cleanup_without_another_model_call(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            worker = ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py']), 'touch': 'app.py'}])
            reviewer = ScriptedProvider('reviewer', [{'verdict': _verdict('done', evidence=['app.py'])}])
            settings = dict(run_dir=run, git_history='off', retry_delay_s=0)
            monitor = Supervisor(RunConfig('Deliver the original requirement', root, worker,
                                            reviewer=reviewer, **settings), log=lambda _: None)
            with patch.object(monitor, '_close_delivered_sessions', return_value=['cleanup interrupted']):
                self.assertEqual(monitor.run().status, 'recovery_failed')
            self.assertTrue((run / 'delivery-cleanup.json').is_file())
            self.assertEqual(json.loads((run / recovery_wait.FILE).read_text())['condition'], 'delivery_cleanup')
            worker = ScriptedProvider('worker', [])
            reviewer = ScriptedProvider('reviewer', [])
            monitor = Supervisor(RunConfig('Deliver the original requirement', root, worker,
                                            reviewer=reviewer, resume=True, **settings), log=lambda _: None)
            report = monitor.run()
            self.assertEqual(report.status, 'done', report.summary)
            self.assertFalse(worker.calls or reviewer.calls)
            self.assertFalse((run / recovery_wait.FILE).exists())

    def test_cleanup_rechecks_only_changed_evidence_in_both_workflows(self):
        for function_dispatch in (False, True):
            with self.subTest(function_dispatch=function_dispatch), TemporaryDirectory() as tmp:
                root = Path(tmp)
                run = root / 'run'
                log = lambda _: None
                if function_dispatch:
                    worker = FunctionWorker('worker', [{**result('F1', 'done', status='done'), 'touch': 'app.py'}])
                    reviewer = ScriptedProvider('reviewer', [planning(final_task()), result('F1', 'accepted', status='done')])
                    (root / 'app.py').write_text('def parse_input(): return 0\n')
                else:
                    worker = ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py']), 'touch': 'app.py'}])
                    reviewer = ScriptedProvider('reviewer', [{'verdict': _verdict('done', evidence=['app.py'])}])
                first = CHECK if function_dispatch else 'test -f app.py'
                settings = dict(run_dir=run, git_history='off', retry_delay_s=0,
                                checks=[first, 'printf second'], function_dispatch=function_dispatch)
                if function_dispatch:
                    settings.update(workflow='review-first', full_function_plan=True)
                monitor = Supervisor(RunConfig('Deliver the requirement', root, worker, reviewer=reviewer, **settings), log=log)
                with patch.object(monitor, '_close_delivered_sessions', return_value=['cleanup interrupted']):
                    self.assertEqual(monitor.run().status, 'recovery_failed')
                (run / '001-check-01.log').write_text('replaced evidence')
                second = run / '001-check-02.log'
                original_second = second.stat().st_mtime_ns
                worker, reviewer = ScriptedProvider('worker', []), ScriptedProvider('reviewer', [])
                monitor = Supervisor(RunConfig('Deliver the requirement', root, worker,
                    reviewer=reviewer, resume=True, **settings), log=log)
                report = monitor.run()
                self.assertEqual(report.status, 'done', report.summary)
                self.assertEqual(second.stat().st_mtime_ns, original_second)
                self.assertTrue((run / '001-check-01-attempt-001.log').is_file())
                evidence = json.loads((run / 'report.json').read_text())['delivery_checks']
                self.assertEqual(list(evidence['logs']), ['001-check-01-attempt-001.log', '001-check-02.log'])
                self.assertFalse(worker.calls or reviewer.calls)

    def test_failed_delivery_recheck_cannot_finalize_accepted_work(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp) / 'work'
            root.mkdir()
            run, gate = root / 'run', root.parent / 'gate'
            gate.touch()
            worker = ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py']), 'touch': 'app.py'}])
            reviewer = ScriptedProvider('reviewer', [{'verdict': _verdict('done', evidence=['app.py'])}])
            settings = dict(run_dir=run, git_history='off', retry_delay_s=0, checks=[f'test -f {gate}'])
            monitor = Supervisor(RunConfig('Deliver the requirement', root, worker, reviewer=reviewer, **settings),
                                 log=lambda _: None)
            with patch.object(monitor, '_close_delivered_sessions', return_value=['busy']):
                self.assertEqual(monitor.run().status, 'recovery_failed')
            (run / '001-check-01.log').unlink()
            gate.unlink()
            worker, reviewer = ScriptedProvider('worker', []), ScriptedProvider('reviewer', [])
            resumed = Supervisor(RunConfig('Deliver the requirement', root, worker, reviewer=reviewer,
                                            resume=True, **settings), log=lambda _: None).run()
            self.assertEqual(resumed.status, 'action_required', resumed.summary)
            self.assertTrue((run / '001-check-01-attempt-001.log').is_file())
            self.assertFalse(worker.calls or reviewer.calls)

    def test_unsealed_terminal_intent_and_interrupted_launch_are_reconciled(self):
        class SimulatedCrash(BaseException):
            pass

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            worker = ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py']), 'touch': 'app.py'}])
            reviewer = ScriptedProvider('reviewer', [{'verdict': _verdict('done', evidence=['app.py'])}])
            monitor = Supervisor(RunConfig('Deliver the requirement', root, worker, reviewer=reviewer,
                                            run_dir=run, git_history='off', retry_delay_s=0), log=lambda _: None)
            with patch.object(monitor, '_close_delivered_sessions', return_value=['busy']), \
                 patch.object(monitor, '_schedule_lifecycle_recovery', side_effect=SimulatedCrash), \
                 self.assertRaises(SimulatedCrash):
                monitor.run()
            self.assertEqual(json.loads((run / recovery_wait.FILE).read_text())['phase'], 'prepared')
            store = object.__new__(TaskStore)
            store._view = Mock(return_value={'status': 'recovery_failed', 'actions': ['resume']})
            state = json.loads((run / 'state.json').read_text())

            def crash_after_start(*_):
                write_json(run / 'state.json', {**state, 'status': 'running', 'updated_at': 'new'})
                raise SimulatedCrash()

            store.action = Mock(side_effect=crash_after_start)
            with patch('auto_monitor.recovery_wait.time.time', return_value=10**12):
                with self.assertRaises(SimulatedCrash):
                    lifecycle.recover(store, {'id': 'task'}, run)
                recovery_wait.adopted(run)
                self.assertEqual(json.loads((run / recovery_wait.FILE).read_text())['phase'], 'adopted')
                store._view.return_value = {'status': 'interrupted', 'actions': ['resume']}
                store.action.side_effect = None
                write_json(run / 'control.json', {'action': 'pause'})
                self.assertTrue(lifecycle.recover(store, {'id': 'task'}, run))
                self.assertEqual(store.action.call_count, 1)
                (run / 'control.json').unlink()
                self.assertTrue(lifecycle.recover(store, {'id': 'task'}, run))
                self.assertEqual(store.action.call_count, 2)

    def test_orphaned_delivery_is_resumed_with_exhausted_model_budget(self):
        class SimulatedCrash(BaseException):
            pass

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            worker = ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py']), 'touch': 'app.py'}])
            reviewer = ScriptedProvider('reviewer', [{'verdict': _verdict('done', evidence=['app.py'])}])
            monitor = Supervisor(RunConfig('Deliver', root, worker, reviewer=reviewer, run_dir=run,
                                            git_history='off', max_agent_calls=2), log=lambda _: None)
            with patch.object(monitor, '_close_delivered_sessions', side_effect=SimulatedCrash):
                with self.assertRaises(SimulatedCrash):
                    monitor.run()
            self.assertFalse((run / recovery_wait.FILE).exists())
            store = TaskStore(root / 'console', root)
            meta = {'id': 'a' * 32, 'run_dir': str(run), 'managed': True}
            with patch.object(store, '_get', return_value=meta), \
                 patch.object(store, '_view', return_value={'status': 'interrupted', 'actions': ['resume']}), \
                 patch.object(store, '_check_start'), patch.object(store, 'detail'), \
                 patch.object(store, '_resume_args', return_value=['run', '--cwd', str(root), '--max-agent-calls', '2']), \
                 patch.object(store, '_launch') as launch:
                self.assertTrue(lifecycle.recover(store, meta, run))
                launch.assert_called_once()
            self.assertEqual(json.loads((run / recovery_wait.FILE).read_text())['phase'], 'starting')

    def test_final_recheck_retries_when_the_check_environment_recovers(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp) / 'work'
            root.mkdir()
            run, gate = root / 'run', root.parent / 'dependency'
            gate.touch()
            settings = dict(run_dir=run, git_history='off', retry_delay_s=0, checks=[f'test -f {gate} || exit 127'])
            worker = ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py']), 'touch': 'app.py'}])
            reviewer = ScriptedProvider('reviewer', [{'verdict': _verdict('done', evidence=['app.py'])}])
            monitor = Supervisor(RunConfig('Deliver', root, worker, reviewer=reviewer, **settings), log=lambda _: None)
            with patch.object(monitor, '_close_delivered_sessions', return_value=['busy']):
                self.assertEqual(monitor.run().status, 'recovery_failed')
            (run / '001-check-01.log').unlink()
            gate.unlink()
            worker, reviewer = ScriptedProvider('worker', []), ScriptedProvider('reviewer', [])

            def resume(*_):
                return Supervisor(RunConfig('Deliver', root, worker, reviewer=reviewer, resume=True, **settings),
                                  log=lambda _: None).run()

            self.assertEqual(resume().status, 'action_required')
            wait = json.loads((run / recovery_wait.FILE).read_text())
            self.assertEqual(wait['condition'], 'check_environment')
            gate.touch()
            store = object.__new__(TaskStore)
            store._view = Mock(return_value={'status': 'action_required', 'actions': ['resume']})
            report = []
            store.action = lambda *args: report.append(resume(*args))
            with patch('auto_monitor.recovery_wait.time.time', return_value=wait['retry_at'] + 1):
                self.assertTrue(lifecycle.recover(store, {'id': 'task'}, run))
            self.assertEqual(report[0].status, 'done', report[0].summary)
            self.assertFalse(worker.calls or reviewer.calls)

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

    def test_auto_start_intent_survives_console_exit_before_spawning(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            store = TaskStore(root / 'console', root)
            task = store.create({'title': 'Queued App', 'cwd': str(root), 'requirement': 'Validate the app'})
            meta = store._get(task['id'])
            meta['auto_start_pending'] = True
            store._save(meta)
            restarted = TaskStore(root / 'console', root)
            with patch.object(restarted, 'action') as launch:
                restarted.recover_field_handoffs()
                launch.assert_called_once_with(task['id'], 'start')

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

    def test_referee_preserves_duplicate_action_check_when_candidate_is_replaced(self):
        with TemporaryDirectory() as tmp:
            journal = referee.Journal(tmp)
            context = {'kind': 'reviewer_failure', 'tree': 'same', 'candidate': {'round': 1, 'checks': 'old'}}
            old = journal.begin(context, 'interrupted')
            captured = json.loads(decision('retry_reviewer')['text'])
            journal.update(old['id'], 'captured', decision=captured)
            latest = journal.begin({**context, 'candidate': {'round': 2, 'checks': 'new'}}, 'interrupted', resume=True)
            self.assertNotEqual(latest['id'], old['id'])
            self.assertEqual(journal.read()['decisions'][0]['status'], 'superseded')
            journal.update(latest['id'], 'applied', decision=captured)
            again = journal.begin(context, 'interrupted again')
            self.assertTrue(journal.already_applied(again, 'retry_reviewer'))

    def test_unrelated_checkout_does_not_block_creating_a_local_file(self):
        from types import SimpleNamespace

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            local, other = root / 'client', root / 'server'
            local.mkdir()
            (other / '.git').mkdir(parents=True)
            (other / 'app.py').write_text('def parse_input(): return 0\n')
            dispatch = FunctionDispatch()
            dispatch.config = SimpleNamespace(cwd=local, assignment_workspaces=[])
            self.assertEqual(dispatch._assignment_repository_conflict(final_task()), '')
            dispatch.config.assignment_workspaces = [f'app.py={other}']
            self.assertIn(str(other), dispatch._assignment_repository_conflict(final_task()))

    def test_referee_uses_authorized_backup_read_only_after_transport_failure(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            (root / 'app.py').write_text('def parse_input(): return 0\n')
            worker = FunctionWorker('worker', [
                {**result('F1', 'done', status='done'), 'touch': 'app.py'}, decision('retry_reviewer')])
            reviewer = ScriptedProvider('reviewer', [
                planning(final_task()), review_failure(), review_failure(),
                {**decision('retry_reviewer'), 'exit_code': 1, 'stderr': '502 Bad Gateway'},
                result('F1', 'accepted', status='done'),
            ])
            config = RunConfig('Complete the original requirement', root, worker, reviewer=reviewer, referee=True,
                               workflow='review-first', function_dispatch=True, full_function_plan=True,
                               git_history='off', run_dir=run, checks=[CHECK], retry_delay_s=0,
                               quality_policy={'referee_transport_fallback': True})
            report = Supervisor(config, log=lambda _: None).run()
            self.assertEqual(report.status, 'done', report.summary)
            self.assertEqual([call['read_only'] for call in worker.calls], [False, True])
            self.assertIn('referee_provider_fallback', (run / 'events.jsonl').read_text())
