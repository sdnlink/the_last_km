"""Actual controller subprocesses must outrank invented role check results."""
import json
from pathlib import Path
import shlex
import sys
import unittest
from unittest.mock import patch

from auto_monitor import controller_checks
from auto_monitor.supervisor_models import BudgetExceeded
from tests import test_protocol_pipeline as harness
from tests import test_main_merge as merge_harness

ProtocolProvider = harness.ProtocolProvider
message = harness.message


def python(code):
    return shlex.join([sys.executable, '-c', code])


class ControllerCheckTests(unittest.TestCase):
    setUp = harness.ProtocolPipelineTests.setUp
    monitor = harness.ProtocolPipelineTests.monitor
    planned = harness.ProtocolPipelineTests.planned
    init_task = merge_harness.MainMergePipelineTests.init_task

    def saved(self):
        return json.loads((self.run / 'protocol-pipeline.json').read_text())

    def receipt(self, stage='implementation'):
        return self.saved()['controller_checks'][stage]

    def test_invented_worker_success_cannot_reach_reviewer_after_actual_failure(self):
        worker = ProtocolProvider('worker', [message('submit', execution_results=[{
            'check_id': 'check:1', 'command': 'exit 7', 'exit_code': 0,
            'status': 'passed', 'stdout': 'invented success', 'stderr': '', 'artifacts': []}])])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        report = self.monitor(worker, reviewer, checks=['exit 7'], max_rounds=1).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        receipt = self.receipt()
        self.assertFalse(receipt['passed'])
        self.assertEqual(receipt['checks'][0]['exit_code'], 7)
        self.assertEqual(len(reviewer.calls), 1)
        self.assertEqual(self.saved()['phase'], 'execute')
        self.assertFalse(json.loads((self.run / 'state.json').read_text())['function_tasks']['accepted'])

    def test_failed_check_is_repaired_before_review_and_real_log_is_provided(self):
        command = python('from app import parse_input; assert parse_input() == 99; print("actual controller success")')
        worker = ProtocolProvider('worker', [message('submit'), {
            **message('submit'), 'execute': lambda _: 'Path("app.py").write_text("def parse_input(): return 99\\n")'}])
        def review(context):
            receipt = context['controller_checks']['implementation']
            self.assertEqual(receipt['executor'], 'controller')
            self.assertEqual(receipt['context']['candidate_id'], context['candidate_id'])
            log = self.run / receipt['directory'] / receipt['checks'][0]['log']
            self.assertIn('actual controller success', json.loads(log.read_text())['stdout'])
        reviewer = ProtocolProvider('reviewer', [self.planned(), {**message('accept'), 'inspect': review}])
        report = self.monitor(worker, reviewer, checks=[command]).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        events = [json.loads(line) for line in (self.run / 'events.jsonl').read_text().splitlines()]
        self.assertEqual([row['passed'] for row in events if row['event'] == 'controller_checks_completed'], ['False', 'True'])
        self.assertEqual(len(list((self.run / 'controller-checks').glob('*/receipt.json'))), 2)

    def test_source_mutation_in_check_copy_fails_without_touching_candidate(self):
        command = python('from pathlib import Path; Path("app.py").write_text("changed"); print("success")')
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        report = self.monitor(worker, reviewer, checks=[command], max_rounds=1).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertTrue(self.receipt()['source_changed'])
        self.assertFalse(self.receipt()['passed'])
        self.assertEqual(self.source.read_text(), 'def parse_input(): return 42\n')

    def test_check_cannot_write_coordinator_checkpoint(self):
        command = python(f'from pathlib import Path; Path({str(self.run / "protocol-pipeline.json")!r}).write_text("forged")')
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        report = self.monitor(worker, reviewer, checks=[command], max_rounds=1).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        receipt = self.receipt()
        log = self.run / receipt['directory'] / receipt['checks'][0]['log']
        self.assertIn('Read-only file system', json.loads(log.read_text())['stderr'])
        self.assertFalse(receipt['passed'])

    def test_timeout_and_output_limit_never_count_as_passing_exit(self):
        for code, options in [('import time; time.sleep(1)', {'check_timeout_s': .05}),
                              ('print("x" * 100000)', {'max_output_bytes': 12000})]:
            with self.subTest(code=code), self.fresh_run():
                worker = ProtocolProvider('worker', [message('submit')])
                reviewer = ProtocolProvider('reviewer', [self.planned()])
                report = self.monitor(worker, reviewer, checks=[python(code)], max_rounds=1, **options).run()
                self.assertEqual(report.status, 'max_rounds', report.summary)
                self.assertFalse(self.receipt()['passed'])
                receipt = self.receipt()
                log = self.run / receipt['directory'] / receipt['checks'][0]['log']
                result = json.loads(log.read_text())
                self.assertTrue(result['timed_out'] or result['interruption'])

    def fresh_run(self):
        from contextlib import contextmanager
        @contextmanager
        def fresh():
            import tempfile
            with tempfile.TemporaryDirectory(dir=self.root) as folder:
                previous = self.run
                self.run = Path(folder) / 'run'
                try:
                    yield
                finally:
                    self.run = previous
        return fresh()

    def test_missing_sandbox_fails_closed_without_running_command(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        monitor = self.monitor(worker, reviewer, checks=['true'], max_rounds=1)
        with patch.object(controller_checks.shutil, 'which', return_value=None):
            report = monitor.run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('Bubblewrap', report.summary)
        self.assertFalse(worker.calls or reviewer.calls)
        self.assertNotIn('controller_failures', self.saved())
        self.assertNotIn('controller_human', self.saved())

    def test_budget_resume_reuses_intact_controller_receipt_without_new_worker(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        report = self.monitor(worker, reviewer, max_agent_calls=2).run()
        self.assertEqual(report.status, 'budget_exceeded', report.summary)
        previous = self.receipt()
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [message('accept')])
        report = self.monitor(worker, reviewer, resume=True, max_agent_calls=3).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(self.receipt(), previous)
        self.assertFalse(worker.calls)

    def test_crash_before_check_resumes_checking_without_replaying_worker(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        with patch.object(controller_checks, 'run', side_effect=BudgetExceeded('check boundary')):
            report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'budget_exceeded', report.summary)
        self.assertEqual(self.saved()['phase'], 'checking')
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [message('accept')])
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertFalse(worker.calls)

    def successful_monitor(self, **options):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept')])
        monitor = self.monitor(worker, reviewer, **options)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        state = monitor._protocol_state
        monitor.function_tasks.current = monitor.function_tasks.accepted[0]['task']
        return monitor, state

    def test_receipt_rejects_log_tampering_configuration_task_and_binding_changes(self):
        monitor, state = self.successful_monitor()
        self.assertTrue(controller_checks.verified(monitor, state))
        for field in ('input_revision', 'round'):
            with self.subTest(field=field):
                original = state[field]
                state[field] = 'changed'
                self.assertFalse(controller_checks.verified(monitor, state))
                state[field] = original
        monitor.config.checks = ['exit 1']
        with self.assertRaisesRegex(ValueError, '控制器通过回执'):
            controller_checks.require(monitor, state)
        monitor.config.checks = ['true']
        receipt = state['controller_checks']['implementation']
        log = self.run / receipt['directory'] / receipt['checks'][0]['log']
        log.write_text('forged success')
        self.assertFalse(controller_checks.verified(monitor, state))

    def test_receipt_path_and_executor_cannot_be_forged(self):
        monitor, state = self.successful_monitor()
        receipt = state['controller_checks']['implementation']
        receipt['executor'] = 'worker'
        self.assertFalse(controller_checks.verified(monitor, state))
        receipt['executor'] = 'controller'
        for name in ('../outside', 'controller-checks/../outside'):
            receipt['directory'] = name
            self.assertFalse(controller_checks.verified(monitor, state))
        receipt['directory'] = 'controller-checks/link'
        (self.run / receipt['directory']).symlink_to(self.root, target_is_directory=True)
        self.assertFalse(controller_checks.verified(monitor, state))

    def test_empty_commands_do_not_invent_execution_results(self):
        monitor, state = self.successful_monitor(checks=[])
        receipt = state['controller_checks']['implementation']
        self.assertTrue(receipt['passed'])
        self.assertEqual(receipt['checks'], [])
        self.assertEqual(receipt['context']['commands'], [])

    def test_source_change_after_review_cannot_reuse_pass_or_enter_acceptance(self):
        monitor, state = self.successful_monitor()
        self.source.write_text('def parse_input(): return 100\n')
        with self.assertRaisesRegex(ValueError, '源码与已提交候选不一致'):
            controller_checks.require(monitor, state)

    def test_merge_checks_run_again_on_the_precise_combined_candidate(self):
        before = self.init_task()
        worker = ProtocolProvider('worker', [merge_harness.MainMergePipelineTests.implement(self, 99),
            message('submit', execution_results=[merge_harness.MainMergePipelineTests.result(self)])])
        def inspect(context):
            self.assertEqual(merge_harness.git(self.root, 'rev-parse', 'main'), before)
            receipt = context['controller_checks']['merge']
            self.assertTrue(receipt['passed'])
            self.assertEqual(receipt['context']['candidate_id'], context['candidate_id'])
            self.assertEqual(receipt['context']['source'], context['source_directory'])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept'),
            {**message('accept'), 'inspect': inspect}])
        report = self.monitor(worker, reviewer, git_history='required', auto_merge_main=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(merge_harness.git(self.root, 'show', 'main:app.py'), 'def parse_input(): return 99')
        self.assertNotEqual(self.receipt()['directory'], self.receipt('merge')['directory'])

    def test_merge_only_failure_blocks_target_update_even_with_worker_success(self):
        self.init_task()
        merge_harness.git(self.root, 'checkout', 'main')
        (self.root / 'merge_only.txt').write_text('requires regression')
        merge_harness.git(self.root, 'add', 'merge_only.txt')
        merge_harness.git(self.root, '-c', 'user.name=Test', '-c', 'user.email=test@local',
                          'commit', '-qm', '增加合并侧回归数据')
        target = merge_harness.git(self.root, 'rev-parse', 'HEAD')
        merge_harness.git(self.root, 'checkout', 'task')
        worker = ProtocolProvider('worker', [merge_harness.MainMergePipelineTests.implement(self, 99),
            message('submit', execution_results=[merge_harness.MainMergePipelineTests.result(self)])])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept')])
        report = self.monitor(worker, reviewer, checks=['test ! -f merge_only.txt'],
            git_history='required', auto_merge_main=True, max_agent_calls=4).run()
        self.assertEqual(report.status, 'budget_exceeded', report.summary)
        self.assertEqual(merge_harness.git(self.root, 'rev-parse', 'main'), target)
        self.assertTrue(self.receipt()['passed'])
        self.assertFalse(self.receipt('merge')['passed'])
        self.assertEqual(len(reviewer.calls), 2)

    def test_identical_failed_candidate_requires_arbitration_without_more_workers(self):
        worker = ProtocolProvider('worker', [message('submit'), message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        report = self.monitor(worker, reviewer, checks=['exit 7']).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('Referee', report.summary)
        state = self.saved()
        self.assertEqual(state['resume_phase'], 'recover')
        self.assertEqual(list(state['controller_failures'].values())[0]['total'], 2)
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(worker, reviewer, checks=['exit 7'], resume=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertFalse(worker.calls or reviewer.calls)

    def test_three_failed_checks_stop_persistently_across_restart(self):
        worker = ProtocolProvider('worker', [message('submit') for _ in range(3)])
        for value, script in zip((43, 44, 45), worker.scripts):
            script['execute'] = lambda _, value=value: f'Path("app.py").write_text("def parse_input(): return {value}\\n")'
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        report = self.monitor(worker, reviewer, checks=['exit 7']).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('累计失败三次', report.summary)
        self.assertEqual(list(self.saved()['controller_failures'].values())[0]['total'], 3)
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(worker, reviewer, checks=['exit 7'], resume=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertFalse(worker.calls or reviewer.calls)
        self.assertEqual(self.saved()['phase'], 'wait')

    def test_no_submit_or_altered_copy_cannot_receive_controller_approval(self):
        monitor, state = self.successful_monitor()
        state['worker_report']['action'] = 'wait'
        self.assertFalse(controller_checks.verified(monitor, state))
        with self.assertRaisesRegex(ValueError, '尚未提交 submit'):
            controller_checks.run(monitor, state)
        state['worker_report']['action'] = 'submit'
        def corrupt_copy(source, destination):
            destination.write_text('wrong source')
        with patch.object(controller_checks.shutil, 'copy2', side_effect=corrupt_copy):
            self.assertFalse(controller_checks.run(monitor, state))
        self.assertIn('源码副本与候选不一致', state['controller_checks']['implementation']['error'])

    def test_symlink_source_is_preserved_and_external_target_stays_readonly(self):
        external = self.root.parent / (self.root.name + '-external.txt')
        external.write_text('external evidence')
        self.addCleanup(external.unlink)
        (self.root / 'reference.txt').symlink_to(external)
        self.successful_monitor(checks=[python('from pathlib import Path; assert Path("reference.txt").read_text()=="external evidence"')])
        self.assertEqual(external.read_text(), 'external evidence')

    def test_direct_acceptance_rejects_removed_or_tampered_gate(self):
        monitor, state = self.successful_monitor()
        from auto_monitor.protocol_pipeline import _accept
        receipt = state.pop('controller_checks')
        with self.assertRaisesRegex(ValueError, '控制器通过回执'):
            _accept(monitor, state['reviewer_report'], state, monitor._records)
        state['controller_checks'] = receipt
        state['controller_checks']['implementation']['digest'] = 'forged'
        with self.assertRaisesRegex(ValueError, '控制器通过回执'):
            _accept(monitor, state['reviewer_report'], state, monitor._records)

    def test_check_copy_and_cache_cannot_be_redirected_through_symlinks(self):
        monitor, state = self.successful_monitor()
        base = self.run / 'controller-checks'
        base.rename(self.run / 'saved-checks')
        base.symlink_to(self.run / 'saved-checks', target_is_directory=True)
        self.assertFalse(controller_checks.verified(monitor, state))
        with self.assertRaisesRegex(ValueError, '检查目录不能是符号链接'):
            controller_checks.run(monitor, state)
        base.unlink()
        (self.run / 'saved-checks').rename(base)
        cache = self.run / 'controller-cache'
        cache.rmdir()
        cache.symlink_to(self.root, target_is_directory=True)
        self.assertFalse(controller_checks.run(monitor, state))
        self.assertIn('编译缓存不能是符号链接', state['controller_checks']['implementation']['error'])

    def test_stop_during_check_keeps_partial_receipt_and_no_review(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        monitor = self.monitor(worker, reviewer, checks=['true', 'true'])
        original = monitor._process_control
        def stopping(*args, **kwargs):
            original(*args, **kwargs)
            if (monitor._protocol_state.get('phase') == 'checking'
                    and (self.run / 'controller-checks').is_dir()):
                monitor.request_stop()
        with patch.object(monitor, '_process_control', side_effect=stopping):
            report = monitor.run()
        self.assertEqual(report.status, 'stopped', report.summary)
        self.assertFalse(self.receipt()['passed'])
        self.assertFalse(self.receipt()['complete'])
        self.assertEqual(len(reviewer.calls), 1)

    def test_changed_candidate_during_gate_returns_human_without_roles(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        monitor = self.monitor(worker, reviewer)
        original = controller_checks.advance
        def changed(*args, **kwargs):
            self.source.write_text('external update')
            return original(*args, **kwargs)
        with patch.object(controller_checks, 'advance', side_effect=changed):
            report = monitor.run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('源码与已提交候选不一致', report.summary)
        self.assertEqual(self.saved()['resume_phase'], 'checking')
        self.assertEqual(len(reviewer.calls), 1)

    def test_requirement_revisions_do_not_reset_controller_failure_budget(self):
        from auto_monitor.workspace import workspace_fingerprint
        monitor, state = self.successful_monitor()
        monitor.config.checks = ['exit 7']
        for revision in range(1, 4):
            state.update(phase='checking', input_revision=f'revision-{revision}')
            self.source.write_text(f'def parse_input(): return {revision}\n')
            state['candidate_id'] = workspace_fingerprint(self.root, ignore_dir=self.run)
            self.assertFalse(controller_checks.advance(monitor, state, monitor._records))
        self.assertIn('controller_human', state)
        self.assertEqual(list(state['controller_failures'].values())[0]['total'], 3)

    def test_git_checks_inspect_actual_candidate_and_cannot_write_refs(self):
        before = self.init_task()
        worker = ProtocolProvider('worker', [{**message('submit'),
            'execute': lambda _: 'Path("app.py").write_text("def parse_input(): return 99  \\n")'}])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        report = self.monitor(worker, reviewer, checks=['git diff --check', f'git update-ref refs/heads/main {before}'],
                              max_rounds=1).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        receipt = self.receipt()
        self.assertEqual([row['status'] for row in receipt['checks']], ['failed', 'failed'])
        log = self.run / receipt['directory'] / receipt['checks'][0]['log']
        self.assertIn('app.py', json.loads(log.read_text())['stdout'])
        self.assertEqual(merge_harness.git(self.root, 'rev-parse', 'main'), before)

    def test_unavailable_git_metadata_does_not_invent_repository_bindings(self):
        with patch.object(controller_checks.subprocess, 'run', side_effect=FileNotFoundError('git')):
            self.assertEqual(controller_checks._git_environment(self.root), {})

    def test_check_source_alias_points_to_verified_copy_and_keeps_configured_name(self):
        command = python('import os; from pathlib import Path; p=Path(os.environ["FRONTEND_ROOT"]); '
                         'assert p.name=="frontend"; assert (p/"app.py").read_text()=="def parse_input(): return 42\\n"')
        self.successful_monitor(checks=[command], check_source_aliases=['check:1=frontend'])
