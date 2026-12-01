"""Independent acceptance advances submitted functions without report resubmission."""
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.supervisor import RunConfig, Supervisor
from tests.test_function_assignment_ids import final_task
from tests.test_function_dispatch import CHECK, FunctionWorker, plan, result, task
from auto_monitor import field_handoff
from tests.test_supervisor import ScriptedProvider


SOURCE = 'def parse_input():\n    return 42\n'


def submission(*, final=False):
    value = result('F1', 'done', status='done' if final else 'continue')
    value['verdict'].update(
        gaps=['Watcher checks and reviewer acceptance are pending; not claimed as passed.'],
        next_actions=['watcher 执行固定检查；reviewer 独立验收。'])
    return {**value, 'source':SOURCE}


def approval(*, close=False, next_task=None):
    value = result('F1', 'accepted', status='done' if next_task is None else 'continue', next_task=next_task)
    if close:
        value['verdict']['issue_resolutions'] = [{'id':'AUD-1',
            'summary':'The report handoff is not an implementation defect; current code and tests meet F1.',
            'evidence':['app.py']}]
    return value


class FunctionReportAcceptanceTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.run_dir = self.root/'run'

    def monitor(self, worker, reviewer, **kwargs):
        kwargs.setdefault('max_rounds', 1)
        return Supervisor(RunConfig('Implement the original request', self.root, worker,
            reviewer=reviewer, workflow='review-first', function_dispatch=True,
            git_history='off', run_dir=self.run_dir, retry_delay_s=0,
            review_every=0, checks=[CHECK], **kwargs), log=lambda _:None)

    def seed_report_issue(self, monitor):
        emit = monitor._event
        def event(kind, **data):
            emit(kind, **data)
            if kind == 'function_assigned' and data['task_id'] == 'F1':
                monitor._function_issue_ids = monitor.audit.record(
                    ['main/F1 completion report contains nonempty gaps and next_actions; source is correct.'], 0, ['main'])
        monitor._event = event

    def test_nonempty_report_notes_do_not_block_final_acceptance_or_watcher_checks(self):
        checked = self.root/'run/acceptance-ran'
        command = "python3 -c 'from pathlib import Path; Path(\"run/acceptance-ran\").touch()'"
        worker = FunctionWorker('worker', [submission(final=True)])
        reviewer = ScriptedProvider('reviewer', [plan(final_task()), approval()])
        monitor = self.monitor(worker, reviewer)
        monitor.config.checks.append(command)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (1, 2))
        self.assertTrue(checked.exists())
        raw = json.loads((self.run_dir/'001-worker-text.md').read_text())
        self.assertTrue(raw['gaps'] and raw['next_actions'])
        worker_record = next(r for r in report.records if r.role == 'worker')
        self.assertEqual(worker_record.watcher_result['function_assessment']['original']['gaps'], raw['gaps'])

    def test_report_issue_closes_and_next_function_starts_on_first_acceptance(self):
        second = final_task('F2', 'next.py', depends=['F1'])
        worker = FunctionWorker('worker', [submission(),
            {**result('F2', 'done', status='done', file='next.py'), 'touch':'next.py'}])
        final_review = result('F2', 'accepted', status='done', file='next.py')
        final_review['verdict']['issue_resolutions'] = approval(close=True)['verdict']['issue_resolutions']
        reviewer = ScriptedProvider('reviewer', [plan(task('F1', 'app.py')),
            approval(close=True, next_task=second), final_review])
        monitor = self.monitor(worker, reviewer, max_rounds=2)
        self.seed_report_issue(monitor)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (2, 3))
        self.assertEqual((self.root/'app.py').read_text(), SOURCE)
        saved = json.loads((self.run_dir/'state.json').read_text())
        self.assertEqual([item['task']['id'] for item in saved['function_tasks']['accepted']], ['F1','F2'])
        self.assertEqual(saved['audit_issues']['items'][0]['status'], 'resolved')

    def test_worker_closure_suggestions_do_not_close_audit_or_trigger_worker_resubmission(self):
        completed = submission(final=True)
        completed['verdict']['issue_resolutions'] = approval(close=True)['verdict']['issue_resolutions']
        worker = FunctionWorker('worker', [completed])
        reviewer = ScriptedProvider('reviewer', [plan(final_task()), approval()])
        monitor = self.monitor(worker, reviewer)
        self.seed_report_issue(monitor)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (1, 2))
        self.assertEqual(monitor.audit.items[0]['status'], 'open')

    def test_missing_closure_evidence_is_deferred_without_repeating_accepted_work(self):
        worker = FunctionWorker('worker', [submission(final=True)])
        rejected = approval(close=True)
        rejected['verdict']['issue_resolutions'][0]['evidence'] = ['not-present.py']
        reviewer = ScriptedProvider('reviewer', [plan(final_task()), rejected])
        monitor = self.monitor(worker, reviewer)
        self.seed_report_issue(monitor)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (1, 2))
        self.assertEqual(monitor.audit.items[0]['status'], 'open')
        followup = json.loads((self.run_dir/'001-audit-follow-up.json').read_text())
        self.assertEqual(followup['issue_resolutions'], rejected['verdict']['issue_resolutions'])
        self.assertEqual(followup['task_id'], 'F1')
        self.assertIn('Cite an existing project file', followup['reason'])
        self.assertEqual(report.records[-1].watcher_result['audit_status'], 'deferred')

    def test_reviewer_cannot_close_an_issue_using_an_unrecorded_check(self):
        worker = FunctionWorker('worker', [submission(final=True)])
        approved = approval(close=True)
        approved['verdict']['issue_resolutions'][0]['evidence'] = ['check:999-check-01.log']
        reviewer = ScriptedProvider('reviewer', [plan(final_task()), approved])
        monitor = self.monitor(worker, reviewer)
        self.seed_report_issue(monitor)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (1, 2))
        self.assertEqual(monitor.audit.items[0]['status'], 'open')

    def test_deferred_audit_update_dispatches_the_next_assignment(self):
        second = final_task('F2', 'next.py', depends=['F1'])
        worker = FunctionWorker('worker', [submission(),
            {**result('F2', 'done', status='done', file='next.py'), 'touch': 'next.py'}])
        accepted = approval(close=True, next_task=second)
        accepted['verdict']['issue_resolutions'][0]['evidence'] = ['handoff:unknown:1 观察记录']
        reviewer = ScriptedProvider('reviewer', [plan(task('F1', 'app.py')), accepted,
            result('F2', 'accepted', status='done', file='next.py')])
        monitor = self.monitor(worker, reviewer, max_rounds=2)
        self.seed_report_issue(monitor)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (2, 3))
        self.assertEqual([row['task']['id'] for row in monitor.function_tasks.accepted], ['F1', 'F2'])
        self.assertEqual(monitor.audit.items[0]['status'], 'open')
        first = next(row for row in report.records if row.role == 'reviewer' and row.index == 1)
        self.assertEqual(first.verdict.task_status, 'accepted')
        self.assertEqual(first.watcher_result['audit_status'], 'deferred')

    def test_bad_historical_closure_does_not_prevent_browser_handoff(self):
        verification = {**final_task(), 'kind': 'verification'}
        (self.root/'app.py').write_text(SOURCE)
        submission = result('F1', 'incomplete', gaps=['等待浏览器操作'])
        submission['verdict']['blockers'] = ['本轮浏览器回执尚未收齐']
        worker = FunctionWorker('worker', [submission])
        review = result('F1', 'changes_required', gaps=['需要本轮浏览器操作回执'])
        review['verdict'].update(blockers=['浏览器实测待补齐'],
            issue_resolutions=[{'id': 'AUD-1', 'summary': '历史模块检查已通过',
                                'evidence': ['handoff:old-revision:1 历史模块回执']}],
            field_handoffs=[{'kind': 'browser', 'title': '最终交互核对', 'owner': 'Chrome',
                             'evidence_needed': '打开当前候选并切换方案，刷新后核对状态'}])
        reviewer = ScriptedProvider('reviewer', [plan(verification), review])
        monitor = self.monitor(worker, reviewer)
        self.seed_report_issue(monitor)
        report = monitor.run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (1, 2))
        handoff = field_handoff.read(self.run_dir)
        self.assertEqual(handoff['binding']['task_id'], 'F1')
        self.assertEqual(handoff['items'][0]['kind'], 'browser')
        self.assertEqual(monitor.audit.items[0]['status'], 'open')
        self.assertEqual(report.records[-1].watcher_result['audit_status'], 'deferred')

    def test_legacy_report_downgrade_resumes_review_without_worker_resubmission(self):
        completed = submission(final=True)
        completed['verdict']['issue_resolutions'] = approval(close=True)['verdict']['issue_resolutions']
        worker = FunctionWorker('worker', [completed])
        reviewer = ScriptedProvider('reviewer', [plan(final_task())])
        def old_validator(monitor, verdict):
            verdict.status = 'continue'
            verdict.task_status = 'incomplete'
            verdict.gaps.append('Report only the dispatched function with its exact task ID and verified completion evidence.')
        with patch.object(Supervisor, '_validate_function_worker', old_validator):
            report = self.monitor(worker, reviewer, max_agent_calls=2,
                quality_policy={'review_changed_files':1}).run()
        self.assertEqual(report.status, 'budget_exceeded', report.summary)
        saved = json.loads((self.run_dir/'state.json').read_text())
        saved['audit_issues'] = {'next_id':2, 'pruned_closed':0, 'items':[{
            'id':'AUD-1', 'summary':'main/F1 report formatting rejected; implementation verified.',
            'module_ids':['main'], 'status':'open', 'first_seen_round':1, 'last_seen_round':1,
            'resolved_round':0, 'resolution':None, 'tree':''}]}
        saved['function_issue_ids'] = ['AUD-1']
        (self.run_dir/'state.json').write_text(json.dumps(saved))
        worker = FunctionWorker('worker', [])
        reviewer = ScriptedProvider('reviewer', [approval(close=True)])
        report = self.monitor(worker, reviewer, resume=True, max_agent_calls=3).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((len(worker.calls), len(reviewer.calls)), (0, 1))
        self.assertIn('close that invalid finding in this same review', reviewer.calls[0]['prompt'])
        self.assertEqual((self.root/'app.py').read_text(), SOURCE)

    def test_real_unfinished_work_cannot_be_promoted_from_legacy_report_recovery(self):
        worker = FunctionWorker('worker', [{**result('F1','incomplete',gaps=['Malformed input is accepted']), 'source':SOURCE}])
        reviewer = ScriptedProvider('reviewer', [plan(final_task())])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'max_rounds', report.summary)
        self.assertFalse(any(r.watcher_result.get('submission_recovered') for r in report.records))


if __name__ == '__main__':
    unittest.main()
