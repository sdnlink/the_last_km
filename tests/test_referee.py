"""The exceptional Referee recovers scheduling, never substitutes for acceptance."""
import json
import os
import shlex
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from auto_monitor import referee
from auto_monitor.storage import write_json
from auto_monitor.local_tests import command as local_test_command
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.workspace import workspace_fingerprint
from tests.test_function_assignment_ids import final_task
from tests.test_function_dispatch import CHECK, FunctionWorker, plan, result, task, verification_task
from tests.test_review_first import approve_requirement_coverage
from tests.test_supervisor import ScriptedProvider


def decision(action, **extra):
    return {'verdict': {}, 'text': json.dumps({
        'action': action, 'summary': 'Recover the interrupted original plan',
        'instructions': 'Preserve the candidate and accepted work; diagnose the saved failure before continuing.',
        'evidence': ['Watcher incident and saved round log'], **extra})}


def planning(first, remaining=None):
    response = plan(first)
    body = json.loads(response['text'])
    body['function_plan'] = remaining or [first]
    response['text'] = json.dumps(body)
    return response


def review_failure(ident='F1'):
    return {**result(ident, 'changes_required'), 'exit_code': 1, 'text': 'connection interrupted'}


class RefereeTests(unittest.TestCase):
    def test_observation_review_names_the_historical_test_when_no_receipt_matches(self):
        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []))
        monitor.function_tasks.current = {'id': 'VERIFY', 'module_id': 'main'}
        path = 'tests/test_prior.py'
        tree = 'a' * 40
        historical = SimpleNamespace(role='worker', index=1, watcher_result={'candidate_checks': {
            'context': {'task': {'module_id': 'main', 'review_test': {'path': path}}}}})
        worker = SimpleNamespace(role='worker', index=2, tree='current',
                                 verdict=SimpleNamespace(task_id='VERIFY', blockers=[f'{path} 尚未执行']),
                                 watcher_result={'candidate_checks': {'digest': 'receipt'}})
        review = SimpleNamespace(role='reviewer', index=2, watcher_result={},
                                 verdict=SimpleNamespace(blockers=[f'{tree} 缺少执行回执'], field_handoffs=[]))
        with (patch.object(monitor, '_supplemental_check_context'),
              patch.object(monitor, '_observation_check_options', return_value=[
                  {'path': 'tests/test_other.py', 'git_trees': [tree]}]),
              patch.object(monitor, '_write_state'), patch.object(monitor, '_event')):
            self.assertTrue(monitor._request_observation_review(worker, review, [historical, worker, review]))
        saved = review.watcher_result['observation_review']
        self.assertEqual(saved['tests'], [path])
        self.assertEqual(saved['trees'], [tree])
        self.assertEqual(saved['options'], [])

    def test_observation_review_ignores_passed_checks_on_unrelated_saved_trees(self):
        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []))
        monitor.function_tasks.current = {'id': 'VERIFY', 'module_id': 'main', 'inputs': f'保存树 {"a" * 40}'}
        worker = SimpleNamespace(role='worker', index=2, verdict=SimpleNamespace(task_id='VERIFY', blockers=[]),
                                 watcher_result={'candidate_checks': {'digest': 'receipt'}})
        review = SimpleNamespace(role='reviewer', index=2, watcher_result={},
                                 verdict=SimpleNamespace(blockers=['原保存树缺少实测'], field_handoffs=[]))
        with (patch.object(monitor, '_supplemental_check_context'),
              patch.object(monitor, '_observation_check_options', return_value=[
                  {'path': 'tests/test_other.py', 'git_trees': ['b' * 40]}])):
            self.assertFalse(monitor._request_observation_review(worker, review, [worker, review]))
        self.assertNotIn('observation_review', review.watcher_result)

    def test_bound_observations_keep_original_assertions_and_record_values(self):
        from auto_monitor import check_git_tree

        if not shutil.which('cargo'):
            self.skipTest('Cargo is unavailable')
        worker, initial, checks, _ = self.git_tree_scenario()
        (self.root / 'Cargo.toml').write_text('[package]\nname = "observation-test"\nversion = "0.1.0"\nedition = "2021"\n')
        (self.root / 'Cargo.lock').write_text('version = 3\n\n[[package]]\nname = "observation-test"\nversion = "0.1.0"\n')
        (self.root / 'tests').mkdir()
        (self.root / 'src').mkdir()
        (self.root / 'src/lib.rs').touch()
        path = 'tests/observe.rs'
        anchor = '    assert_eq!(value, 42);'
        original = ('#[test]\nfn observes_original_value() {\n    let value = 42;\n'
                    + anchor + '\n    assert!(Err::<(), _>("expected error").is_err());\n}\n')
        (self.root / path).write_text(original)
        def git(*args):
            return subprocess.check_output(['git', '-C', str(self.root), *args], text=True).strip()

        git('add', '.')
        git('commit', '-qm', 'commit approved observation test')
        tree, blob = git('rev-parse', 'HEAD^{tree}'), git('rev-parse', 'HEAD:' + path)
        request = {'git_tree': tree, 'base': ''}
        base = local_test_command(self.root, path)
        observations = [{'line': anchor, 'values': ['value']},
                        {'line': '    assert!(Err::<(), _>("expected error").is_err());', 'values': []}]
        command = check_git_tree.supplemental_command(self.root, base, request, set(), observations=observations)
        self.assertIsNone(check_git_tree.supplemental_command(
            self.root, base, request, {command}, observations=observations))
        registered = check_git_tree.supplemental_command(self.root, base, request, set())
        checks.append(registered)
        unbound = result('VERIFY', 'changes_required')
        unbound['verdict'].update(blockers=[f'{tree} 的 {path} 缺少观测日志'], field_handoffs=[{
            'kind': 'observation', 'title': '采集结果原值', 'owner': 'Watcher',
            'evidence_needed': '计数和错误原值',
        }])
        requested = result('VERIFY', 'changes_required', gaps=['已通过的原专项缺少计数和异常原值'])
        requested['verdict']['supplemental_checks'] = [
            {'path': path, 'audit_id': 'AUD-1', 'criterion_id': 'main:1',
             'git_tree': tree, 'test_blob': blob, 'observations': observations},
        ]
        invalid = result('VERIFY', 'changes_required', gaps=['观测位置待核对'])
        invalid['verdict']['supplemental_checks'] = [{**requested['verdict']['supplemental_checks'][0],
            'observations': [{'line': '    assert_eq!(value, 41);', 'values': ['value']}]}]
        approved = result('VERIFY', 'accepted')
        approved['verdict']['issue_resolutions'] = [
            {'id': 'AUD-1', 'summary': '原断言和日志均已核对', 'evidence': ['check:001-check-05.log']}]
        settings = dict(checks=checks, git_history='required', max_rounds=1,
                        quality_policy={'protect_tests': True, 'verified_progress': False})
        fixed_checks = list(checks)
        first_reviewer = ScriptedProvider('reviewer', [initial, unbound])
        monitor = self.monitor(worker, first_reviewer, **settings)
        monitor.audit.record(['已通过的原专项缺少计数和异常原值'], 1, ['main'])
        queue_review = monitor._request_observation_review
        observation_options = monitor._observation_check_options

        def include_unrelated_options(receipt):
            matching = observation_options(receipt)
            return [*matching, {**matching[0], 'path': 'tests/unrelated.rs'},
                    {**matching[0], 'git_trees': ['f' * 40], 'log': 'unrelated-tree.log'}]

        def stop_after_scheduling(*args, **kwargs):
            if queue_review(*args, **kwargs):
                raise KeyboardInterrupt()
            return False

        with (patch.object(monitor, '_observation_check_options', side_effect=include_unrelated_options),
              patch.object(monitor, '_request_observation_review', side_effect=stop_after_scheduling),
              self.assertRaises(KeyboardInterrupt)):
            monitor.run()
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(len(first_reviewer.calls), 2)

        worker = FunctionWorker('worker', [])
        reviewer = ScriptedProvider('reviewer', [invalid, requested, approved])
        monitor = self.monitor(worker, reviewer, resume=True, **settings)
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertFalse(worker.calls)
        self.assertEqual(len(reviewer.calls), 3)
        self.assertIn('Watcher 要求在原候选补审观测证据', reviewer.calls[0]['prompt'])
        self.assertIn(blob, reviewer.calls[0]['prompt'])
        self.assertNotIn('tests/unrelated.rs', reviewer.calls[0]['prompt'])
        self.assertNotIn('unrelated-tree.log', reviewer.calls[0]['prompt'])
        self.assertIn('观测位置在原测试中须恰好出现一次', reviewer.calls[1]['prompt'])
        self.assertFalse((self.run_dir / 'field-handoff.json').exists())
        self.assertEqual(monitor.config.checks, fixed_checks)
        receipt = next(row for row in report.records if row.role == 'worker').watcher_result['candidate_checks']
        self.assertEqual(receipt['context']['supplemental_checks'][0]['command'], command)
        output = (self.run_dir / '001-check-05.log').read_text()
        self.assertIn('watcher_observation=1 value=42', output)
        self.assertIn('watcher_observation=2 result="expected error"', output)
        self.assertIn('source_verified=true', output)
        self.assertEqual((self.root / path).read_text(), original)

    def test_receipt_wait_requires_a_bound_executable_handoff(self):
        from auto_monitor import field_handoff

        pending = {'id': '1', 'kind': 'observation', 'capability': 'storage-observation'}
        self.assertFalse(field_handoff.has_executable_wait({'items': [pending]}))
        bound = {**pending, 'executor_task': 'child'}
        self.assertTrue(field_handoff.has_executable_wait({'items': [bound]}))
        self.assertFalse(field_handoff.has_executable_wait({'items': [bound], 'failed_cases': {'1': {}}}))

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name) / 'project'
        self.root.mkdir()
        self.run_dir = self.root / 'run'
        (self.root / 'app.py').write_text('def parse_input(): return 0\n')
        environment = patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(Path(temporary.name) / 'private')})
        environment.start()
        self.addCleanup(environment.stop)

    def monitor(self, worker, reviewer, **options):
        settings = dict(referee=True, workflow='review-first', function_dispatch=True,
            full_function_plan=True, git_history='off', run_dir=self.run_dir,
            checks=[CHECK], retry_delay_s=0, max_rounds=5, review_every=100)
        settings.update(options)
        return Supervisor(RunConfig('Implement the original requirement completely', self.root,
            worker, reviewer=reviewer, **settings), log=lambda _: None)

    def worker(self):
        return FunctionWorker('worker', [{**result('F1', 'done', status='done'), 'touch': 'app.py'}])

    def journal(self):
        return referee.Journal(self.run_dir).read()['decisions']

    def git_tree_scenario(self):
        def git(*args):
            return subprocess.check_output(['git', '-C', str(self.root), *args], text=True).strip()

        git('init', '-q')
        git('config', 'user.name', 'Test')
        git('config', 'user.email', 'test@local')
        template = ('import unittest\nfrom app import parse_input\n'
                    'class Behavior(unittest.TestCase):\n'
                    '    def test_value(self):\n'
                    '        print(f"observed={parse_input()}")\n'
                    '        self.assertIn(parse_input(), [0, 42])\n')
        for name in ('test_behavior.py', 'test_registered.py'):
            (self.root / name).write_text(template)
        git('add', '.')
        git('commit', '-qm', 'registered candidate')
        tree = git('rev-parse', 'HEAD^{tree}')
        (self.root / 'app.py').write_text('def parse_input(): return 42\n')
        git('commit', '-qam', 'current workspace')
        head = git('rev-parse', 'HEAD')
        checks = ['git diff --check', local_test_command(self.root, 'test_behavior.py'),
                  local_test_command(self.root, 'test_registered.py') + ' --git-tree ' + shlex.quote(tree)]
        task = {**verification_task('VERIFY'), 'delivery_scope': 'function',
                'check_ids': ['check:1', 'check:2', 'check:3']}
        final = {**verification_task('FINAL', depends=['VERIFY']), 'check_ids': ['check:1', 'check:2']}
        requests = [{'check_id': 'check:1', 'git_tree': tree, 'base': head},
                    {'check_id': 'check:2', 'git_tree': tree, 'base': ''}]
        worker = FunctionWorker('worker', [result('VERIFY', 'done')])
        return worker, planning(task, [task, final]), checks, requests

    def assert_candidate_resumed(self, report, worker, reviewer, requests):
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(worker.calls), 1)
        candidate = next(row for row in report.records if row.role == 'worker')
        receipt = candidate.watcher_result['candidate_checks']
        self.assertTrue(receipt['passed'], receipt)
        self.assertEqual([row.index for row in report.records if row.role == 'reviewer'], [1, 1])
        for request, check in zip(requests, receipt['checks'][-2:]):
            self.assertIn(request['git_tree'], check['command'])
            self.assertIn(request['check_id'], reviewer.calls[-1]['prompt'])
            self.assertIn(check['log'], reviewer.calls[-1]['prompt'])
        self.assertIn('observed=42', (self.run_dir / '001-check-02.log').read_text())
        self.assertIn('observed=0', (self.run_dir / '001-check-05.log').read_text())
        self.assertIn('source_verified=true', (self.run_dir / '001-check-05.log').read_text())
        self.assertIn('return 42', (self.root / 'app.py').read_text())
        summary = json.JSONDecoder().raw_decode(
            reviewer.calls[-1]['prompt'].split('exact submitted candidate:\n', 1)[1])[0]
        self.assertEqual(summary['task_id'], 'VERIFY')
        self.assertEqual(summary['checks'][1]['check_ids'], ['check:2'])
        self.assertNotIn('git_trees', summary['checks'][1])
        self.assertEqual(summary['checks'][2]['git_trees'], [requests[1]['git_tree']])
        self.assertEqual(summary['checks'][-1]['check_ids'], ['check:2'])
        self.assertEqual(summary['checks'][-2]['base'], requests[0]['base'])
        self.assertEqual(summary['not_run'], [])

    def test_reviewer_schedules_approved_checks_on_exact_tree(self):
        worker, initial, checks, requests = self.git_tree_scenario()
        requested = result('VERIFY', 'changes_required', gaps=['候选缺少正式回执'])
        requested['verdict']['git_tree_checks'] = requests
        reviewer = ScriptedProvider('reviewer', [initial, requested, result('VERIFY', 'accepted')])
        report = self.monitor(worker, reviewer, checks=checks, git_history='required', max_rounds=1).run()
        self.assert_candidate_resumed(report, worker, reviewer, requests)

    def test_unavailable_git_tree_evidence_keeps_independent_assignment_running(self):
        _, initial, checks, _ = self.git_tree_scenario()
        first, final = json.loads(initial['text'])['function_plan']
        independent = {**verification_task('INDEPENDENT'), 'delivery_scope': 'function', 'check_ids': ['check:2']}
        final['depends_on'].append('INDEPENDENT')
        blocked = result('VERIFY', 'changes_required')
        blocked['verdict'].update(blockers=['指定保存树的专项检查尚未登记'], repair_steps=[])
        worker = FunctionWorker('worker', [result('VERIFY', 'done'), result('INDEPENDENT', 'done')])
        reviewer = ScriptedProvider('reviewer', [
            planning(first, [first, independent, final]), blocked, decision('wait', wait_for='operator'),
            result('INDEPENDENT', 'accepted'),
        ])
        monitor = self.monitor(worker, reviewer, checks=checks, git_history='required', max_rounds=2)
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual([row['task']['id'] for row in monitor.function_tasks.accepted], ['INDEPENDENT'])
        self.assertEqual(monitor.function_tasks.current['id'], 'VERIFY')
        self.assertEqual(len(worker.calls), 2)

    def test_publication_plan_uses_git_tree_and_reuses_its_approved_receipt(self):
        _, initial, checks, _ = self.git_tree_scenario()
        head_tree = subprocess.check_output(
            ['git', '-C', str(self.root), 'rev-parse', 'HEAD^{tree}'], text=True).strip()
        (self.root / 'app.py').write_text('def parse_input(): return 99\n')
        plan_body = json.loads(initial['text'])
        first, final = plan_body['function_plan']
        first['publication_check_ids'] = ['check:2']
        second = {**first, 'id': 'NEXT', 'depends_on': ['VERIFY']}
        final['depends_on'] = ['NEXT']
        worker = FunctionWorker('worker', [result('VERIFY', 'done'), result('NEXT', 'done')])
        reviewer = ScriptedProvider('reviewer', [planning(first, [first, second, final]),
            result('VERIFY', 'accepted'), result('NEXT', 'accepted')])
        report = self.monitor(worker, reviewer, checks=checks, git_history='required', max_rounds=2,
                              quality_policy={'reusable_check_ids': ['check:2']}).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        candidates = [row.watcher_result['candidate_checks'] for row in report.records if row.role == 'worker']
        self.assertEqual(len(candidates), 2)
        for candidate in candidates:
            self.assertTrue(candidate['passed'])
            self.assertEqual(candidate['context']['publication_tree'], head_tree)
            self.assertIn(head_tree, candidate['checks'][1]['command'])
            log = (self.run_dir / candidate['checks'][1]['log']).read_text()
            self.assertIn('project_root=', log)
            self.assertIn('observed=42', log)
        self.assertEqual(candidates[1]['checks'][1]['reused_from'], '001-check-02.log')
        self.assertIn('return 99', (self.root / 'app.py').read_text())

    def test_publication_receipts_cover_aliases_and_declared_local_tests(self):
        _, initial, checks, _ = self.git_tree_scenario()
        _, final = json.loads(initial['text'])['function_plan']
        source = (self.root / 'test_behavior.py').read_text()
        command = local_test_command(self.root, 'test_fresh.py')
        checks = [checks[0], command, command]
        first = {**task('VERIFY', 'app.py'), 'test_files': ['test_fresh.py'],
                 'check_ids': ['check:1', 'check:2', 'check:3', 'auto:1'],
                 'publication_check_ids': ['check:1', 'auto:1']}
        worker = FunctionWorker('worker', [{**result('VERIFY', 'done'),
            'writes': {'app.py': 'def parse_input(): return 0\n', 'test_fresh.py': source}}])
        reviewer = ScriptedProvider('reviewer', [planning(first, [first, final]), result('VERIFY', 'accepted')])
        options = dict(checks=checks, git_history='required', max_rounds=1)
        monitor = self.monitor(worker, reviewer, **options)
        with patch.object(monitor, '_advance_function', side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                monitor.run()
        published = monitor.git_history.head
        worker, reviewer = FunctionWorker('worker', []), ScriptedProvider('reviewer', [])
        monitor = self.monitor(worker, reviewer, resume=True, **options)
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(monitor.git_history.head, published)
        self.assertFalse(worker.calls or reviewer.calls)
        accepted = monitor.function_tasks.accepted[0]
        self.assertEqual(accepted['verification']['auto:1'], '001-check-02.log')
        self.assertEqual(accepted['verification']['check:2'], accepted['verification']['auto:1'])
        self.assertEqual(accepted['verification']['check:3'], accepted['verification']['auto:1'])
        review = next(row for row in report.records if row.role == 'reviewer')
        self.assertEqual(review.watcher_result['local_tests'], {command: '001-check-02.log'})
        committed = subprocess.check_output(['git', '-C', str(self.root), 'show', 'HEAD:test_fresh.py'], text=True)
        self.assertEqual(committed, source)

    def test_read_only_evidence_reexecutes_original_test_on_its_accepted_publication(self):
        _, _, checks, _ = self.git_tree_scenario()
        source = ('import unittest\nfrom app import parse_input\n'
                  'class Published(unittest.TestCase):\n'
                  '    def test_value(self):\n'
                  '        print(f"publication_value={parse_input()}")\n'
                  '        print("sample " * 2600)\n'
                  '        self.assertIn(parse_input(), [0, 42])\n')
        first = {**task('BUILD', 'app.py'), 'test_files': ['test_fresh.py'], 'check_ids': ['check:1', 'auto:1']}
        newer = {**task('NEWER', 'app.py', depends=['BUILD']),
                 'check_ids': ['check:2'],
                 'verification': ['Given the rebuilt version | When parsing input | Then return 42']}
        evidence = {**verification_task('PROOF', depends=['BUILD', 'NEWER']), 'delivery_scope': 'function',
                    'publication_source_task': 'BUILD', 'publication_check_ids': ['regression:1'],
                    'check_ids': ['regression:1']}
        final = {**verification_task('FINAL', depends=['PROOF']), 'check_ids': ['check:2']}
        worker = FunctionWorker('worker', [
            {**result('BUILD', 'done'), 'writes': {'app.py': 'def parse_input(): return 0\n', 'test_fresh.py': source}},
            {**result('NEWER', 'done'), 'writes': {'app.py': 'def parse_input(): return 42\n'}},
            result('PROOF', 'done')])
        reviewer = ScriptedProvider('reviewer', [planning(first, [first, newer, evidence, final]),
            result('BUILD', 'accepted'), result('NEWER', 'accepted'), result('PROOF', 'accepted')])
        monitor = self.monitor(worker, reviewer, checks=checks[:2], git_history='required', max_rounds=3)
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual([row['task']['id'] for row in monitor.function_tasks.accepted], ['BUILD', 'NEWER', 'PROOF'])
        candidate = next(row for row in report.records if row.role == 'worker' and row.index == 3)
        receipt = candidate.watcher_result['candidate_checks']
        self.assertTrue(receipt['passed'])
        binding = receipt['context']['publication_source']
        self.assertEqual(binding['task_id'], 'BUILD')
        self.assertNotEqual(binding['commit'], monitor.git_history.business_head['commit'])
        log = monitor.function_tasks.accepted[-1]['verification']['regression:1']
        output = (self.run_dir / log).read_text()
        self.assertIn('publication_value=0', output)
        self.assertIn(f"git_tree={binding['tree']} exit_code=0 source_verified=true", output)

    def test_final_publication_receipt_survives_cleanup_and_a_missing_log(self):
        from auto_monitor import recovery_wait

        _, initial, checks, _ = self.git_tree_scenario()
        first, final = json.loads(initial['text'])['function_plan']
        final['publication_check_ids'] = ['check:2']
        worker = FunctionWorker('worker', [result('VERIFY', 'done'), result('FINAL', 'done', status='done')])
        reviewer = ScriptedProvider('reviewer', [planning(first, [first, final]),
            result('VERIFY', 'accepted'), result('FINAL', 'accepted', status='done')])
        options = dict(checks=checks, git_history='required', max_rounds=2)
        monitor = self.monitor(worker, reviewer, **options)
        with patch.object(monitor, '_close_delivered_sessions', return_value=['cleanup interrupted']):
            report = monitor.run()
        self.assertEqual(report.status, 'recovery_failed', report.summary)
        state = json.loads((self.run_dir / 'state.json').read_text())
        self.assertTrue(recovery_wait.controller_cleanup(self.run_dir, state))
        marker = json.loads((self.run_dir / 'delivery-cleanup.json').read_text())
        (self.run_dir / marker['receipt']['passed_commands'][marker['receipt']['context']['commands'][1]]).unlink()
        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []),
                               resume=True, **options)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertIn('git_tree=', (self.run_dir / '002-check-02-attempt-001.log').read_text())

    def test_protected_supplemental_test_can_run_on_the_current_publication_tree(self):
        worker, initial, checks, _ = self.git_tree_scenario()
        head_tree = subprocess.check_output(
            ['git', '-C', str(self.root), 'rev-parse', 'HEAD^{tree}'], text=True).strip()
        (self.root / 'app.py').write_text('def parse_input(): return 0\n')
        requested = result('VERIFY', 'changes_required', gaps=['发布候选缺少原专项回执'])
        requested['verdict']['supplemental_checks'] = [
            {'criterion_id': 'main:1', 'audit_id': 'AUD-1', 'path': 'test_behavior.py', 'git_tree': head_tree}]
        accepted = result('VERIFY', 'accepted')
        accepted['verdict']['issue_resolutions'] = [
            {'id': 'AUD-1', 'summary': '发布树专项已通过', 'evidence': ['check:001-check-04.log']}]
        reviewer = ScriptedProvider('reviewer', [initial, requested, accepted])
        monitor = self.monitor(worker, reviewer, checks=checks, git_history='required', max_rounds=1,
                               quality_policy={'protect_tests': True, 'verified_progress': False})
        monitor.audit.record(['发布候选缺少原专项回执'], 1, ['main'])
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertIn('observed=0', (self.run_dir / '001-check-02.log').read_text())
        self.assertIn('observed=42', (self.run_dir / '001-check-04.log').read_text())
        self.assertIn('git_tree=' + head_tree, (self.run_dir / '001-check-04.log').read_text())

    def test_protected_test_runs_on_a_historical_tree_without_a_check_catalog_edit(self):
        worker, initial, checks, _ = self.git_tree_scenario()
        def git(*args):
            return subprocess.check_output(['git', '-C', str(self.root), *args], text=True).strip()

        tree, blob = git('rev-parse', 'HEAD~1^{tree}'), git('rev-parse', 'HEAD~1:test_behavior.py')
        requested = result('VERIFY', 'changes_required', gaps=['历史候选缺少正式专项回执'])
        requested['verdict']['supplemental_checks'] = [
            {'path': 'test_behavior.py', 'criterion_id': 'main:1', 'audit_id': 'AUD-1',
             'git_tree': tree, 'test_blob': blob},
        ]
        accepted = result('VERIFY', 'accepted')
        accepted['verdict']['issue_resolutions'] = [
            {'id': 'AUD-1', 'summary': '历史树专项已通过', 'evidence': ['check:001-check-04.log']}]
        reviewer = ScriptedProvider('reviewer', [initial, requested, accepted])
        monitor = self.monitor(worker, reviewer, checks=checks, git_history='required', max_rounds=1,
                               quality_policy={'protect_tests': True, 'verified_progress': False})
        monitor.audit.record(['历史候选缺少正式专项回执'], 1, ['main'])
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(monitor.config.checks, checks)
        log = (self.run_dir / '001-check-04.log').read_text()
        self.assertIn(f'git_tree={tree} test_blob={blob}', log)
        self.assertIn('observed=0', log)

    def test_protected_setup_revision_runs_only_in_an_independently_reviewed_copy(self):
        worker, initial, checks, _ = self.git_tree_scenario()
        path = self.root / 'test_setup.py'
        original = '        actual = int("old")'
        replacement = '        data = "42"\n        actual = int(data)'
        source = ('import unittest\nclass Behavior(unittest.TestCase):\n'
                  '    def test_value(self):\n' + original + '\n        self.assertEqual(actual, 42)\n')
        path.write_text(source)
        git = lambda *args: subprocess.check_output(['git', '-C', str(self.root), *args], text=True).strip()
        git('add', path.name)
        git('commit', '-qm', 'protected test')
        tree, blob = git('rev-parse', 'HEAD^{tree}'), git('rev-parse', 'HEAD:' + path.name)
        request = result('VERIFY', 'changes_required', gaps=['准备失败，仍需验证原断言'])
        request['verdict']['supplemental_checks'] = [{
            'criterion_id': 'main:1', 'audit_id': 'AUD-1', 'path': path.name, 'git_tree': tree,
            'setup_revision': {'test_blob': blob, 'original': original, 'replacement': replacement},
        }]
        approval = {'verdict': {}, 'text': json.dumps({'approved': True, 'summary': '原行为和断言保留'})}
        reviewer = ScriptedProvider('reviewer', [initial, request, approval, result('VERIFY', 'accepted')])
        monitor = self.monitor(worker, reviewer, checks=checks, git_history='required', max_rounds=1,
                               quality_policy={'protect_tests': True, 'verified_progress': False})
        monitor.audit.record(['缺少原行为的专项回执'], 1, ['main'])
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(reviewer.calls[2]['session_id'], '')
        self.assertTrue(reviewer.calls[2]['read_only'])
        receipt = next(row.watcher_result['candidate_checks'] for row in report.records if row.role == 'worker')
        proof = receipt['context']['supplemental_checks'][0]['setup_approval']
        self.assertEqual(proof['original_blob'], blob)
        log = (self.run_dir / receipt['checks'][-1]['log']).read_text()
        self.assertIn('test_setup_blob=' + proof['revised_blob'], log)
        self.assertIn('source_verified=true', log)
        self.assertEqual(path.read_text(), source)
        self.assertEqual(git('rev-parse', 'HEAD:' + path.name), blob)

    def test_resume_applies_a_saved_local_check_request_without_reasking_reviewer(self):
        worker, initial, checks, requests = self.git_tree_scenario()
        requested = result('VERIFY', 'changes_required', gaps=['候选缺少正式回执'])
        requested['verdict']['git_tree_checks'] = requests
        reviewer = ScriptedProvider('reviewer', [initial, requested])
        options = dict(checks=checks, git_history='required', max_rounds=1)
        monitor = self.monitor(worker, reviewer, **options)
        with patch.object(monitor, '_route_verification_checks', side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                monitor.run()
        self.assertFalse((self.run_dir / '001-check-04.log').exists())
        resumed_worker = FunctionWorker('worker', [])
        reviewer = ScriptedProvider('reviewer', [result('VERIFY', 'accepted')])
        report = self.monitor(resumed_worker, reviewer, resume=True, **options).run()
        self.assert_candidate_resumed(report, worker, reviewer, requests)
        self.assertEqual(resumed_worker.calls, [])
        self.assertEqual(len(reviewer.calls), 1)

    def test_referee_corrects_unauthorized_tree_then_schedules_local_checks(self):
        worker, initial, checks, requests = self.git_tree_scenario()
        requested = result('VERIFY', 'changes_required')
        requested['verdict']['blockers'] = ['候选缺少正式回执']
        unauthorized = [{**requests[1], 'git_tree': 'a' * 40}]
        reviewer = ScriptedProvider('reviewer', [initial, requested,
            decision('run_git_tree_checks', git_tree_checks=unauthorized),
            decision('run_git_tree_checks', git_tree_checks=requests), result('VERIFY', 'accepted')])
        monitor = self.monitor(worker, reviewer, checks=checks, git_history='required', max_rounds=1)
        report = monitor.run()
        self.assert_candidate_resumed(report, worker, reviewer, requests)
        self.assertEqual(self.journal()[-1]['status'], 'applied')
        self.assertIn('未批准的检查、候选树或业务基线', reviewer.calls[-2]['prompt'])
        self.assertFalse((self.run_dir / 'field-handoff.json').exists())

    def test_referee_uses_protected_test_without_a_registered_check_id_on_the_saved_tree(self):
        worker, initial, checks, requests = self.git_tree_scenario()
        tree = requests[1]['git_tree']
        path = 'test_behavior.py'
        blob = subprocess.check_output(['git', '-C', str(self.root), 'rev-parse', f'{tree}:{path}'], text=True).strip()
        blocked = result('VERIFY', 'changes_required')
        blocked['verdict']['blockers'] = ['保存树缺少原专项的回执']
        evidence = {'path': path, 'audit_id': 'AUD-1', 'criterion_id': 'main:1', 'git_tree': tree, 'test_blob': blob}
        reviewer = ScriptedProvider('reviewer', [initial, blocked,
            decision('run_local_evidence', supplemental_checks=[{**evidence, 'test_blob': 'f' * 40}]),
            decision('run_local_evidence', supplemental_checks=[evidence]), result('VERIFY', 'accepted')])
        monitor = self.monitor(worker, reviewer, checks=checks, git_history='required', max_rounds=1,
                               quality_policy={'protect_tests': True, 'verified_progress': False})
        monitor.audit.record(['保存树缺少原专项的回执'], 1, ['main'])
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertIn('原测试对象', reviewer.calls[3]['prompt'])
        self.assertIn('001-check-04.log', reviewer.calls[-1]['prompt'])
        self.assertIn('source_verified=true', (self.run_dir / '001-check-04.log').read_text())
        self.assertIn('observed=0', (self.run_dir / '001-check-04.log').read_text())
        self.assertEqual(self.journal()[-1]['decision']['action'], 'run_local_evidence')

    def test_referee_assigns_registered_capability_and_parent_resumes_from_executor_receipt(self):
        from auto_monitor import field_executors, field_handoff
        from console.tasks import TaskStore

        worker, responses = self.archive_scenario()
        responses[1]['verdict']['field_handoffs'][0].pop('case_id')
        registered = {'kind': 'observation', 'capability': 'storage-probe', 'resource': 'test-disk',
                      'workspace': str(self.root), 'task_id': 'c' * 32}
        data = self.root.parent / 'console'
        store = TaskStore(data, self.root)
        write_json(data / field_executors.CONFIG, {'executors': [registered]})
        parent = {'id': 'a' * 32, 'managed': True, 'cwd': str(self.root), 'run_dir': str(self.run_dir)}
        child_cwd = self.root.parent / 'executor'
        child_cwd.mkdir()
        child = {'id': registered['task_id'], 'managed': True, 'cwd': str(child_cwd),
                 'run_dir': str(data / 'runs' / registered['task_id'])}
        reviewer = ScriptedProvider('reviewer', [*responses[:2],
            decision('wait', wait_for='operator'),
            decision('dispatch_evidence', executor_assignments=[{'item_id': '1', 'capability': 'storage-probe'}])])
        with patch.dict(os.environ, {field_executors.ENV: str(data)}):
            report = self.monitor(worker, reviewer, max_rounds=2).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        ticket = self.journal()[-1]
        handoff = field_handoff.read(self.run_dir)
        self.assertEqual(ticket['evidence_handoff']['revision'], handoff['revision'])
        self.assertEqual(handoff['items'][0]['executor_contract']['decision_id'], ticket['id'])
        self.assertIn('获准执行能力', reviewer.calls[-1]['prompt'])

        state = json.loads((self.run_dir / 'state.json').read_text())
        executor_status = 'queued'
        actions = []

        def view(meta, *_args, **_kwargs):
            return ({'status': 'action_required', 'actions': ['resume']} if meta == parent else
                    {'status': executor_status, 'actions': ['start']})

        def action(ident, name):
            nonlocal executor_status
            actions.append((ident, name))
            if ident == child['id']:
                executor_status = 'running'

        with (patch.object(store, '_catalog', return_value={parent['id']: parent, child['id']: child}),
              patch.object(store, '_view', side_effect=view), patch.object(store, 'action', side_effect=action)):
            store.recover_field_handoffs()
            self.assertEqual(actions, [(child['id'], 'start')])
            request = json.loads((Path(child['run_dir']) / field_handoff.EXECUTOR_REQUEST).read_text())
            receipt = {'id': '1', 'revision': request['revision'], 'binding': request['binding'],
                       'receipt': {'result': '原目录实测记录'}}
            executor_status = 'done'
            with patch.object(store, '_executor_field_result', return_value={**receipt, 'revision': 'expired'}):
                rejected = store._collect_field_results(parent, self.run_dir, state, field_handoff.read(self.run_dir))
            self.assertFalse(field_handoff.ready(rejected))
            self.assertEqual(actions, [(child['id'], 'start')])
            with patch.object(store, '_executor_field_result', return_value=receipt):
                store.recover_field_handoffs()
        self.assertEqual(actions, [(child['id'], 'start'), (parent['id'], 'resume')])
        self.assertEqual(state['tree'], field_handoff.read(self.run_dir)['binding']['tree'])
        resumed_worker = FunctionWorker('worker', [result('FINAL', 'done', status='done')])
        resumed_reviewer = ScriptedProvider('reviewer', [result('VERIFY', 'accepted'), result('FINAL', 'accepted', status='done')])
        report = self.monitor(resumed_worker, resumed_reviewer, max_rounds=2, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual([row.verdict.task_id for row in report.records if row.role == 'worker'], ['VERIFY', 'FINAL'])
        self.assertIn('原目录实测记录', resumed_reviewer.calls[0]['prompt'])

    def test_duplicate_tree_check_does_not_run_again(self):
        worker, initial, checks, requests = self.git_tree_scenario()
        requested = result('VERIFY', 'changes_required', gaps=['候选缺少正式回执'])
        requested['verdict']['git_tree_checks'] = [{**requests[1], 'check_id': 'check:3'}]
        reviewer = ScriptedProvider('reviewer', [initial, requested])
        report = self.monitor(worker, reviewer, checks=checks, git_history='required', referee=False).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('已在候选树', report.summary)
        self.assertFalse((self.run_dir / '001-check-04.log').exists())

    def test_resume_uses_captured_git_tree_decision_without_calling_referee_again(self):
        worker, initial, checks, requests = self.git_tree_scenario()
        requested = result('VERIFY', 'changes_required')
        requested['verdict']['blockers'] = ['候选缺少正式回执']
        reviewer = ScriptedProvider('reviewer', [initial, requested,
            decision('run_git_tree_checks', git_tree_checks=requests)])
        options = dict(checks=checks, git_history='required', max_rounds=1)
        monitor = self.monitor(worker, reviewer, **options)
        with patch.object(monitor, '_apply_recovery_decision', side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                monitor.run()
        self.assertEqual(self.journal()[-1]['status'], 'captured')
        self.assertFalse((self.run_dir / '001-check-04.log').exists())
        resumed_worker = FunctionWorker('worker', [])
        reviewer = ScriptedProvider('reviewer', [result('VERIFY', 'accepted')])
        report = self.monitor(resumed_worker, reviewer, resume=True, **options).run()
        self.assert_candidate_resumed(report, worker, reviewer, requests)
        self.assertEqual(resumed_worker.calls, [])
        self.assertEqual(len(reviewer.calls), 1)
        self.assertEqual(self.journal()[-1]['status'], 'applied')

    def test_blocked_planning_can_restore_approved_assignment_to_complete_its_checks(self):
        worker, initial, checks, requests = self.git_tree_scenario()
        requested = result('VERIFY', 'changes_required')
        requested['verdict']['blockers'] = ['候选缺少正式回执']
        options = dict(checks=checks, git_history='required', max_rounds=1)
        requested['verdict']['field_handoffs'] = [
            {'kind': 'observation', 'title': '等待正式回执', 'owner': 'Watcher',
             'evidence_needed': '指定候选树的完整检查记录'}]
        reviewer = ScriptedProvider('reviewer', [initial, requested])
        report = self.monitor(worker, reviewer, **options).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        state_file = self.run_dir / 'state.json'
        state = json.loads(state_file.read_text())
        state['requirements_review']['status'] = 'failed'
        write_json(state_file, state)

        blocked = json.loads(initial['text'])
        blocked.update(status='needs_input', blockers=['候选缺少正式回执'], next_task=None, function_plan=[])
        resumed_worker = FunctionWorker('worker', [])
        reviewer = ScriptedProvider('reviewer', [
            *([{'verdict': {}, 'text': json.dumps(blocked)}] * 2),
            decision('run_git_tree_checks', git_tree_checks=requests), result('VERIFY', 'accepted')])
        report = self.monitor(resumed_worker, reviewer, resume=True, **options).run()
        self.assert_candidate_resumed(report, worker, reviewer, requests)
        self.assertFalse(resumed_worker.calls)
        self.assertEqual(self.journal()[-1]['incident'], 'planning')

    def test_successful_task_never_invokes_referee(self):
        worker = self.worker()
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), result('F1', 'accepted', status='done')])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (1, 2))
        self.assertFalse((self.run_dir / 'referee-decisions.json').exists())

    def test_repair_steps_are_checked_and_delivered_to_the_next_worker(self):
        first = {**result('F1', 'done', status='done'), 'source': 'def parse_input(): return 1\n'}
        second = {**result('F1', 'done', status='done'), 'touch': 'app.py'}
        worker = FunctionWorker('worker', [first, second])
        step = {'criterion_id': 'main:1', 'path': 'app.py', 'observed': '返回 1',
                'expected': '返回 42', 'action': '将解析结果修正为 42',
                'check_id': 'check:1', 'log': '001-check-01.log'}
        rejected = result('F1', 'changes_required', gaps=['解析入口返回值错误'])
        rejected['verdict']['repair_steps'] = [{**step, 'log': '001-check-99.log'}]
        corrected = result('F1', 'changes_required', gaps=['解析入口返回值错误'])
        corrected['verdict']['repair_steps'] = [step]
        accepted = result('F1', 'accepted', status='done')
        accepted['verdict']['issue_resolutions'] = [
            {'id': 'AUD-1', 'summary': '已核对返回值为 42', 'evidence': ['app.py']}]
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), rejected, corrected, accepted])
        monitor = self.monitor(worker, reviewer)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertIn('检查编号与当前候选的日志不对应', reviewer.calls[2]['prompt'])
        prompt = worker.calls[1]['prompt']
        handoff = json.JSONDecoder().raw_decode(prompt.split('按对应检查和预期结果验证。\n', 1)[1])[0]
        self.assertEqual(handoff['steps'], [step])
        self.assertEqual(handoff['target_task_id'], 'F1')
        row = next(row for row in report.records if row.role == 'reviewer' and 'worker_handoff' in row.watcher_result)
        self.assertEqual(row.watcher_result['worker_handoff'], handoff)
        self.assertEqual(row.tree, handoff['tree'])
        self.assertNotIn('001-check-99.log', prompt)

    def test_verification_blocker_is_corrected_into_an_explicit_field_handoff(self):
        verification = verification_task('VERIFY')
        worker = FunctionWorker('worker', [result('VERIFY', 'done', status='done')])
        generic = result('VERIFY', 'changes_required')
        generic['verdict'].update(blockers=['缺现场观测'], repair_steps=[])
        corrected = result('VERIFY', 'changes_required')
        corrected['verdict'].update(blockers=['缺现场观测'], repair_steps=[], field_handoffs=[{
            'kind': 'observation', 'title': '现场测量读回值', 'owner': '现场测试执行方',
            'evidence_needed': '返回值、记录时间和候选版本',
        }])
        reviewer = ScriptedProvider('reviewer', [planning(verification), generic, corrected])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertIn('具体修复派单或现场执行方及所需证据', reviewer.calls[2]['prompt'])
        handoff = json.loads((self.run_dir / 'field-handoff.json').read_text())
        item, = handoff['items']
        self.assertEqual(item['owner'], '现场测试执行方')
        self.assertEqual(item['evidence_needed'], '返回值、记录时间和候选版本')

    def test_field_handoff_preserves_long_evidence_and_lets_watcher_choose_the_approved_successor(self):
        verification = {**verification_task('VERIFY'), 'delivery_scope': 'function'}
        successor = {**verification_task('NEXT'), 'delivery_scope': 'function'}
        final = verification_task('FINAL', depends=['VERIFY', 'NEXT'])
        echoed_successor = {**successor, 'dispatch_requirements': None}
        blocked = result('VERIFY', 'changes_required', next_task=echoed_successor)
        evidence = '核对实际浏览器回执。' * 35
        blocked['verdict'].update(blockers=['缺少现场回执'], field_handoffs=[{
            'kind': 'browser', 'title': '现场浏览器核验', 'owner': '浏览器执行方',
            'evidence_needed': evidence,
        }])
        worker = FunctionWorker('worker', [result('VERIFY', 'done')])
        reviewer = ScriptedProvider('reviewer', [planning(verification, [verification, successor, final]), blocked])
        monitor = self.monitor(worker, reviewer, max_rounds=1, referee=False)
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(reviewer.calls), 2)
        self.assertEqual(monitor.function_tasks.current['id'], 'NEXT')
        value = json.loads((self.run_dir / 'field-handoff.json').read_text())
        self.assertEqual(value['binding']['task_id'], 'VERIFY')
        self.assertEqual(value['items'][0]['evidence_needed'], evidence)

    def test_console_accepts_unassigned_observations_and_resumes_when_both_are_saved(self):
        from auto_monitor import field_handoff
        from console.tasks import TaskError, TaskStore

        worker, responses = self.archive_scenario()
        observation = responses[1]['verdict']['field_handoffs'][0]
        observation.pop('case_id')
        responses[1]['verdict']['field_handoffs'].append({
            **observation, 'title': '第二项实测', 'depends_on': ['1'],
        })
        reviewer = ScriptedProvider('reviewer', responses[:2])
        self.assertEqual(self.monitor(worker, reviewer, max_rounds=1, referee=False).run().status, 'action_required')
        store = TaskStore(self.run_dir.parent / 'console', self.root)
        meta = {'id': 'task', 'run_dir': str(self.run_dir)}
        value = field_handoff.read(self.run_dir)
        first, second = field_handoff.public(value)['items']
        self.assertTrue(first['can_submit_observation'])
        self.assertFalse(second['can_submit_observation'])
        request = {'action': 'submit_observation', 'binding': value['binding'], 'revision': value['revision'],
                   'receipt': {'result': '实测结果已记录，原始日志为 evidence.log'}}
        with (patch.object(store, '_get', return_value=meta),
              patch.object(store, '_view', return_value={'status': 'action_required'}),
              patch.object(store, 'action') as resume):
            with self.assertRaisesRegex(TaskError, '刷新任务详情'):
                store.field_handoff('task', {**request, 'id': second['id']})
            with self.assertRaisesRegex(TaskError, '刷新任务详情'):
                store.field_handoff('task', {**request, 'id': first['id'], 'revision': 'obsolete'})
            partial = store.field_handoff('task', {**request, 'id': first['id']})
            self.assertTrue(partial['items'][1]['can_submit_observation'])
            resume.assert_not_called()
            complete = store.field_handoff('task', {**request, 'id': second['id']})
            self.assertTrue(complete['resuming'])
            self.assertTrue(field_handoff.ready(field_handoff.read(self.run_dir)))
            resume.assert_called_once_with('task', 'resume')

    def test_console_retries_invalid_reviewer_report_once_on_the_saved_candidate(self):
        from auto_monitor import recovery_wait
        from console import lifecycle, review_authorization
        from console.tasks import TaskStore

        worker = self.worker()
        invalid = result('F1', 'accepted')
        invalid['verdict']['field_handoffs'] = [{}]
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), invalid, invalid])
        with patch.dict(os.environ, {recovery_wait.CONTROLLER_ENV: 'console'}):
            first = self.monitor(worker, reviewer, referee=False).run()
            self.assertEqual(first.status, 'action_required', first.summary)
            self.assertIn('可授权自动补审一次', first.summary)
            self.assertIn('field_handoffs 第 1 项', reviewer.calls[-1]['prompt'])
            wait = json.loads((self.run_dir / recovery_wait.FILE).read_text())
            self.assertEqual(wait['condition'], 'reviewer_report')
            store = object.__new__(TaskStore)
            with (patch.object(store, '_view', return_value={'status': 'action_required', 'actions': ['resume']}),
                  patch.object(store, 'action') as launch,
                  patch('console.lifecycle.recovery_wait.time.time', return_value=wait['retry_at'] + 1)):
                self.assertFalse(lifecycle.recover(store, {'id': 'task'}, self.run_dir))
                launch.assert_not_called()
                with patch.object(review_authorization, 'available', return_value='test-approval'):
                    self.assertTrue(lifecycle.recover(store, {'id': 'task'}, self.run_dir))
                launch.assert_called_once_with('task', 'resume', {'review_authorization': 'test-approval'})
            worker = FunctionWorker('worker', [])
            reviewer = ScriptedProvider('reviewer', [invalid, invalid])
            second = self.monitor(worker, reviewer, referee=False, resume=True).run()
            self.assertEqual(second.status, 'action_required', second.summary)
            self.assertNotIn('可授权自动补审一次', second.summary)
            self.assertFalse((self.run_dir / recovery_wait.FILE).exists())
            self.assertFalse(worker.calls)

    def test_review_authorization_is_bound_to_candidate_receipts_models_and_budget(self):
        from console import lifecycle, review_authorization
        from console.tasks import TaskError, TaskStore

        invalid = result('F1', 'accepted')
        invalid['verdict']['field_handoffs'] = [{}]
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), invalid, invalid])
        self.assertEqual(self.monitor(self.worker(), reviewer, referee=False).run().status, 'action_required')
        saved = json.loads((self.run_dir / 'state.json').read_text())
        with tempfile.TemporaryDirectory() as directory:
            store = TaskStore(Path(directory), self.root)
            meta = store.create({'title': 'Reviewer recovery', 'cwd': str(self.root), 'requirement': 'Test recovery'})
            ident = meta['id']
            meta = {**store._get(ident), 'run_dir': str(self.run_dir)}
            store._save(meta)
            view = {'status': 'action_required', 'actions': ['resume']}
            args = ['run', '--max-runtime=3600', '--max-agent-calls=100']
            with (patch.object(store, '_view', return_value=view),
                  patch.object(store, '_resume_args', return_value=args),
                  patch.object(store, '_check_start'),
                  patch.object(store, '_launch') as launch,
                  patch.object(store, 'detail', return_value=view)):
                with self.assertRaises(TaskError):
                    store.action(ident, 'review-authorization', {})
                self.assertEqual(store.action(ident, 'review-authorization', {'allow_model_access': True}),
                                 {'authorized': True})
                meta = store._get(ident)
                key = review_authorization.available(store, meta, saved)
                self.assertTrue(key)
                self.assertFalse(review_authorization.available(store, meta, {**saved, 'checks': ['different']}))
                self.assertFalse(review_authorization.available(store, meta, {
                    **saved, 'usage': {**saved['usage'], 'agent_calls': 100}}))
                with patch.object(store, '_resume_args', return_value=[*args, '--reviewer-model=changed']):
                    self.assertFalse(review_authorization.available(store, meta, saved))
                write_json(self.run_dir / 'control.json', {'action': 'pause'})
                self.assertFalse(review_authorization.available(store, meta, saved))
                (self.run_dir / 'control.json').unlink()
                receipt = next(row['watcher_result']['candidate_checks'] for row in saved['rounds']
                               if row['role'] == 'worker')
                log = self.run_dir / receipt['checks'][0]['log']
                original = log.read_bytes()
                log.write_bytes(original + b'changed')
                self.assertFalse(review_authorization.available(store, meta, saved))
                log.write_bytes(original)
                with self.assertRaisesRegex(TaskError, '续审授权已失效'):
                    store.action(ident, 'resume', {'review_authorization': key, 'additional_agent_calls': 1})
                self.assertTrue(lifecycle.recover(store, meta, self.run_dir))
                launch.assert_called_once()
                self.assertEqual(launch.call_args.args[0]['_consume_review_authorization']['binding'], key)
                self.assertFalse(lifecycle.recover(store, meta, self.run_dir))
                self.assertEqual(store.action(ident, 'review-authorization', {'allow_model_access': False}),
                                 {'authorized': False})
                self.assertFalse(review_authorization.available(store, store._get(ident), saved))

    def test_incomplete_read_only_report_with_valid_checks_can_authorize_reviewer_repair(self):
        from console import review_authorization

        pending = result('VERIFY', 'incomplete')
        pending['verdict']['blockers'] = ['等待实际浏览器回执']
        worker = FunctionWorker('worker', [pending])
        invalid = result('VERIFY', 'changes_required')
        invalid['verdict']['field_handoffs'] = [{}]
        reviewer = ScriptedProvider('reviewer', [planning(verification_task('VERIFY')), invalid, invalid])
        report = self.monitor(worker, reviewer, referee=False).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        state = json.loads((self.run_dir / 'state.json').read_text())
        saved = review_authorization.candidate(state, self.run_dir)
        self.assertIsNotNone(saved)
        self.assertEqual(saved['task_id'], 'VERIFY')
        record = next(row for row in state['rounds'] if row['role'] == 'worker')
        self.assertEqual(record['task_status'], 'incomplete')
        self.assertTrue(record['watcher_result']['candidate_checks']['passed'])
        record['exit_code'] = 1
        self.assertIsNone(review_authorization.candidate(state, self.run_dir))

    def test_stale_read_only_candidate_returns_to_planning_before_running_checks(self):
        original = {**verification_task('VERIFY'), 'delivery_scope': 'function'}
        final = verification_task('FINAL', depends=['VERIFY'])
        blocked = result('VERIFY', 'changes_required')
        blocked['verdict']['blockers'] = ['需要现场测量']
        monitor = self.monitor(FunctionWorker('worker', [result('VERIFY', 'done')]),
            ScriptedProvider('reviewer', [planning(original, [original, final]), blocked]))
        self.assertEqual(monitor.run().status, 'action_required')
        baseline = self.run_dir / 'verification-baseline-1-0-VERIFY.json'
        original_binding = baseline.read_bytes()
        original_log = (self.run_dir / '001-check-01.log').read_bytes()
        (self.root / 'app.py').write_text('def parse_input(): return 42\n')

        stale = {**original, 'id': 'VERIFY-OLDER'}
        older_binding = self.run_dir / 'verification-baseline-1-0-VERIFY-OLDER.json'
        older_binding.write_bytes(original_binding)
        revised = {**original, 'id': 'VERIFY-CURRENT'}
        final = {**final, 'depends_on': [revised['id']]}
        worker = FunctionWorker('worker', [result(revised['id'], 'done')])
        reviewer = ScriptedProvider('reviewer', [decision('replan'),
            planning(stale, [stale, {**final, 'depends_on': [stale['id']]}]),
            planning(revised, [revised, final]), approve_requirement_coverage(),
            result(revised['id'], 'accepted')])
        monitor = self.monitor(worker, reviewer, max_rounds=2, resume=True)
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertTrue(worker.calls[0]['read_only'])
        self.assertEqual(monitor.function_tasks.accepted[-1]['task']['id'], revised['id'])
        self.assertEqual(baseline.read_bytes(), original_binding)
        self.assertEqual(older_binding.read_bytes(), original_binding)
        self.assertEqual((self.run_dir / '001-check-01.log').read_bytes(), original_log)
        rebound = json.loads((self.run_dir / 'verification-baseline-1-0-VERIFY-CURRENT.json').read_text())
        self.assertNotEqual(rebound['tree'], json.loads(original_binding)['tree'])
        self.assertTrue((self.run_dir / '002-check-01.log').is_file())
        self.assertEqual(self.journal()[-1]['decision']['action'], 'replan')
        self.assertIn('只读派单 VERIFY-OLDER 的工作区与其原始候选不一致', reviewer.calls[2]['prompt'])

    def test_saved_tree_recovery_uses_the_pending_assignment_and_explicit_check(self):
        from auto_monitor.saved_tree_recovery import capture, resume
        from auto_monitor.workspace import workspace_fingerprint
        from auto_monitor.function_tasks import FunctionTasks

        worker, _, checks, requests = self.git_tree_scenario()
        tree = requests[1]['git_tree']
        blob = subprocess.check_output(['git', '-C', str(self.root), 'rev-parse',
                                        tree + ':test_registered.py'], text=True).strip()
        checks[2] += ' --test-blob ' + blob
        monitor = self.monitor(worker, ScriptedProvider('reviewer', []), checks=checks)
        self.run_dir.mkdir(exist_ok=True)
        monitor._function_gate = True
        monitor.function_tasks = FunctionTasks({'current': final_task(), 'accepted': []})
        blocked = {**verification_task('WAITING'), 'delivery_scope': 'function'}
        monitor.function_plan = {'tasks': [monitor.function_tasks.current, blocked]}
        reason = f'等待 WAITING 在保存树 {tree} 运行 check:3。'
        before = workspace_fingerprint(self.root, ignore_dir=self.run_dir)
        self.assertFalse(resume(monitor, reason))
        monitor.directions.append(reason)
        monitor._started = time.monotonic()
        write_json(self.run_dir / 'state.json', {'status': 'running'})
        result, = resume(monitor, reason)
        self.assertEqual(result['status'], 'passed')
        self.assertEqual(result['binding']['task_id'], 'WAITING')
        self.assertEqual(result['binding']['git_tree'], tree)
        self.assertIn('source_verified=true', (self.run_dir / result['log']).read_text())
        self.assertEqual(before, workspace_fingerprint(self.root, ignore_dir=self.run_dir))
        self.assertEqual(monitor.function_tasks.current['id'], 'F1')
        with patch.object(monitor, '_run_command') as run:
            self.assertEqual(resume(monitor, reason), [result])
        run.assert_not_called()

        blocked['check_ids'] = ['check:3']
        record = capture(monitor, {'task_id': 'WAITING', 'saved_tree': 'a' * 64, 'current_tree': before})
        bound, = resume(monitor)
        self.assertEqual(bound['binding']['task_id'], record['conflict']['task_id'])
        self.assertEqual(bound['binding']['check_id'], 'check:3')
        self.assertEqual(bound['status'], 'passed')
        self.assertEqual(monitor.function_tasks.current['id'], 'F1')

    def test_structured_recovery_verifies_saved_tree_and_unblocks_dependent_assignment(self):
        self.check_structured_recovery()

    def test_structured_recovery_reuses_formal_receipt_after_restart(self):
        self.check_structured_recovery(interrupt=True)

    def test_structured_recovery_does_not_unlock_dependents_after_failed_check(self):
        self.check_structured_recovery(failed=True)

    def test_structured_recovery_reissues_with_separately_approved_historical_receipt(self):
        self.check_structured_recovery(historical=True, interrupt=True)

    def check_structured_recovery(self, *, interrupt=False, failed=False, historical=False):
        from auto_monitor import saved_tree_recovery

        _, _, checks, requests = self.git_tree_scenario()
        tree = requests[1]['git_tree']
        blob = subprocess.check_output(['git', '-C', str(self.root), 'rev-parse',
                                        tree + ':test_registered.py'], text=True).strip()
        checks[2] += ' --test-blob ' + blob
        original = {**verification_task('VERIFY'), 'delivery_scope': 'function', 'check_ids': ['check:2', 'check:3']}
        if historical:
            original.update(inputs=f'保存树 {tree}', check_ids=['check:2'])
        final = {**verification_task('FINAL', depends=['VERIFY']), 'check_ids': ['check:2']}
        blocked = result('VERIFY', 'changes_required')
        blocked['verdict']['blockers'] = ['需要现场测量']
        first = self.monitor(FunctionWorker('worker', [result('VERIFY', 'done')]),
            ScriptedProvider('reviewer', [planning(original, [original, final]), blocked, decision('wait')]), checks=checks)
        first_report = first.run()
        self.assertEqual(first_report.status, 'action_required', first_report.summary)
        baseline = self.run_dir / 'verification-baseline-1-0-VERIFY.json'
        old = baseline.read_bytes()
        if historical:
            instruction = f'请为 VERIFY 在保存树 {tree} 补验 check:3。'
            first.directions.append(instruction)
            first._stop = False
            self.assertEqual(saved_tree_recovery.resume(first, instruction)[0]['status'], 'passed')
            saved = json.loads(baseline.read_text())['tree']
            files = workspace_fingerprint(self.root, ignore_dir=self.run_dir)
            self.assertEqual(saved, files)
        (self.root / 'app.py').write_text('def parse_input(): return 0\n')
        replacement = 'VERIFY-verify-' + workspace_fingerprint(self.root, ignore_dir=self.run_dir)[:10]
        if historical:
            # Older checkpoints only recorded checks that were already listed on the task.
            record = saved_tree_recovery.capture(first, {'task_id': 'VERIFY', 'saved_tree': saved,
                'current_tree': workspace_fingerprint(self.root, ignore_dir=self.run_dir)})
            record.pop('historical_receipt')
            write_json(self.run_dir / saved_tree_recovery.FILE, record)
            first.directions.append('用现有检查和当前候选完成复验，优先核对性能。')
        worker = FunctionWorker('worker', [result(replacement, 'done'), result('FINAL', 'done', status='done')])
        review_steps = [result(replacement, 'accepted'), result('FINAL', 'accepted', status='done')]
        if historical:
            fresh = {**original, 'id': replacement}
            review_steps[:0] = [planning(fresh, [fresh, {**final, 'depends_on': [replacement]}]),
                                approve_requirement_coverage()]
        reviewer = ScriptedProvider('reviewer', review_steps)
        monitor = self.monitor(worker, reviewer, max_rounds=3, resume=True, checks=checks)
        if failed:
            # Simulate the runner returning no source verification even though it exited normally.
            run = monitor._run_command

            def without_source_proof(command, *args, **kwargs):
                check = run(command, *args, **kwargs)
                if '--git-tree' in command.argv:
                    check.stdout = check.stdout.replace('source_verified=true', 'source_verified=false')
                return check

            with patch.object(monitor, '_run_command', side_effect=without_source_proof):
                report = monitor.run()
            self.assertEqual(report.status, 'action_required', report.summary)
            saved, = self.run_dir.glob('saved-tree-check-*.json')
            self.assertEqual(json.loads(saved.read_text())['status'], 'check_failed')
            self.assertFalse(worker.calls)
            self.assertFalse(monitor.function_tasks.accepted)
            self.assertNotIn('verification_recovery_dispatched', (self.run_dir / 'events.jsonl').read_text())
            return
        if interrupt:
            emit = monitor._event

            def stop_after_dispatch(event, **fields):
                emit(event, **fields)
                if event == 'verification_recovery_dispatched':
                    monitor.request_stop()

            with patch.object(monitor, '_event', side_effect=stop_after_dispatch):
                report = monitor.run()
            self.assertEqual(report.status, 'stopped', report.summary)
            self.assertFalse(worker.calls)
            monitor = self.monitor(worker, reviewer, max_rounds=3, resume=True, checks=checks)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        record = json.loads((self.run_dir / saved_tree_recovery.FILE).read_text())
        self.assertEqual(record['conflict']['task_id'], 'VERIFY')
        if historical:
            self.assertEqual(record['checks'], [])
            self.assertEqual(record['historical_receipt']['git_tree'], tree)
        else:
            self.assertEqual(record['checks'][0]['git_tree'], tree)
        self.assertEqual(record['executor'], 'watcher')
        self.assertEqual(record['reviewer'], 'reviewer')
        self.assertEqual(baseline.read_bytes(), old)
        self.assertIn('saved-tree-check-', reviewer.calls[-2]['prompt'])
        if not historical:
            self.assertIn('saved_tree_check_reused', (self.run_dir / 'events.jsonl').read_text())
        candidate = next(row for row in report.records if row.role == 'worker' and row.verdict.task_id == replacement)
        receipt = candidate.watcher_result['candidate_checks']
        self.assertEqual(receipt['context']['tree'], candidate.tree)
        fresh = next(check for check in receipt['checks'] if 'test_behavior.py' in check['command'])
        self.assertNotIn('reused_from', fresh)
        self.assertIn('observed=0', (self.run_dir / fresh['log']).read_text())
        self.assertEqual([item['task']['id'] for item in monitor.function_tasks.accepted], [replacement, 'FINAL'])
        self.assertEqual(monitor.function_tasks.accepted[-1]['task']['depends_on'], [replacement])

    def test_referee_replans_when_supplemental_test_lacks_approval(self):
        (self.root / 'test_export.py').write_text('raise AssertionError("Unapproved test ran")\n')
        first = verification_task('VERIFY')
        revised = {**first, 'id': 'VERIFY-RECHECK'}
        requested = result(first['id'], 'changes_required')
        requested['verdict'].update(
            blockers=['需要专项回执'],
            supplemental_checks=[{'path': 'test_export.py', 'criterion_id': 'main:1', 'audit_id': 'AUD-1'}])
        worker = FunctionWorker('worker', [result(item['id'], 'done', status='done') for item in (first, revised)])
        reviewer = ScriptedProvider('reviewer', [planning(first), requested, decision('replan'),
            planning(revised), approve_requirement_coverage(), result(revised['id'], 'accepted', status='done')])
        monitor = self.monitor(worker, reviewer)
        monitor.audit.record(['Need verified export evidence'], 1, ['main'])
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(monitor.function_tasks.accepted[-1]['task']['id'], revised['id'])
        self.assertEqual(self.journal()[-1]['decision']['action'], 'replan')
        self.assertIn('这个测试尚未获准由 Watcher 补跑', reviewer.calls[2]['prompt'])
        self.assertFalse((self.run_dir / '001-check-02.log').exists())

    def test_referee_reissues_stale_verification_without_reusing_its_receipt(self):
        original = {**verification_task('VERIFY'), 'delivery_scope': 'function'}
        final = verification_task('FINAL', depends=['VERIFY'])
        blocked = result('VERIFY', 'changes_required')
        blocked['verdict']['blockers'] = ['需要现场测量']
        report = self.monitor(FunctionWorker('worker', [result('VERIFY', 'done')]),
            ScriptedProvider('reviewer', [planning(original, [original, final]), blocked])).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        baseline = self.run_dir / 'verification-baseline-1-0-VERIFY.json'
        saved = baseline.read_bytes()
        (self.root / 'app.py').write_text('def parse_input(): return 42\n')
        tree = workspace_fingerprint(self.root, ignore_dir=self.run_dir)
        fresh = 'VERIFY-verify-' + tree[:10]
        reviewer = ScriptedProvider('reviewer', [decision('wait', wait_for='operator'), decision('replan'),
            planning(original, [original, final]), approve_requirement_coverage(),
            result(fresh, 'accepted'), result('FINAL', 'accepted', status='done')])
        worker = FunctionWorker('worker', [result(fresh, 'done'), result('FINAL', 'done', status='done')])
        monitor = self.monitor(worker, reviewer, max_rounds=3, resume=True)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual([row['task']['id'] for row in monitor.function_tasks.accepted], [fresh, 'FINAL'])
        self.assertEqual(monitor.function_tasks.accepted[-1]['task']['depends_on'], [fresh])
        self.assertEqual(baseline.read_bytes(), saved)
        self.assertTrue((self.run_dir / '002-check-01.log').is_file())

    def test_referee_can_keep_started_verification_and_add_an_approved_check(self):
        original = {**verification_task('VERIFY'), 'delivery_scope': 'function'}
        final = verification_task('FINAL', depends=['VERIFY'])
        requested = result('VERIFY', 'changes_required')
        requested['verdict'].update(
            blockers=['需要专项回执'],
            supplemental_checks=[{'path': 'test_export.py', 'criterion_id': 'main:1', 'audit_id': 'AUD-1'}])
        revised = {**original, 'check_ids': ['check:1', 'check:2'],
                   'objective': 'Reworded description',
                   'verification': ['Verify the recorded output after reopening']}
        coverage = {'status': 'revise', 'summary': '终验仍缺外部证据',
                    'findings': [{'source_id': 'original', 'quote': 'original requirement', 'gap': '终验证据待补'}],
                    'independent_next_task': 'VERIFY',
                    'affected_tasks': [{'task_ids': ['FINAL'], 'evidence_needed': '终验证据', 'owner': 'Watcher'}]}
        worker = FunctionWorker('worker', [result('VERIFY', 'done')] * 2)
        reviewer = ScriptedProvider('reviewer', [planning(original, [original, final]), requested,
            decision('replan'), planning(revised, [revised, final]),
            {'verdict': {}, 'text': json.dumps(coverage)}, result('VERIFY', 'accepted')])
        monitor = self.monitor(worker, reviewer, checks=[CHECK, 'test -f app.py'])
        monitor.audit.record(['Need verified export evidence'], 1, ['main'])
        emit = monitor._event

        def stop_after_acceptance(kind, **fields):
            emit(kind, **fields)
            if kind == 'function_accepted':
                monitor.request_stop()

        with patch.object(monitor, '_event', side_effect=stop_after_acceptance):
            report = monitor.run()
        self.assertEqual(report.status, 'stopped', report.summary)
        self.assertEqual(len(worker.calls), 1)
        accepted = monitor.function_tasks.accepted[-1]['task']
        self.assertEqual(accepted['objective'], original['objective'])
        self.assertEqual(accepted['verification'], original['verification'] + revised['verification'])
        self.assertEqual(accepted['check_ids'], revised['check_ids'])
        events = (self.run_dir / 'events.jsonl').read_text()
        self.assertIn('coverage_independent_dispatch', events)
        receipt = next(row for row in report.records if row.role == 'worker').watcher_result['candidate_checks']
        self.assertEqual(receipt['context']['task'], accepted)
        self.assertTrue(receipt['passed'])
        self.assertFalse(monitor._can_continue_started_assignment(original, {**revised, 'symbol': 'other'}))
        self.assertFalse(monitor._can_continue_started_assignment(original, {**revised, 'check_ids': ['check:2']}))

    def test_coverage_uses_corrected_execution_references_instead_of_restoring_the_old_clause(self):
        old_clause = '在指定候选上用 check:1 核对读回 42。'
        unchanged = '重开后仍能读回原值。'
        original = {**verification_task('VERIFY'), 'delivery_scope': 'function',
                    'verification': [old_clause, unchanged]}
        final = verification_task('FINAL', depends=['VERIFY'])
        revised = {**original, 'check_ids': ['check:1', 'check:2'],
                   'verification': ['check:1 仍检查工作区。', '在指定候选上用 check:2 核对读回 42。']}
        requested = result('VERIFY', 'changes_required')
        requested['verdict'].update(blockers=['正式回执待补'],
            supplemental_checks=[{'path': 'test_unregistered.py', 'criterion_id': 'main:1', 'audit_id': 'AUD-1'}])
        worker = FunctionWorker('worker', [result('VERIFY', 'done')])
        reviewer = ScriptedProvider('reviewer', [
            planning(original, [original, final]), requested, decision('replan'),
            planning(revised, [revised, final]), approve_requirement_coverage(), result('VERIFY', 'accepted')])
        check = 'test -f app.py'
        monitor = self.monitor(worker, reviewer, checks=[CHECK, check], max_rounds=1)
        monitor.audit.record(['缺少候选的正式回执'], 1, ['main'])
        tree = workspace_fingerprint(self.root, ignore_dir=self.run_dir)
        monitor._check_changes = [{'at': '2026-11-28', 'added': [check], 'target': {
            'task_id': 'VERIFY', 'criterion_ids': original['criterion_ids'], 'tree': tree, 'cycle': 1}}]
        report = monitor.run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(worker.calls), 1)
        accepted = monitor.function_tasks.accepted[-1]['task']
        self.assertEqual(accepted['verification'], [unchanged, *revised['verification']])
        self.assertEqual(accepted['check_ids'], revised['check_ids'])
        prompt = reviewer.calls[4]['prompt']
        plan = json.JSONDecoder().raw_decode(prompt.split('待复核方案：\n', 1)[1])[0]
        self.assertEqual(plan['function_plan'][0], plan['next_task'])
        self.assertNotIn(old_clause, plan['next_task']['verification'])
        self.assertIn(old_clause, prompt.split('下列原核验条款只用于对照。', 1)[1])
        self.assertIn(old_clause, monitor._reconcile_verification_checks(original, revised, 'f' * 64))

    def archive_scenario(self):
        waiting = {**verification_task('VERIFY'), 'delivery_scope': 'function'}
        final = verification_task('FINAL', depends=['VERIFY'])
        blocked = result('VERIFY', 'changes_required')
        blocked['verdict'].update(blockers=['缺少当前候选的检查归档'], field_handoffs=[{
            'kind': 'observation', 'case_id': 'watcher-check-archive',
            'title': '归档已通过的检查', 'owner': 'Watcher 管理端', 'evidence_needed': '原始日志及候选指纹',
        }])
        return (FunctionWorker('worker', [result('VERIFY', 'done')]),
                [planning(waiting, [waiting, final]), blocked, decision('archive_checks')])

    def test_referee_archives_passing_checks_and_resumes_original_round(self):
        worker, responses = self.archive_scenario()
        reviewer = ScriptedProvider('reviewer', [*responses, result('VERIFY', 'accepted')])
        report = self.monitor(worker, reviewer, max_rounds=1).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual([r.index for r in report.records if r.role == 'reviewer'], [1, 1])
        self.assertIn('field-check-archive-', reviewer.calls[-1]['prompt'])
        saved = json.loads(next(self.run_dir.glob('field-check-archive-*.json')).read_text())
        self.assertEqual(saved['binding']['round'], 1)
        self.assertEqual(saved['checks'][0]['exit_code'], 0)
        self.assertEqual(list(saved['logs']), ['001-check-01.log'])
        entries = referee.Journal(self.run_dir, archive=True).read()['decisions']
        self.assertEqual([entry['status'] for entry in entries], ['applied'])

    def test_resume_applies_saved_archive_decision_without_another_referee_call(self):
        worker, responses = self.archive_scenario()
        reviewer = ScriptedProvider('reviewer', responses)
        monitor = self.monitor(worker, reviewer, max_rounds=1)
        with patch.object(monitor, '_apply_referee_archive', side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                monitor.run()
        worker = FunctionWorker('worker', [])
        reviewer = ScriptedProvider('reviewer', [result('VERIFY', 'accepted')])
        report = self.monitor(worker, reviewer, max_rounds=1, resume=True).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertFalse(worker.calls)
        self.assertEqual(len(reviewer.calls), 1)
        self.assertIn('field-check-archive-', reviewer.calls[0]['prompt'])

    def test_resume_applies_saved_field_request_without_repeating_reviewer(self):
        from auto_monitor import field_handoff

        worker, responses = self.archive_scenario()
        first = ScriptedProvider('reviewer', responses[:2])
        with patch.object(field_handoff, 'configure', side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                self.monitor(worker, first, max_rounds=1).run()
        resumed = FunctionWorker('worker', [])
        reviewer = ScriptedProvider('reviewer', [responses[2], result('VERIFY', 'accepted')])
        report = self.monitor(resumed, reviewer, max_rounds=1, resume=True).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertFalse(resumed.calls)
        self.assertEqual(len(reviewer.calls), 2)
        self.assertIn('You are the task Referee', reviewer.calls[0]['prompt'])
        self.assertIn('field-check-archive-', reviewer.calls[1]['prompt'])

    def test_saved_readonly_to_implementation_handoff_survives_restart(self):
        repair = final_task('REPAIR')
        verify = verification_task('VERIFY')
        rejected = result('VERIFY', 'changes_required', gaps=['需要修正返回值'], next_task=repair)
        worker = FunctionWorker('worker', [result('VERIFY', 'done', status='done')])
        reviewer = ScriptedProvider('reviewer', [planning(verify), rejected])
        monitor = self.monitor(worker, reviewer, max_rounds=2)
        with patch.object(monitor, '_apply_verification_repair', side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                monitor.run()
        resumed = FunctionWorker('worker', [{**result('REPAIR', 'done', status='done'), 'touch': 'app.py'}])
        accepted = result('REPAIR', 'accepted', status='done')
        accepted['verdict']['issue_resolutions'] = [
            {'id': 'AUD-1', 'summary': '已核对修复', 'evidence': ['app.py']}]
        reviewer = ScriptedProvider('reviewer', [accepted])
        report = self.monitor(resumed, reviewer, max_rounds=2, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(resumed.calls), 1)
        self.assertIn('"source_task_id": "VERIFY", "target_task_id": "REPAIR"', resumed.calls[0]['prompt'])
        self.assertEqual(len(reviewer.calls), 1)

    def test_console_collects_a_parked_executor_receipt_while_another_assignment_runs(self):
        from auto_monitor import field_handoff
        from console.lifecycle import collect_deferred_handoffs
        from console.tasks import TaskStore

        worker, responses = self.archive_scenario()
        blocked = responses[1]['verdict']
        blocked['field_handoffs'][0].pop('case_id')
        monitor = self.monitor(worker, ScriptedProvider('reviewer', responses[:2]), referee=False)
        self.assertEqual(monitor.run().status, 'action_required')
        state_file = self.run_dir / 'state.json'
        state = json.loads(state_file.read_text())
        handoff = field_handoff.read(self.run_dir)
        item = handoff['items'][0]
        item['executor_task'] = 'child'
        archived = f"field-handoff-{handoff['revision']}.json"
        write_json(self.run_dir / archived, handoff)
        (self.run_dir / field_handoff.FILE).unlink()
        next_task = next(task for task in state['function_plan']['tasks'] if task['id'] == 'FINAL')
        state['status'] = 'running'
        state['function_tasks']['current'] = next_task
        write_json(state_file, state)
        store = object.__new__(TaskStore)
        receipt = {key: '通过' for key in field_handoff.FIELDS['observation']}
        submission = {'id': item['id'], 'revision': handoff['revision'],
                      'binding': handoff['binding'], 'receipt': receipt}
        with (patch.object(store, '_validate_handoff_task', return_value={'id': 'child'}),
              patch.object(store, '_view', return_value={'status': 'done'}),
              patch.object(store, '_executor_field_result', return_value=submission)):
            meta = {'id': 'parent', 'cwd': str(self.root), 'run_dir': str(self.run_dir)}
            self.assertEqual(collect_deferred_handoffs(store, meta, self.run_dir), {'VERIFY'})
        self.assertTrue(field_handoff.ready(field_handoff.read(self.run_dir, archived)))
        self.assertFalse((self.run_dir / field_handoff.FILE).exists())
        self.assertEqual(monitor._ready_deferred_tasks(state['tree']), {'VERIFY'})

    def test_repeated_archive_request_waits_without_repeating_the_referee(self):
        worker, responses = self.archive_scenario()
        reviewer = ScriptedProvider('reviewer', [*responses, responses[1]])
        report = self.monitor(worker, reviewer, max_rounds=1).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(reviewer.calls), 4)
        self.assertEqual(len(list(self.run_dir.glob('field-check-archive-*.json'))), 1)

    def test_console_resumes_parked_archive_once_without_a_receipt(self):
        import threading
        from auto_monitor import field_handoff
        from console.tasks import TaskStore

        worker, responses = self.archive_scenario()
        reviewer = ScriptedProvider('reviewer', responses[:2])
        report = self.monitor(worker, reviewer, referee=False).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        path = self.run_dir / 'state.json'
        state = json.loads(path.read_text())
        state['referee']['enabled'] = True
        path.write_text(json.dumps(state))
        store = object.__new__(TaskStore)
        store._lock = threading.RLock()
        meta = {'id': 'test', 'managed': True, 'run_dir': str(self.run_dir)}
        store._catalog = lambda: {'test': meta}
        store._view = lambda *args, **kwargs: {'status': 'action_required', 'actions': ['resume']}
        with patch.object(store, 'action') as launch:
            store.recover_field_handoffs()
            store.recover_field_handoffs(retry_failed=False)
        launch.assert_called_once_with('test', 'resume')
        handoff = field_handoff.read(self.run_dir)
        self.assertFalse(field_handoff.ready(handoff))
        self.assertEqual(handoff['archive_resume']['status'], 'launched')

    def test_field_failure_is_acknowledged_after_the_referee_decision(self):
        from auto_monitor import field_handoff
        from auto_monitor.storage import write_json
        from console.tasks import TaskStore

        worker, responses = self.archive_scenario()
        responses[1]['verdict']['field_handoffs'][0].update(kind='browser', case_id='login-routes')
        reviewer = ScriptedProvider('reviewer', responses[:2])
        self.assertEqual(self.monitor(worker, reviewer, max_rounds=1).run().status, 'action_required')
        value = field_handoff.read(self.run_dir)
        value['failed_cases'] = {'1': {'case_id': 'login-routes', 'reason': '浏览器退出。', 'role': 'reviewer'}}
        write_json(self.run_dir / field_handoff.FILE, value)
        store = object.__new__(TaskStore)
        worker, reviewer = FunctionWorker('worker', []), ScriptedProvider('reviewer', [decision('wait')])
        store.data_dir = self.run_dir.parent
        meta = {'id': 'task', 'cwd': str(self.root)}
        with patch.object(store, 'action') as launch:
            store._route_browser_failure(meta, self.run_dir, value, referee_enabled=True)
            launched = field_handoff.read(self.run_dir)
            self.assertFalse(launched.get('fallback_history'))
            report = self.monitor(worker, reviewer, max_rounds=1, resume=True).run()
            self.assertEqual(report.status, 'action_required', report.summary)
            self.assertEqual(len(reviewer.calls), 1)
            self.assertFalse(worker.calls)
            handled = field_handoff.read(self.run_dir)
            self.assertEqual(handled['fallback']['status'], 'handled')
            store._route_browser_failure(meta, self.run_dir, handled, referee_enabled=True)
            launch.assert_called_once_with('task', 'resume')

    def test_reviewer_reopening_handoff_does_not_repeat_the_same_browser_failure(self):
        from auto_monitor import field_handoff
        from console.tasks import TaskStore

        worker, responses = self.archive_scenario()
        responses[1]['verdict']['field_handoffs'][0].update(kind='browser', case_id='')
        reviewer = ScriptedProvider('reviewer', responses[:2])
        self.assertEqual(self.monitor(worker, reviewer, referee=False, max_rounds=1).run().status, 'action_required')
        original = field_handoff.read(self.run_dir)
        failures = {'1': {'case_id': '', 'reason': '尚未关联获准的执行任务。', 'role': 'reviewer'}}
        original['failed_cases'] = failures
        write_json(self.run_dir / field_handoff.FILE, original)
        store = object.__new__(TaskStore)
        meta = {'id': 'task', 'cwd': str(self.root)}
        with patch.object(store, 'action') as launch:
            store._route_browser_failure(meta, self.run_dir, original)
            launched = field_handoff.read(self.run_dir)
            reviewer = ScriptedProvider('reviewer', [responses[1]])
            worker = FunctionWorker('worker', [])
            report = self.monitor(worker, reviewer, referee=False, max_rounds=1, resume=True).run()
            self.assertEqual(report.status, 'action_required', report.summary)
            self.assertFalse(worker.calls)
            self.assertEqual(len(reviewer.calls), 1)
            reopened = field_handoff.read(self.run_dir)
            self.assertNotEqual(reopened['revision'], launched['revision'])
            self.assertEqual(reopened['fallback_history'], [launched['fallback']['key']])
            store._route_browser_failure(meta, self.run_dir, {**reopened, 'failed_cases': failures})
            launch.assert_called_once_with('task', 'resume')

    def test_failed_field_referee_waits_for_executor_registration_instead_of_relaunching(self):
        from auto_monitor import field_executors, field_handoff, referee_wait
        from console.tasks import TaskStore

        worker, responses = self.archive_scenario()
        responses[1]['verdict']['field_handoffs'][0].pop('case_id')
        reviewer = ScriptedProvider('reviewer', responses[:2])
        self.assertEqual(self.monitor(worker, reviewer, max_rounds=1).run().status, 'action_required')
        value = field_handoff.read(self.run_dir)
        value['failed_cases'] = {'1': {'case_id': '', 'kind': 'observation',
                                       'reason': '现场观察缺少获准执行任务。', 'role': 'reviewer'}}
        write_json(self.run_dir / field_handoff.FILE, value)
        store = object.__new__(TaskStore)
        with tempfile.TemporaryDirectory() as directory:
            store.data_dir = Path(directory)
            meta = {'id': 'task', 'cwd': str(self.root)}
            worker = FunctionWorker('worker', [])
            reviewer = ScriptedProvider('reviewer', [{'verdict': {}, 'exit_code': 1, 'text': 'no output'}])
            with (patch.dict(os.environ, {field_executors.ENV: directory}),
                  patch.object(store, 'action') as launch):
                store._route_browser_failure(meta, self.run_dir, value, referee_enabled=True)
                report = self.monitor(worker, reviewer, max_rounds=1, resume=True).run()
                self.assertEqual(report.status, 'action_required', report.summary)
                self.assertIn('等待可用执行器登记', report.summary)
                self.assertEqual(len(reviewer.calls), 1)
                self.assertFalse(worker.calls)
                handled = field_handoff.read(self.run_dir)
                self.assertEqual(handled['fallback']['status'], 'handled')
                self.assertEqual(handled['fallback_history'], [handled['fallback']['key']])
                wait = json.loads((self.run_dir / referee_wait.FILE).read_text())
                self.assertEqual(wait['trigger'], 'registration_changed')
                self.assertEqual(wait['handoff_revision'], handled['revision'])
                store._route_browser_failure(meta, self.run_dir, handled, referee_enabled=True)
                launch.assert_called_once_with('task', 'resume')
                write_json(store.data_dir / field_executors.CONFIG, {'executors': [{
                    'task_id': 'a' * 32, 'workspace': str(self.root), 'kind': 'observation',
                    'capability': 'mysql-comparison', 'resource': 'mysql-test',
                }]})
                store._route_browser_failure(meta, self.run_dir, handled, referee_enabled=True)
                self.assertEqual(launch.call_count, 2)

    def test_review_interruption_reuses_worker_candidate_and_requires_fresh_review(self):
        worker = self.worker()
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), review_failure(), review_failure(),
            decision('retry_reviewer'), result('F1', 'accepted', status='done')])
        report = self.monitor(worker, reviewer, failure_limit=1).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (1, 5))
        self.assertTrue(all(call['read_only'] for call in reviewer.calls))
        self.assertIn('You are the task Referee', reviewer.calls[3]['prompt'])
        self.assertIn('Watcher 已核对裁判的恢复安排', reviewer.calls[4]['prompt'])
        self.assertIn('"action": "retry_reviewer"', reviewer.calls[4]['prompt'])
        self.assertIn('"round": 1', reviewer.calls[4]['prompt'])
        self.assertEqual(self.journal()[0]['status'], 'applied')
        self.assertEqual([r.index for r in report.records if r.role == 'worker'], [1])
        self.assertEqual([r.index for r in report.records if r.role == 'reviewer'], [1, 1, 1])
        saved = json.loads((self.run_dir / 'state.json').read_text())
        self.assertEqual(saved['usage']['agent_calls'], 6)

    def test_referee_corrects_a_wait_for_an_unregistered_condition(self):
        worker = self.worker()
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), review_failure(), review_failure(),
            decision('wait', wait_for='field_receipt'), decision('retry_reviewer', wait_for=''),
            result('F1', 'accepted', status='done')])
        report = self.monitor(worker, reviewer, failure_limit=1).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertIn('等待条件尚未登记', reviewer.calls[4]['prompt'])
        self.assertEqual(self.journal()[0]['decision']['action'], 'retry_reviewer')

    def test_repeated_worker_failures_get_one_directed_recovery(self):
        worker = FunctionWorker('worker', [
            {**result('F1', 'incomplete'), 'exit_code': 1},
            {**result('F1', 'incomplete'), 'exit_code': 1},
            {**result('F1', 'done', status='done'), 'touch': 'app.py'}])
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), decision('retry_worker'),
            result('F1', 'accepted', status='done')])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (3, 3))
        self.assertNotIn('Watcher 已核对裁判的恢复安排', worker.calls[1]['prompt'])
        self.assertIn('Watcher 已核对裁判的恢复安排', worker.calls[2]['prompt'])
        self.assertIn('"action": "retry_worker"', worker.calls[2]['prompt'])
        self.assertNotIn('"action": "retry_worker"', reviewer.calls[-1]['prompt'])
        self.assertEqual(len(self.journal()), 1)

    def test_no_progress_limit_can_trigger_a_bounded_referee_recovery(self):
        worker = FunctionWorker('worker', [result('F1', 'incomplete', gaps=['Need another approach']) for _ in range(4)]
            + [{**result('F1', 'done', status='done'), 'touch': 'app.py'}])
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), decision('retry_worker'),
            result('F1', 'accepted', status='done')])
        report = self.monitor(worker, reviewer, quality_policy={'no_progress_limit': 3}).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 5)
        self.assertEqual(self.journal()[0]['decision']['action'], 'retry_worker')

    def test_replan_keeps_accepted_work_and_verifies_the_interrupted_candidate(self):
        (self.root / 'a.py').write_text('def parse_input(): return 0\n')
        (self.root / 'b.py').write_text('def parse_input(): return 0\n')
        first = task('FIRST', 'a.py')
        second = final_task('SECOND', 'b.py', depends=['FIRST'])
        verification = {**verification_task('VERIFY_SECOND', 'b.py', depends=['FIRST'])}
        worker = FunctionWorker('worker', [
            {**result('FIRST', 'done', file='a.py'), 'touch': 'a.py'},
            {**result('SECOND', 'incomplete', file='b.py'), 'exit_code': 1,
             'writes': {'b.py': 'def parse_input(): return 42\n'}},
            {**result('SECOND', 'incomplete', file='b.py'), 'exit_code': 1},
            result('VERIFY_SECOND', 'done', file='b.py', status='done')])
        from tests.test_review_first import approve_requirement_coverage
        reviewer = ScriptedProvider('reviewer', [planning(first, [first, second]),
            result('FIRST', 'accepted', file='a.py'), decision('replan'), planning(verification),
            approve_requirement_coverage(), result('VERIFY_SECOND', 'accepted', file='b.py', status='done')])
        monitor = self.monitor(worker, reviewer)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual([item['task']['id'] for item in monitor.function_tasks.accepted], ['FIRST', 'VERIFY_SECOND'])
        self.assertEqual(len(worker.calls), 4)
        self.assertTrue(worker.calls[-1]['read_only'])
        self.assertEqual((self.root / 'a.py').read_text(), 'def parse_input():\n    return 42\n')
        self.assertIn('Referee has directed replanning', reviewer.calls[3]['prompt'])

    def test_identical_recovery_action_is_not_repeated_on_the_same_incident(self):
        worker = self.worker()
        turns = [planning(final_task()), *([review_failure(), review_failure(), decision('retry_reviewer')] * 2)]
        reviewer = ScriptedProvider('reviewer', [*turns, decision('retry_reviewer')])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual([entry['status'] for entry in self.journal()], ['applied', 'failed'])
        worker = FunctionWorker('worker', [])
        reviewer = ScriptedProvider('reviewer', [review_failure(), review_failure()])
        report = self.monitor(worker, reviewer, resume=True, referee=None).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(reviewer.calls), 2)
        self.assertEqual(worker.calls, [])
        self.assertEqual([entry['status'] for entry in self.journal()], ['applied', 'failed'])

    def test_failed_referee_is_not_reissued_blindly_on_resume(self):
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), review_failure(), review_failure(),
            {**decision('retry_reviewer'), 'exit_code': 1}])
        report = self.monitor(self.worker(), reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(self.journal()[0]['status'], 'failed')
        reviewer = ScriptedProvider('reviewer', [review_failure(), review_failure()])
        report = self.monitor(FunctionWorker('worker', []), reviewer, resume=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(reviewer.calls), 2)
        self.assertEqual(len(self.journal()), 1)

    def test_budget_exhaustion_does_not_start_a_referee_or_increase_limits(self):
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), review_failure()])
        report = self.monitor(self.worker(), reviewer, max_agent_calls=3).run()
        self.assertEqual(report.status, 'budget_exceeded', report.summary)
        self.assertEqual(len(reviewer.calls), 2)
        self.assertFalse((self.run_dir / 'referee-decisions.json').exists())

    def test_authentication_failure_does_not_start_a_referee(self):
        reviewer = ScriptedProvider('reviewer', [planning(final_task()),
            {**review_failure(), 'text': '401 unauthorized'}])
        report = self.monitor(self.worker(), reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(reviewer.calls), 2)
        self.assertFalse((self.run_dir / 'referee-decisions.json').exists())

    def test_referee_cannot_accept_delivery_or_request_worker_replay_after_review_transport_failure(self):
        for action in ('done', 'retry_worker'):
            with self.subTest(action=action):
                self.run_dir = self.root / ('run-' + action)
                (self.root / 'app.py').write_text('def parse_input(): return 0\n')
                worker = self.worker()
                reviewer = ScriptedProvider('reviewer', [planning(final_task()), review_failure(), review_failure(), decision(action)])
                report = self.monitor(worker, reviewer).run()
                self.assertEqual(report.status, 'action_required', report.summary)
                self.assertEqual(len(worker.calls), 1)
                self.assertEqual(self.journal()[0]['status'], 'failed')

    def test_read_only_referee_writes_reject_the_decision(self):
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), review_failure(), review_failure(),
            {**decision('retry_reviewer'), 'touch': 'app.py'}])
        report = self.monitor(self.worker(), reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(self.journal()[0]['status'], 'failed')
        self.assertIn('inputs changed', self.journal()[0]['error'])

    def test_stop_during_referee_prevents_retry_and_preserves_the_stop(self):
        worker = self.worker()
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), review_failure(), review_failure(),
            decision('retry_reviewer')])
        monitor = self.monitor(worker, reviewer)
        invoke = monitor._invoke

        def stopped(*args, **kwargs):
            turn = invoke(*args, **kwargs)
            if kwargs['role'] == 'referee':
                monitor.request_stop()
            return turn

        monitor._invoke = stopped
        report = monitor.run()
        self.assertEqual(report.status, 'stopped', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(self.journal()[0]['status'], 'requested')
        self.assertIsNone(monitor._referee_decision)

    def test_referee_model_is_independent_and_preserved_on_resume(self):
        worker = self.worker()
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), review_failure(), review_failure(),
            decision('retry_reviewer')])
        monitor = self.monitor(worker, reviewer, referee_model='independent-model')
        models = []
        invoke = monitor._invoke

        def observed(*args, **kwargs):
            if kwargs['role'] == 'referee':
                models.append(kwargs['model'])
            return invoke(*args, **kwargs)

        emit = monitor._event
        def stop_after_decision(kind, **fields):
            emit(kind, **fields)
            if kind == 'referee_decision':
                monitor.request_stop()

        monitor._invoke, monitor._event = observed, stop_after_decision
        report = monitor.run()
        self.assertEqual(report.status, 'stopped', report.summary)
        self.assertEqual(models, ['independent-model'])
        resumed = self.monitor(FunctionWorker('worker', []),
            ScriptedProvider('reviewer', [result('F1', 'accepted', status='done')]), resume=True, referee=None)
        report = resumed.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(resumed.config.referee_model, 'independent-model')
        self.assertEqual(len(self.journal()), 1)

    def test_replanning_cannot_remove_original_acceptance_criteria(self):
        incomplete_plan = verification_task('VERIFY')
        incomplete_plan['criterion_ids'] = ['main:1']
        worker = FunctionWorker('worker', [
            {**result('F1', 'incomplete'), 'exit_code': 1},
            {**result('F1', 'incomplete'), 'exit_code': 1}])
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), decision('replan'),
            planning(incomplete_plan), planning(incomplete_plan), decision('wait')])
        monitor = self.monitor(worker, reviewer)
        report = monitor.run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(monitor.function_tasks.accepted, [])
        self.assertEqual(monitor.requirements_review.get('status'), 'failed')

    def test_failed_checks_route_back_to_implementation_without_stale_approval(self):
        command = "python3 -c 'from app import parse_input; assert parse_input() == 42'"
        worker = FunctionWorker('worker', [
            {**result('F1', 'done', status='done'), 'source': 'def parse_input(): return 1\n'},
            {**result('F1', 'done', status='done'), 'source': 'def parse_input(): return 42\n'}])
        # A reviewer incorrectly accepting failed checks exhausts its normal
        # report correction, then the referee routes the preserved work to repair.
        reviewer = ScriptedProvider('reviewer', [planning(final_task()),
            result('F1', 'accepted', status='done'), result('F1', 'accepted', status='done'),
            decision('retry_worker'), result('F1', 'accepted', status='done')])
        monitor = self.monitor(worker, reviewer, checks=[command])
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(len(self.journal()), 1)
        self.assertEqual(monitor.function_tasks.accepted[-1]['round'], 2)
        self.assertEqual((self.root / 'app.py').read_text(), 'def parse_input(): return 42\n')

    def test_referee_cannot_retry_approval_of_a_failed_behavior_check(self):
        command = "python3 -c 'from app import parse_input; assert parse_input() == 42'"
        worker = FunctionWorker('worker', [
            {**result('F1', 'done', status='done'), 'source': 'def parse_input(): return 1\n'}])
        reviewer = ScriptedProvider('reviewer', [planning(final_task()),
            result('F1', 'accepted', status='done'), result('F1', 'accepted', status='done'),
            decision('retry_reviewer')])
        report = self.monitor(worker, reviewer, checks=[command]).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('behavioral assertions', self.journal()[0]['error'])
        self.assertEqual(len(worker.calls), 1)

    def test_acceptance_block_redirect_reloads_checkpoint_and_repairs_once(self):
        command = "python3 -c 'import sys; from app import parse_input; sys.exit(0 if parse_input() == 42 else 1)'"
        worker = FunctionWorker('worker', [
            {**result('F1', 'done', status='done'), 'source': 'def parse_input(): return 1\n'},
            {**result('F1', 'done', status='done'), 'source': 'def parse_input(): return 42\n'}])
        reviewer = ScriptedProvider('reviewer', [planning(final_task()),
            result('F1', 'accepted', status='done'), decision('retry_worker'),
            result('F1', 'accepted', status='done')])
        monitor = self.monitor(worker, reviewer, checks=[command])
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(len(reviewer.calls), 4)
        self.assertEqual(monitor.function_tasks.accepted[-1]['round'], 2)
        events = [json.loads(line) for line in (self.run_dir / 'events.jsonl').read_text().splitlines()]
        self.assertEqual(sum(item['event'] == 'referee_decision' for item in events), 1)

    def test_default_turn_timeout_interrupts_a_stuck_worker_before_referee_recovery(self):
        class StuckWorker(FunctionWorker):
            def _command(inner, *args):
                command = super()._command(*args)
                if len(inner.calls) == 1:
                    path = Path(command.argv[-1])
                    path.write_text('import time; time.sleep(5)\n' + path.read_text())
                return command

        worker = StuckWorker('worker', [result('F1', 'incomplete'),
            {**result('F1', 'done', status='done'), 'touch': 'app.py'}])
        reviewer = ScriptedProvider('reviewer', [planning(final_task()), decision('retry_worker'),
            result('F1', 'accepted', status='done')])
        with patch('auto_monitor.referee.TURN_LIMIT_S', .2):
            report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertTrue(next(item for item in report.records if item.role == 'worker').timed_out)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(len(self.journal()), 1)


class RefereeJournalTests(unittest.TestCase):
    def test_distinct_incidents_can_continue_past_the_old_fixed_limit(self):
        with tempfile.TemporaryDirectory() as directory:
            journal = referee.Journal(directory)
            for index in range(15):
                ticket = journal.begin({'tree': str(index)}, 'interrupted')
                journal.update(ticket['id'], 'applied')
            self.assertEqual(len(journal.read()['decisions']), 15)

    def test_interrupted_request_cannot_be_replayed_and_changed_inputs_get_a_new_incident(self):
        with tempfile.TemporaryDirectory() as directory:
            journal = referee.Journal(directory)
            self.assertIsNotNone(journal.begin({'tree': 'original'}, 'interrupted'))
            self.assertIsNone(referee.Journal(directory).begin({'tree': 'original'}, 'interrupted'))
            self.assertIsNotNone(journal.begin({'tree': 'changed'}, 'interrupted'))

    def test_corrupt_evidence_is_preserved(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'referee-decisions.json'
            path.write_text('{')
            with self.assertRaises(ValueError):
                referee.Journal(directory).begin({}, 'failure')
            self.assertEqual(path.read_text(), '{')
