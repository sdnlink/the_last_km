"""Check preparation and interruption must preserve useful development progress."""
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

from auto_monitor import controller_checks, controller_environment
from auto_monitor.supervisor_models import BudgetExceeded
from tests import test_controller_checks as checks
from tests import test_main_merge as merge
from tests import test_protocol_pipeline as harness

ProtocolProvider = harness.ProtocolProvider
message = harness.message


class ControllerProgressTests(unittest.TestCase):
    setUp = harness.ProtocolPipelineTests.setUp
    monitor = harness.ProtocolPipelineTests.monitor
    planned = harness.ProtocolPipelineTests.planned
    init_task = merge.MainMergePipelineTests.init_task
    saved = checks.ControllerCheckTests.saved
    receipt = checks.ControllerCheckTests.receipt
    successful_monitor = checks.ControllerCheckTests.successful_monitor

    def test_missing_sandbox_waits_across_restarts_without_spending_role_or_rework_budget(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept')])
        for resume in (False, True, True):
            with patch.object(controller_environment.shutil, 'which', return_value=None):
                report = self.monitor(worker, reviewer, resume=resume).run()
            self.assertEqual(report.status, 'action_required', report.summary)
            self.assertEqual(self.saved()['resume_phase'], 'plan')
            self.assertNotIn('controller_failures', self.saved())
            self.assertNotIn('controller_human', self.saved())
            self.assertFalse(worker.calls or reviewer.calls)
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertNotIn('controller_environment', self.saved())

    def test_sandbox_loss_after_worker_resumes_the_submitted_candidate_without_rework(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        original = controller_environment.problem
        def lost(host):
            return '沙箱暂时不可用' if host._protocol_state['phase'] == 'checking' else original(host)
        with patch.object(controller_environment, 'problem', side_effect=lost):
            report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        before = self.saved()
        self.assertEqual(before['resume_phase'], 'checking')
        self.assertEqual(before['controller_checks']['implementation']['failure_kind'], 'environment')
        self.assertNotIn('controller_failures', before)
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [message('accept')])
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertFalse(worker.calls)
        self.assertEqual(self.saved()['candidate_id'], before['candidate_id'])
        self.assertNotIn('controller_environment', self.saved())

    def test_temporary_source_copy_failure_waits_and_does_not_repeat_worker(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        with patch.object(controller_checks, '_copy_source', side_effect=OSError('temporary storage problem')):
            report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('temporary storage problem', report.summary)
        self.assertNotIn('controller_failures', self.saved())
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [message('accept')])
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertFalse(worker.calls)

    def interrupted_checks(self):
        commands = [checks.python('print("first check")'), checks.python('print("second check")')]
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        monitor = self.monitor(worker, reviewer, checks=commands)
        original = monitor._check_budget
        def interrupt(*args, **kwargs):
            state = monitor._protocol_state
            receipt = state.get('controller_checks', {}).get('implementation', {})
            if state.get('phase') == 'checking' and len(receipt.get('checks', [])) == 1:
                raise BudgetExceeded('budget ended between checks')
            return original(*args, **kwargs)
        with patch.object(monitor, '_check_budget', side_effect=interrupt):
            report = monitor.run()
        self.assertEqual(report.status, 'budget_exceeded', report.summary)
        self.assertEqual(self.saved()['phase'], 'checking')
        self.assertNotIn('controller_failures', self.saved())
        self.assertEqual(len(self.receipt()['checks']), 1)
        self.assertFalse(self.receipt()['complete'])
        return commands

    def finish_checks(self, commands):
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [message('accept')])
        monitor = self.monitor(worker, reviewer, resume=True, checks=commands)
        original = monitor._run_command
        executed = []
        def spy(prepared, *args, **kwargs):
            if monitor._protocol_state.get('phase') == 'checking':
                executed.append(prepared.argv[-1])
            return original(prepared, *args, **kwargs)
        with patch.object(monitor, '_run_command', side_effect=spy):
            report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertFalse(worker.calls)
        return executed

    def test_budget_resume_reuses_only_completed_verified_checks(self):
        commands = self.interrupted_checks()
        old = self.receipt()
        executed = self.finish_checks(commands)
        self.assertEqual(executed, [commands[1]])
        new = self.receipt()
        self.assertTrue(new['passed'])
        self.assertNotEqual(old['directory'], new['directory'])
        self.assertIn(old['directory'], new['checks'][0]['reused_from'])
        log = self.run / new['directory'] / new['checks'][0]['log']
        self.assertEqual(json.loads(log.read_text())['stdout'], 'first check\n')

    def test_tampered_partial_log_is_rerun_and_cannot_be_reused(self):
        commands = self.interrupted_checks()
        receipt = self.receipt()
        (self.run / receipt['directory'] / receipt['checks'][0]['log']).write_text('forged passing log')
        self.assertEqual(self.finish_checks(commands), commands)
        self.assertNotIn('reused_from', self.receipt()['checks'][0])

    def test_partial_receipt_with_changed_source_is_not_reusable(self):
        commands = self.interrupted_checks()
        state = self.saved()
        receipt = state['controller_checks']['implementation']
        receipt['source_changed'] = True
        receipt['digest'] = controller_checks.candidate_checks.digest({key: value for key, value in receipt.items() if key != 'digest'})
        (self.run / 'protocol-pipeline.json').write_text(json.dumps(state))
        self.assertEqual(self.finish_checks(commands), commands)

    def test_partial_receipt_with_escaping_path_cannot_reuse_results(self):
        commands = self.interrupted_checks()
        state = self.saved()
        receipt = state['controller_checks']['implementation']
        receipt['directory'] = '../foreign-checks'
        (self.run / 'protocol-pipeline.json').write_text(json.dumps(state))
        self.assertEqual(self.finish_checks(commands), commands)

    def preparation_interruption(self, defect):
        commands = [checks.python('print("first check")'), checks.python('print("second check")')]
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        original = controller_checks._command
        def unavailable(host, command, *args):
            if command == commands[1]:
                if defect == 'binary':
                    with patch.object(controller_checks.shutil, 'which', return_value=None):
                        return original(host, command, *args)
                cache = self.run / 'controller-cache'
                cache.rmdir()
                cache.symlink_to(self.root, target_is_directory=True)
            return original(host, command, *args)
        with patch.object(controller_checks, '_command', side_effect=unavailable):
            report = self.monitor(worker, reviewer, checks=commands).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(self.receipt()['checks']), 1)
        self.assertEqual(self.receipt()['failure_kind'], 'environment')
        self.assertNotIn('controller_failures', self.saved())
        if defect == 'cache':
            cache = self.run / 'controller-cache'
            cache.unlink()
            cache.mkdir()
        self.assertEqual(self.finish_checks(commands), commands)

    def test_preparation_failure_after_one_check_revalidates_every_check_after_repair(self):
        self.preparation_interruption('binary')

    def test_cache_redirect_after_probe_is_rejected_and_rechecked_after_repair(self):
        self.preparation_interruption('cache')

    def test_scope_selection_keeps_registered_checks_with_dynamic_observations_and_runs_final_suite(self):
        commands = [checks.python('print("targeted")'), checks.python('print("full suite")')]
        assignment = {**self.final, 'id': 'F1', 'delivery_scope': 'function',
                      'check_ids': ['check:1', 'metric:bucket-depth']}
        final = {**self.final, 'depends_on': ['F1']}
        def inspect(context):
            self.assertEqual(context['approved_check_commands'], commands[:1])
            self.assertIn('metric:bucket-depth', context['requested_check_ids'])
        worker = ProtocolProvider('worker', [{**message('submit'), 'inspect': inspect}, message('submit')])
        reviewer = ProtocolProvider('reviewer', [message('dispatch', plan=[assignment, final],
            modules=harness._verdict('continue')['modules']), message('accept'), message('accept')])
        monitor = self.monitor(worker, reviewer, checks=commands)
        original = monitor._run_command
        actual = []
        def spy(prepared, *args, **kwargs):
            if monitor._protocol_state.get('phase') == 'checking':
                actual.append((monitor.function_tasks.current['id'], prepared.argv[-1]))
            return original(prepared, *args, **kwargs)
        with patch.object(monitor, '_run_command', side_effect=spy):
            report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(actual, [('F1', commands[0]), ('FINAL', commands[0]), ('FINAL', commands[1])])

    def test_merge_scope_runs_full_registered_suite_after_targeted_implementation(self):
        self.init_task()
        commands = [checks.python('print("targeted")'), checks.python('print("merge regression")')]
        assignment = {**self.final, 'id': 'F1', 'delivery_scope': 'function'}
        final = {**self.final, 'depends_on': ['F1']}
        def inspect(context):
            self.assertEqual(context['approved_check_commands'], commands)
        worker = ProtocolProvider('worker', [merge.MainMergePipelineTests.implement(self, 99),
            {**message('submit', execution_results=[merge.MainMergePipelineTests.result(self)]), 'inspect': inspect},
            message('submit')])
        reviewer = ProtocolProvider('reviewer', [message('dispatch', plan=[assignment, final],
            modules=harness._verdict('continue')['modules']), message('accept'), message('accept'), message('accept')])
        report = self.monitor(worker, reviewer, checks=commands, git_history='required', auto_merge_main=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        merge_receipt = self.receipt('merge')
        self.assertEqual(merge_receipt['context']['task']['id'], 'F1')
        self.assertEqual(merge_receipt['context']['commands'], commands)
        self.assertTrue(merge_receipt['passed'])

    def test_module_scope_runs_its_declared_global_and_module_checks(self):
        commands = [checks.python('print("selected global")'), checks.python('print("final global")')]
        module_check = checks.python('print("module check")')
        assignment = {**self.final, 'id': 'M1', 'delivery_scope': 'module'}
        final = {**self.final, 'depends_on': ['M1']}
        modules = harness._verdict('continue')['modules']
        modules[0]['checks'] = [module_check]
        def inspect(context):
            self.assertEqual(context['approved_check_commands'], [commands[0], module_check])
        worker = ProtocolProvider('worker', [{**message('submit'), 'inspect': inspect}, message('submit')])
        reviewer = ProtocolProvider('reviewer', [message('dispatch', plan=[assignment, final], modules=modules),
            message('accept'), message('accept')])
        report = self.monitor(worker, reviewer, checks=commands).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(self.receipt()['context']['commands'], [*commands, module_check])

    def test_failed_mount_probe_blocks_roles_and_can_be_retried_after_environment_repair(self):
        original = subprocess.run
        def denied(argv, *args, **kwargs):
            if Path(argv[0]).name == 'bwrap':
                return subprocess.CompletedProcess(argv, 1, stdout='', stderr='bwrap: permission denied')
            return original(argv, *args, **kwargs)
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept')])
        with patch.object(controller_environment.subprocess, 'run', side_effect=denied):
            report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('bwrap: permission denied', report.summary)
        self.assertFalse(worker.calls or reviewer.calls)
        self.assertNotIn('controller_failures', self.saved())
        self.assertFalse(list(self.root.glob('.controller-probe-*')))
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)

    def test_probe_launch_failure_is_an_environment_problem(self):
        monitor, _ = self.successful_monitor()
        del monitor._controller_sandbox_identity
        with patch.object(controller_environment.subprocess, 'run', side_effect=OSError('cannot start sandbox')):
            self.assertIn('cannot start sandbox', controller_environment.problem(monitor))

    def test_environment_wait_does_not_reset_report_correction_budget(self):
        worker = ProtocolProvider('worker', [{'verdict': {}, 'text': 'not json'}])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        original = controller_environment.problem
        def unavailable_during_correction(host):
            return '沙箱暂时维护' if host._protocol_state.get('format_attempts') else original(host)
        with patch.object(controller_environment, 'problem', side_effect=unavailable_during_correction):
            report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(self.saved()['format_attempts'], 1)
        worker = ProtocolProvider('worker', [{'verdict': {}, 'text': 'not json'} for _ in range(2)])
        reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(self.saved()['format_attempts'], 3)
        self.assertEqual(len(worker.calls), 2)
