import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.client import HTTPConnection
from hashlib import sha256
from pathlib import Path
from unittest.mock import patch

from auto_monitor.paths import console_data_dir
from auto_monitor.storage import write_json
from console.metrics import Metrics, process_tree
from console.server import ConsoleServer
from console.tasks import TaskError, TaskStore


class ConsoleTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='auto-moniter-console-')
        self.root = Path(self.temp.name)
        self.project = self.root / 'project'
        self.project.mkdir()
        subprocess.run(['git', 'init', '-q', str(self.project)], check=True, capture_output=True)
        self.env = patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(self.root / 'state')})
        self.env.start()
        self.store = TaskStore(self.root / 'data', self.project)

    def tearDown(self):
        for child in list(self.store._children.values()):
            if child.poll() is None:
                # Ask the guardian to stop, preserving its usual child cleanup.
                child.terminate()
                child.wait(timeout=12)
        self.env.stop()
        self.temp.cleanup()

    def create(self, **extra):
        return self.store.create({'title': '测试开发任务', 'requirement': '实现接口并补充测试',
                                  'cwd': str(self.project), 'provider': 'codex', 'reviewer': 'codex', 'workflow':'legacy', **extra})

    def wait_for(self, predicate):
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            result = predicate()
            if result:
                return result
            time.sleep(0.05)
        self.fail('task did not reach the expected state')

    def test_persistence_validation_and_cancel(self):
        task = self.create()
        restored = TaskStore(self.root / 'data', self.project)
        self.assertEqual(restored.detail(task['id'])['title'], '测试开发任务')
        self.assertEqual(restored.detail(task['id'])['status'], 'queued')
        cancelled = restored.action(task['id'], 'cancel')
        self.assertEqual(cancelled['status'], 'cancelled')
        with self.assertRaises(TaskError):
            restored.action(task['id'], 'start')
        for invalid in ({'requirement': ''}, {'provider': 'command'}, {'max_agent_calls': -1},
                        {'cwd': str(self.root / 'missing')}, {'checks': ['']}, {'auto_start': 'yes'},
                        {'max_rounds': True}, {'model': 'x\x00y'}):
            with self.subTest(invalid=invalid), self.assertRaises(TaskError):
                self.create(**invalid)

    def test_legacy_catalog_keeps_existing_paths_and_places_new_runs_in_the_renamed_directory(self):
        legacy = self.project / '.auto-moniter' / 'console'
        current = self.project / '.auto-monitor' / 'console'
        self.assertEqual(console_data_dir(self.project), current)
        old = self.create()
        old_meta = self.store._get(old['id'])
        old_run = legacy / 'runs' / old['id']
        old_run.mkdir(parents=True)
        old_meta['run_dir'] = str(old_run)
        (legacy / 'tasks').mkdir()
        write_json(legacy / 'tasks' / (old['id'] + '.json'), old_meta)

        self.store = TaskStore(console_data_dir(self.project), self.project)
        self.assertEqual(self.store._get(old['id'])['run_dir'], str(old_run))
        created = self.create()
        self.assertEqual(self.store._get(created['id'])['run_dir'], str(current / 'runs' / created['id']))
        self.assertEqual(console_data_dir(self.project), legacy)

    def test_missing_provider_does_not_leave_a_half_created_task(self):
        with patch('console.tasks.discover_providers', return_value={}):
            with self.assertRaises(TaskError):
                self.create(auto_start=True)
        self.assertEqual(self.store.overview()['tasks'], [])

    def test_review_frequency_is_validated_saved_and_forwarded_to_cli(self):
        from auto_monitor.cli import build_parser

        for frequency in (0, 1, 2, 5):
            with self.subTest(frequency=frequency):
                task = self.create(review_every=frequency)
                meta = self.store._get(task['id'])
                args = build_parser().parse_args(self.store._new_args(meta))
                self.assertEqual(args.review_every, frequency)
                self.assertEqual(meta['review_every'], frequency)
                self.assertEqual(task['work']['roles']['reviewer']['every_worker_rounds'], frequency)
        for invalid in (-1, True, '2', 1.5, 100001):
            with self.subTest(invalid=invalid), self.assertRaises(TaskError):
                self.create(review_every=invalid)
        legacy = self.store._get(self.create()['id'])
        legacy.pop('review_every')
        self.assertEqual(build_parser().parse_args(self.store._new_args(legacy)).review_every, 5)

    def test_legacy_resume_without_manifest_keeps_saved_review_frequency(self):
        from auto_monitor.cli import build_parser

        task = self.create()
        meta = dict(self.store._get(task['id']))
        meta.pop('review_every')
        run = Path(task['run_dir'])
        run.mkdir()
        (run / 'requirement.md').write_text('saved requirement')
        state = {'status': 'stopped', 'review_schedule': {'every_worker_rounds': 2}}
        with patch('console.tasks.resume_arguments', side_effect=lambda manifest, _run, _state: manifest['argv']):
            arguments = self.store._resume_args(meta, state)
        self.assertEqual(build_parser().parse_args(arguments).review_every, 2)

    def test_discover_existing_run_and_reject_unconfirmed_done(self):
        run = self.project / '.auto-monitor/custom/run'
        run.mkdir(parents=True)
        write_json(run / 'state.json', {'cwd': str(self.project), 'status': 'done', 'rounds': []})
        (run / 'supervisor.lock').touch()
        (run / 'requirement.md').write_text('已有运行任务')
        task = self.store.overview()['tasks'][0]
        self.assertFalse(task['managed'])
        self.assertEqual(task['title'], '已有运行任务')
        self.assertEqual(task['status'], 'interrupted')
        self.assertNotIn('resume', task['actions'])
        write_json(run / 'report.json', {'status': 'done', 'rounds': 0, 'summary': '完成', 'stop_reason': 'done'})
        self.assertEqual(self.store.detail(task['id'])['status'], 'done')

    def test_discovery_does_not_present_archived_checkpoints_as_tasks(self):
        archive = self.project / '.auto-monitor/diagnostics'
        run = archive / 'recovered-copy'
        run.mkdir(parents=True)
        (archive/'.catalog-ignore').touch()
        write_json(run/'state.json',{'cwd':str(self.project),'status':'failed'})
        write_json(run/'report.json',{'status':'failed','summary':'Historical copy'})
        self.assertEqual(self.store.overview()['tasks'],[])
        self.assertTrue((run/'state.json').exists())

    def test_pending_publication_is_not_complete_or_offered_as_a_new_task(self):
        task = self.create()
        run = Path(task['run_dir']); run.mkdir()
        write_json(run/'state.json', {'cwd':str(self.project), 'status':'done', 'rounds':[]})
        write_json(run/'report.json', {'status':'done', 'rounds':0, 'summary':'fixture', 'stop_reason':'done'})
        (run/'supervisor.lock').touch()
        write_json(run/'publication.json', {'phase':'preparing'})
        view = self.store.detail(task['id'])
        self.assertEqual(view['status'], 'interrupted')
        self.assertFalse(view['health']['delivery_confirmed'])
        self.assertIn('恢复记录', view['resume_unavailable'])
        self.assertNotIn('新建任务', view['resume_unavailable'])
        self.assertNotIn('delete', view['actions'])

    def test_detail_estimates_runtime_from_the_current_plan_and_cumulative_usage(self):
        from tests.test_function_dispatch import task as assignment

        task = self.create()
        run = Path(task['run_dir'])
        run.mkdir()
        completed = [assignment(f'F{index}', 'app.py') for index in range(1, 4)]
        current = assignment('F4', 'app.py')
        final = assignment('F5', 'app.py', depends=['F4'], scope='requirement')
        state = {
            'status': 'stopped', 'cwd': str(self.project), 'rounds': [],
            'requirements_review': {'status': 'ready'},
            'function_plan': {'version': 1, 'cycle': 1, 'tasks': [*completed, current, final]},
            'function_tasks': {'current': current, 'accepted': [
                {'task': item, 'round': index, 'tree': 'a' * 64, 'evidence': []}
                for index, item in enumerate(completed, 1)
            ]},
            'usage': {'elapsed_s': 900, 'max_runtime_s': 1200},
        }
        write_json(run/'state.json', state)
        (run/'supervisor.lock').touch()
        estimate = self.store.detail(task['id'])['time_estimate']
        self.assertEqual(estimate, {'status': 'estimated', 'accepted_assignments': 3,
                                    'remaining_assignments': 2, 'remaining_s': 600, 'total_s': 1500})
        state['planning_rejection'] = {'reason': 'Replan the remaining assignments'}
        write_json(run/'state.json', state)
        self.assertEqual(self.store.detail(task['id'])['time_estimate'], {'status': 'plan_pending'})

    def test_migrate_remaining_work_preserves_pending_queue_acceptance_and_remaining_budget(self):
        from auto_monitor.cli import build_parser
        from auto_monitor.directions import Directions
        from auto_monitor.migration import read
        from auto_monitor.requirement_queue import RequirementQueue
        from tests.test_function_dispatch import task as assignment

        original = self.create(workflow='review-first', checks=['git diff --check'],
                               max_rounds=20, quality_policy={'max_tokens': 1000})
        run = Path(original['run_dir'])
        run.mkdir()
        directions = Directions(run)
        direction = directions.append('保留已有行为')
        directions.receipt([direction['id']], 'reviewer', 1, responded=True)
        queue = RequirementQueue(run)
        completed = queue.append('已完成的需求')
        active = queue.append('正在处理的排队需求')
        waiting = queue.append('尚未处理的排队需求')
        accepted = {**assignment('F1', 'app.py'), 'test_files': ['tests/test_app.py']}
        current = assignment('F2', 'app.py')
        final = assignment('F3', 'app.py', depends=['F2'], scope='requirement')
        state = {
            'status': 'stopped', 'cwd': str(self.project), 'next_round': 5, 'rounds': [],
            'checks': ['git diff --check', 'python3 verify.py'], 'acceptance': '固定验收约束',
            'active_queued_requirement': active,
            'requirement_cycles': [{'handoff': {'queued_requirement': completed}}],
            'modules': [{'id': 'main', 'title': '实现', 'acceptance': ['实现通过'], 'status': 'accepted'}],
            'function_plan': {'version': 1, 'cycle': 1, 'tasks': [accepted, current, final]},
            'function_tasks': {'current': current, 'accepted': [
                {'task': accepted, 'round': 1, 'tree': 'a' * 64, 'evidence': []},
            ]},
            'audit_issues': {'items': [{'id': 'AUD-1', 'summary': '待复核边界', 'module_ids': ['main'], 'status': 'open'}]},
            'git_history': {'business_head': {'commit': 'a' * 40}},
            'usage': {'elapsed_s': 121.75, 'max_runtime_s': 601, 'agent_calls': 7, 'max_agent_calls': 18,
                      'provider_reported': {'tokens': 375}},
        }
        write_json(run / 'state.json', state)
        write_json(run / 'report.json', {'status': 'stopped', 'rounds': 4, 'summary': 'Stopped', 'stop_reason': 'stopped'})
        (run / 'supervisor.lock').touch()
        self.assertIn('migrate', self.store.detail(original['id'])['actions'])
        migrated = self.store.action(original['id'], 'migrate')
        self.assertEqual(migrated['status'], 'queued')
        self.assertEqual(migrated['migrated_from'], original['id'])
        self.assertEqual(migrated['requirement'], active['text'])
        meta = self.store._get(migrated['id'])
        args = build_parser().parse_args(self.store._new_args(meta))
        self.assertEqual((args.max_runtime, args.max_agent_calls, args.max_rounds), ('479', 11, 16))
        self.assertEqual(meta['checks'], state['checks'])
        self.assertEqual(meta['acceptance'], state['acceptance'])
        self.assertEqual(meta['quality_policy']['max_tokens'], 625)
        migrated_run = Path(migrated['run_dir'])
        self.assertEqual(RequirementQueue(migrated_run).items(), [waiting])
        self.assertEqual(Directions(migrated_run).messages(), [direction])
        self.assertIsNone(Directions(migrated_run).snapshot()[0]['reviewer'])
        self.assertFalse((migrated_run / 'state.json').exists())
        history = read(migrated_run)
        self.assertEqual(history['source_commit'], 'a' * 40)
        self.assertEqual(history['accepted_modules'], ['main'])
        self.assertEqual(history['regression_files'], ['tests/test_app.py'])
        self.assertEqual([item['id'] for item in history['pending_assignments']], ['F2', 'F3'])
        self.assertEqual([item['id'] for item in history['open_issues']], ['AUD-1'])
        self.assertEqual(json.loads((run / 'state.json').read_text()), state)
        restored = TaskStore(self.root / 'data', self.project)
        self.assertEqual(restored.action(original['id'], 'migrate')['id'], migrated['id'])
        migrated_source = restored.detail(original['id'])
        self.assertEqual(migrated_source['migrated_to'], migrated['id'])
        self.assertNotIn('resume', migrated_source['actions'])
        self.assertFalse(migrated_source['can_queue_requirements'])
        restored.action(migrated['id'], 'cancel')
        self.assertFalse(restored.detail(original['id'])['migrated_to'])
        another = restored.action(original['id'], 'migrate')
        self.assertNotEqual(another['id'], migrated['id'])
        started = restored._get(another['id'])
        started['started_at'] = started['created_at']
        restored._save(started)
        restored.action(another['id'], 'delete', {'confirm': another['id']})
        self.assertNotIn('migrate', restored.detail(original['id'])['actions'])

    def test_migrate_refuses_exhausted_budget_and_pending_publication(self):
        original = self.create(workflow='review-first')
        run = Path(original['run_dir'])
        run.mkdir()
        state = {'status': 'stopped', 'cwd': str(self.project),
                 'usage': {'agent_calls': 20, 'max_agent_calls': 20}}
        write_json(run / 'state.json', state)
        write_json(run / 'report.json', {'status': 'stopped', 'rounds': 1, 'summary': 'Stopped', 'stop_reason': 'stopped'})
        (run / 'supervisor.lock').touch()
        with self.assertRaisesRegex(TaskError, '预算已耗尽'):
            self.store.action(original['id'], 'migrate')
        self.assertEqual(len(self.store.task_summaries()['tasks']), 1)
        write_json(run / 'publication.json', {'phase': 'preparing'})
        self.assertNotIn('migrate', self.store.detail(original['id'])['actions'])
        with self.assertRaises(TaskError):
            self.store.action(original['id'], 'migrate')

    def test_append_checks_preserves_ids_budget_and_checkpoint_and_is_idempotent(self):
        task = self.create(checks=['git diff --check'])
        run = Path(task['run_dir']);run.mkdir()
        (run/'requirement.md').write_text('saved original requirement')
        saved = {'cwd':str(self.project),'status':'stopped','checks':['git diff --check'],
                 'usage':{'elapsed_s':42,'agent_calls':3},'function_tasks':{'current':None,'accepted':[]}}
        write_json(run/'state.json',saved)
        with patch.object(self.store,'_resume_args',return_value=['run','--resume']):
            self.assertIn('checks',self.store.detail(task['id'])['actions'])
            self.store.action(task['id'],'checks',{'additional_checks':['python verify.py']})
            self.store.action(task['id'],'checks',{'additional_checks':['python verify.py']})
        state=json.loads((run/'state.json').read_text())
        self.assertEqual(state['checks'],['git diff --check','python verify.py'])
        self.assertEqual(state['usage'],saved['usage'])
        self.assertEqual(state['function_tasks'],saved['function_tasks'])
        self.assertEqual(state['check_changes'][0]['added'],['python verify.py'])
        self.assertEqual(len(state['check_changes']),1)
        self.assertEqual(self.store._get(task['id'])['resume_argv'],['run','--resume'])

    def test_append_checks_restores_checkpoint_if_metadata_save_fails(self):
        task=self.create();run=Path(task['run_dir']);run.mkdir()
        (run/'requirement.md').write_text('saved requirement')
        write_json(run/'state.json',{'cwd':str(self.project),'status':'stopped','checks':[]})
        before=(run/'state.json').read_bytes()
        with patch.object(self.store,'_resume_args',return_value=['run','--resume']), \
                patch.object(self.store,'_save',side_effect=OSError('disk failure')):
            with self.assertRaises(TaskError):
                self.store.action(task['id'],'checks',{'additional_checks':['python verify.py']})
        self.assertEqual((run/'state.json').read_bytes(),before)

    def test_correct_checks_withdraws_only_unreferenced_additions_and_keeps_history(self):
        fixed = 'git diff --check'
        referenced = 'node --test tests/original.cjs'
        mistaken = 'watcher 可调用chrome进行验收'
        kept = 'node --test tests/layout.cjs'
        replacement = 'node --test /tmp/aud-browser.cjs'
        task = self.create(checks=[fixed])
        run = Path(task['run_dir'])
        run.mkdir()
        (run/'requirement.md').write_text('saved original requirement')
        saved = {'cwd': str(self.project), 'status': 'action_required', 'tree': 'candidate',
                 'checks': [fixed], 'usage': {'elapsed_s': 42, 'agent_calls': 3},
                 'function_tasks': {'current': {'id': 'V2-Verify', 'check_ids': ['check:2'],
                                                'criterion_ids': ['req:1:2']}}}
        write_json(run/'state.json',saved)
        with patch.object(self.store,'_resume_args',return_value=['run','--resume']):
            self.store.action(task['id'],'checks',{'additional_checks':[referenced, mistaken, kept]})
            view = self.store.detail(task['id'])
            tokens = {index: token for token, index in view['removable_checks'].items()}
            self.assertEqual(set(tokens), {2, 3})
            for protected in (fixed, referenced):
                with self.assertRaises(TaskError):
                    self.store.action(task['id'],'checks',{'remove_checks':[sha256(protected.encode()).hexdigest()]})
            updated = self.store.action(task['id'],'checks',{
                'remove_checks':[tokens[2]], 'additional_checks':[replacement]})
        self.assertEqual(updated['checks'], [fixed, referenced, kept, replacement])
        state=json.loads((run/'state.json').read_text())
        self.assertEqual({key:state[key] for key in ('tree', 'usage', 'function_tasks')},
                         {key:saved[key] for key in ('tree', 'usage', 'function_tasks')})
        self.assertEqual(state['check_changes'][-1]['removed'], [{'index': 2, 'command': mistaken}])
        self.assertEqual(state['check_changes'][-1]['added'], [replacement])
        self.assertEqual(state['check_changes'][-1]['target'],
                         {'task_id': 'V2-Verify', 'criterion_ids': ['req:1:2'],
                          'tree': 'candidate', 'cycle': 1})

    def test_logs_are_bounded_redacted_and_reject_paths_and_symlinks(self):
        task = self.create()
        run = Path(task['run_dir'])
        run.mkdir()
        (run / '001-worker.log').write_text('x' * 100000 + '\npassword=secret-value')
        (run / 'monitor.log').symlink_to('/etc/passwd')
        logs = self.store.logs(task['id'])
        self.assertNotIn('monitor.log', logs['files'])
        self.assertLessEqual(len(logs['content'].encode()), 65536)
        self.assertNotIn('secret-value', logs['content'])
        archived = '001-check-01-attempt-001.log'
        (run / archived).write_text('original failed check\n')
        self.assertEqual(self.store.logs(task['id'], archived)['content'], 'original failed check\n')
        with self.assertRaises(TaskError):
            self.store.logs(task['id'], '../../etc/passwd')

    def test_host_and_csrf_checks_and_http_workflow(self):
        with ConsoleServer(('127.0.0.1', 0), self.store) as server:
            worker = threading.Thread(target=server.serve_forever, daemon=True)
            worker.start()
            port = server.server_address[1]

            def request(method, path, body=None, headers=None):
                connection = HTTPConnection('127.0.0.1', port, timeout=5)
                connection.request(method, path, json.dumps(body) if body is not None else None, headers or {})
                response = connection.getresponse()
                status, payload = response.status, response.read()
                connection.close()
                return status, payload
            try:
                status, page = request('GET', '/')
                self.assertEqual(status, 200)
                self.assertIn('开发控制台'.encode(), page)
                self.assertEqual(request('GET', '/api/config', headers={'Host': 'evil.example'})[0], 403)
                config = json.loads(request('GET', '/api/config')[1])
                headers = {'Content-Type': 'application/json', 'X-Console-Token': config['csrf_token']}
                data = {'title': 'HTTP task <script>', 'requirement': 'build it', 'cwd': str(self.project)}
                self.assertEqual(request('POST', '/api/tasks', data, {'Content-Type': 'application/json'})[0], 403)
                self.assertEqual(request('POST', '/api/tasks', data, {**headers, 'X-Console-Token': 'é'})[0], 403)
                self.assertEqual(request('POST', '/api/tasks', data, {**headers, 'Origin': 'https://evil.example'})[0], 403)
                status, payload = request('POST', '/api/tasks', data, headers)
                self.assertEqual(status, 201)
                ident = json.loads(payload)['id']
                status, payload = request('POST', f'/api/tasks/{ident}/cancel', {}, headers)
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(payload)['status'], 'cancelled')
                self.assertEqual(request('GET', '/api/tasks/missing/logs')[0], 404)
                self.assertEqual(request('GET', '/api/overview')[0], 200)
                status, fragment = request('GET', '/fragments/migrate.html')
                self.assertEqual(status, 200)
                self.assertIn(b'id="migrate-submit"', fragment)
                original = self.create(workflow='review-first')
                run = Path(original['run_dir'])
                run.mkdir()
                write_json(run / 'state.json', {'status': 'stopped', 'cwd': str(self.project),
                                                'usage': {'elapsed_s': 3, 'agent_calls': 1}})
                write_json(run / 'report.json', {'status': 'stopped', 'rounds': 1,
                                                 'summary': 'Stopped', 'stop_reason': 'stopped'})
                (run / 'supervisor.lock').touch()
                migration = f"/api/tasks/{original['id']}/migrate"
                self.assertEqual(request('POST', migration, {})[0], 403)
                status, payload = request('POST', migration, {}, headers)
                self.assertEqual(status, 200)
                migrated = json.loads(payload)
                self.assertEqual(migrated['migrated_from'], original['id'])
                self.assertEqual(migrated['status'], 'queued')
                self.assertEqual(request('GET', f"/tasks/{migrated['id']}")[0], 200)
            finally:
                server.shutdown()
                worker.join(timeout=5)

    def test_real_cli_launch_pause_continue_stop_and_resume(self):
        binaries = self.root / 'bin'
        binaries.mkdir()
        fake = binaries / 'codex'
        # Native provider fixture: consume stdin and emit a valid unfinished verdict.
        # It never invokes a model. Slow turns let us exercise live process controls.
        fake.write_text(f'''#!{sys.executable}
import json, sys, time
from pathlib import Path
sys.stdin.read()
Path('agent-started').write_text('yes')
print('local fixture started', flush=True)
time.sleep(0.5)
print(json.dumps({{'status':'continue','scope':'requirement','summary':'仍在实现','done':[],
                  'gaps':['需要继续工作'],'next_actions':['继续实现'],'blockers':[],'evidence':[]}}), flush=True)
''')
        fake.chmod(0o700)
        with patch.dict(os.environ, {'PATH': str(binaries) + os.pathsep + os.environ['PATH']}):
            task = self.create(auto_start=True, review_isolation='provider')
            ident = task['id']
            run = Path(task['run_dir'])
            self.wait_for(lambda: self.store.detail(ident)['status'] == 'running')
            self.wait_for(lambda: (self.project / 'agent-started').exists())
            # A running turn must be visible before its final per-round log exists.
            self.wait_for(lambda: any('local fixture started' in e['text']
                                     for e in self.store.detail(ident)['activity']['events']))
            self.assertFalse((run / '001-worker.log').exists())
            restored = TaskStore(self.root / 'data', self.project)
            self.assertEqual(restored.detail(ident)['status'], 'running')
            waiting = self.create(auto_start=True)
            self.assertEqual(waiting['status'], 'queued')
            self.assertIn('已有任务执行中', waiting['launch_error'])
            self.store.action(ident, 'pause')
            self.wait_for(lambda: self.store.detail(ident)['status'] == 'paused')
            paused = self.store.detail(ident)
            self.assertGreater(paused['resources']['process_count'], 0)
            self.assertTrue(paused['git_history']['enabled'])
            self.assertTrue(paused['git_checkpoints'][0]['commit'])
            self.assertEqual(paused['git_checkpoints'][0]['role'], 'worker')
            self.store.action(ident, 'continue')
            self.wait_for(lambda: self.store.detail(ident)['status'] == 'running')
            self.store.action(ident, 'stop')
            self.wait_for(lambda: self.store.detail(ident)['status'] == 'stopped')
            self.wait_for(lambda: not self.store._launcher_alive(self.store._get(ident)))
            self.assertIn('resume', self.store.detail(ident)['actions'])
            self.store.action(ident, 'resume')
            self.wait_for(lambda: self.store.detail(ident)['status'] == 'running')
            self.store.action(ident, 'stop')
            self.wait_for(lambda: self.store.detail(ident)['status'] == 'stopped')
            self.wait_for(lambda: ident not in self.store._children)
            self.assertEqual(json.loads((run / 'report.json').read_text())['status'], 'stopped')
            self.assertFalse((run / 'process.json').exists())
            self.assertIn('console.log', self.store.logs(ident)['files'])


class MetricsTests(unittest.TestCase):
    def test_real_sampling_and_descendant_aggregation(self):
        with tempfile.TemporaryDirectory() as tmp:
            sample = Metrics(Path(tmp)).sample()
            self.assertGreater(sample['memory_total'], 0)
            self.assertGreater(sample['disk_total'], 0)
            self.assertIn(os.getpid(), sample['processes'])
            tree = process_tree(sample['processes'], [os.getpid()])
            self.assertGreater(tree['rss_bytes'], 0)
            self.assertGreaterEqual(tree['process_count'], 1)
        tree = process_tree({10:{'ppid':1,'rss_bytes':100,'cpu_percent':10},
                             11:{'ppid':10,'rss_bytes':200,'cpu_percent':20},
                             12:{'ppid':11,'rss_bytes':300,'cpu_percent':30},
                             13:{'ppid':1,'rss_bytes':400,'cpu_percent':40}}, [10, 11])
        self.assertEqual(tree, {'process_count':3,'rss_bytes':600,'cpu_percent':60})


if __name__ == '__main__':
    unittest.main()
