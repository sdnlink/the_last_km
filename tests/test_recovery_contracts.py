"""Readonly recovery executes checks and exposes the same protocol it enforces."""
import copy
import re
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

from auto_monitor import check_git_tree, field_handoff, function_tasks, referee
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.test_function_assignment_ids import final_task
from tests.test_function_dispatch import CHECK, FunctionWorker, plan, result, task
from tests.test_supervisor import ScriptedProvider


def handoff(**changes):
    return {'kind': 'observation', 'title': '补齐正式检查', 'owner': 'Watcher',
            'evidence_needed': '执行原固定检查并保存实际输出', 'case_id': '', 'capability': '',
            'source_task_id': '', 'source_check_id': '', 'depends_on': [], **changes}


class RecoveryContractTests(unittest.TestCase):
    def test_schema_exposes_case_and_source_constraints_used_at_runtime(self):
        variants = field_handoff.REQUEST_SCHEMA['items']['anyOf']
        samples = [(handoff(), True), (handoff(case_id='VERIFY1'), False),
                   (handoff(source_task_id='VERIFY1', source_check_id='regression:1'), True),
                   (handoff(source_task_id='VERIFY1', source_check_id='regression:1', case_id='watcher-check-archive'), False),
                   (handoff(source_task_id='VERIFY1', source_check_id='check:1; regression:1'), False),
                   (handoff(case_id='watcher-check-archive'), True),
                   (handoff(kind='browser', case_id='chrome-login'), True),
                   (handoff(kind='browser', case_id='Chrome_LOGIN'), False),
                   (handoff(kind='deployment', case_id='chrome-login'), False)]
        for row, expected in samples:
            with self.subTest(row=row):
                accepted = any(all(
                    ('enum' not in spec or row[key] in spec['enum'])
                    and ('pattern' not in spec or re.fullmatch(spec['pattern'], row[key]))
                    for key, spec in variant['properties'].items()) for variant in variants)
                self.assertEqual(bool(accepted), expected)
                self.assertEqual(field_handoff.requests_valid([row]), expected)
        error = field_handoff.request_problem([handoff(case_id='VERIFY1')])
        self.assertIn('请填空字符串', error)
        self.assertIn('source_task_id', error)

    def test_handoff_instructions_are_present_even_when_kind_is_missing(self):
        for assignment in [task('VERIFY1', 'app.py'), {**task('VERIFY1', 'app.py'), 'kind': 'verification'}]:
            prompt = function_tasks.verdict_contract('reviewer', assignment)
            self.assertIn('不能填写任务编号', prompt)
            self.assertIn('source_task_id=VERIFY1', prompt)
            self.assertIn('尚未执行的检查', prompt)

    def test_started_function_can_narrow_without_losing_contract_or_gaining_writes(self):
        original = task('VERIFY1', 'app.py')
        readonly = {**original, 'kind': 'verification'}
        self.assertTrue(Supervisor._can_continue_started_assignment(original, readonly))
        for changed in [{**readonly, 'file': 'other.py'}, {**readonly, 'check_ids': []},
                        {**readonly, 'criterion_ids': []}, {**readonly, 'depends_on': ['OTHER']},
                        {**readonly, 'test_files': ['tests/test_added.py']},
                        {**readonly, 'edit_files': ['app.py']}]:
            self.assertFalse(Supervisor._can_continue_started_assignment(original, changed))
        self.assertFalse(Supervisor._can_continue_started_assignment(readonly, original))
        self.assertFalse(function_tasks.read_only_intent(original))
        self.assertFalse(function_tasks.read_only_intent({**original, 'boundaries': ['Use the original directory as a read-only reference.']}))

    def test_readonly_plan_is_corrected_before_worker_and_formal_check_runs(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = 'def parse_input():\n    return 42\n'
            (root / 'app.py').write_text(source)
            invalid = {**final_task(), 'boundaries': ['只读核验，禁止修改源码。']}
            readonly = {**invalid, 'kind': 'verification'}
            worker = FunctionWorker('worker', [result('F1', 'done', status='done')])
            reviewer = ScriptedProvider('reviewer', [plan(invalid), plan(readonly), result('F1', 'accepted', status='done')])
            monitor = Supervisor(RunConfig('核对既有实现', root, worker, reviewer=reviewer,
                workflow='review-first', function_dispatch=True, git_history='off', run_dir=root/'run',
                retry_delay_s=0, review_every=0, max_rounds=2, checks=[CHECK]), log=lambda _: None)
            report = monitor.run()
            self.assertEqual(report.status, 'done', report.summary)
            self.assertEqual(len(worker.calls), 1)
            self.assertEqual(len(reviewer.calls), 3)
            self.assertIn('kind=verification', reviewer.calls[1]['prompt'])
            self.assertEqual((root/'app.py').read_text(), source)
            record = next(r for r in report.records if r.role == 'worker')
            receipt = record.watcher_result['candidate_checks']
            self.assertTrue(receipt['passed'] and receipt['complete'])
            self.assertEqual(len(receipt['checks']), 1)
            self.assertTrue((root/'run'/receipt['checks'][0]['log']).is_file())

    def test_malformed_case_gets_actionable_repair_without_repeating_worker(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            bad = result('F1', 'accepted', status='done')
            bad['verdict']['field_handoffs'] = [handoff(case_id='F1')]
            worker = FunctionWorker('worker', [{**result('F1', 'done', status='done'), 'touch': 'app.py'}])
            reviewer = ScriptedProvider('reviewer', [plan(final_task()), bad, result('F1', 'accepted', status='done')])
            monitor = Supervisor(RunConfig('实现既有派单', root, worker, reviewer=reviewer,
                workflow='review-first', function_dispatch=True, git_history='off', run_dir=root/'run',
                retry_delay_s=0, review_every=0, max_rounds=2, checks=[CHECK]), log=lambda _: None)
            report = monitor.run()
            self.assertEqual(report.status, 'done', report.summary)
            self.assertEqual(len(worker.calls), 1)
            self.assertEqual(len(reviewer.calls), 3)
            self.assertIn('任务编号应填写 source_task_id', reviewer.calls[-1]['prompt'])

    def test_fingerprint_misuse_reports_actual_git_tree_and_referee_receives_mapping(self):
        fingerprint, git_tree = 'a'*64, 'b'*40
        record = SimpleNamespace(index=6, tree=fingerprint, verdict=SimpleNamespace(task_id='VERIFY1'),
            watcher_result={'candidate_checks': {'digest': 'receipt', 'context': {
                'tree': fingerprint, 'candidate_git_tree': git_tree, 'publication_tree': git_tree}}})
        monitor = object.__new__(Supervisor)
        with self.assertRaisesRegex(ValueError, git_tree):
            monitor._git_tree_supplements(record, [{'git_tree': fingerprint}])
        saved = copy.deepcopy(record.watcher_result)
        context = monitor._recovery_candidate(record)
        self.assertEqual(context['workspace_fingerprint'], fingerprint)
        self.assertEqual(context['candidate_git_tree'], git_tree)
        self.assertEqual(record.watcher_result, saved)
        prompt = referee.prompt({'candidate': context})
        self.assertIn(check_git_tree.IDENTITY_INSTRUCTIONS, prompt)
        self.assertIn(git_tree, prompt)


if __name__ == '__main__':
    unittest.main()
