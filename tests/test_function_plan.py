"""Complete reviewer plans remain distinct from the single active dispatch."""
import copy
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor import function_plan
from auto_monitor.function_tasks import FunctionTasks
from auto_monitor.modules import ModuleLedger
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.test_function_dispatch import FunctionWorker, task, plan, result, CHECK
from tests.test_review_first import BRIEF
from tests.test_supervisor import ScriptedProvider, _verdict


def tasks():
    first = task('F1', 'a.py')
    final = task('F2', 'b.py', depends=['F1'], scope='requirement')
    return first, final


def complete_plan(first, final):
    value = plan(first)
    parsed = json.loads(value['text'])
    parsed['function_plan'] = [first, final]
    value['text'] = json.dumps(parsed)
    return value


class CompleteFunctionPlanTests(unittest.TestCase):
    def test_final_assignment_can_narrow_to_read_only_without_dropping_checks(self):
        final = tasks()[1]
        readonly = {**final, 'kind': 'verification'}
        self.assertTrue(Supervisor._can_continue_started_assignment(final, readonly))
        for changed in ({**readonly, 'check_ids': []}, {**readonly, 'criterion_ids': []},
                        {**readonly, 'symbol': 'other'}, {**readonly, 'edit_files': ['a.py']},
                        {**readonly, 'test_files': ['tests/test_cost.py']}):
            self.assertFalse(Supervisor._can_continue_started_assignment(final, changed))
        self.assertFalse(Supervisor._can_continue_started_assignment({**final, 'edit_files': ['a.py']}, readonly))
        self.assertFalse(Supervisor._can_continue_started_assignment(readonly, final))

    def test_remaining_plan_orders_dependencies_and_omits_identical_accepted_replays(self):
        first, final = tasks()
        done = task('DONE', 'a.py')
        ledger = FunctionTasks({'current': None, 'accepted': [
            {'task': done, 'round': 1, 'tree': 'a' * 64, 'evidence': []}]})
        middle = task('MIDDLE', 'a.py', depends=['F1'])
        final = {**final, 'depends_on': ['MIDDLE']}
        rows = [first, final, done, middle, copy.deepcopy(middle)]
        before = copy.deepcopy(rows)
        ordered = function_plan.order_remaining(rows, first, ledger)
        self.assertEqual([row['id'] for row in ordered], ['F1', 'MIDDLE', 'F2'])
        self.assertEqual(rows, before)
        milestone = {**middle, 'id': 'MODULE', 'delivery_scope': 'module', 'depends_on': ['F1']}
        late_work = {**middle, 'id': 'LATE', 'depends_on': ['F1']}
        end = {**final, 'depends_on': ['MODULE', 'LATE']}
        milestones_after_work = function_plan.order_remaining([first, milestone, late_work, end], first, ledger)
        self.assertEqual([row['id'] for row in milestones_after_work], ['F1', 'LATE', 'MODULE', 'F2'])
        described = {**middle, 'objective': '保留另一项说明',
                     'verification': ['记录另一项实际观察'], 'boundaries': ['保留附加限制']}
        merged = function_plan.order_remaining([first, final, middle, described], first, ledger)
        self.assertEqual([row['id'] for row in merged], ['F1', 'MIDDLE', 'F2'])
        self.assertEqual(merged[1]['verification'], middle['verification'] + described['verification'])
        self.assertEqual(merged[1]['boundaries'], middle['boundaries'] + described['boundaries'])
        prerequisite = task('PREREQUISITE', 'b.py', depends=['F1'])
        needs_saved = {**middle, 'depends_on': ['PREREQUISITE']}
        restored = function_plan.order_remaining([first, final, needs_saved], first, ledger,
                                                {'tasks': [prerequisite]})
        self.assertEqual([row['id'] for row in restored], ['F1', 'PREREQUISITE', 'MIDDLE', 'F2'])
        for invalid in ([first, {**middle, 'depends_on': ['MISSING']}, final],
                        [first, {**middle, 'depends_on': ['F2']}, final],
                        [first, {**done, 'objective': 'Changed accepted work'}, middle, final],
                        [first, middle, {**middle, 'outputs': 'Conflicting definition'}, final]):
            self.assertEqual(function_plan.order_remaining(invalid, first, ledger), invalid)

    def test_chinese_expected_result_variants_retain_concrete_assertions(self):
        for expected in ['应输出 snapshot_copy 独立耗时', '应该输出独立耗时', '应当输出独立耗时', '则输出独立耗时',
                         '每次输出应恰有一个 snapshot_copy 数值字段']:
            self.assertEqual(function_plan.assertion_problems({**tasks()[0],
                'verification': ['给定 256 行数据 | 当执行基准 | ' + expected]}), [])
        self.assertTrue(function_plan.assertion_problems({**tasks()[0],
            'verification': ['给定 256 行数据 | 当执行基准 | 应测试通过']}))

    def test_declared_test_repeated_in_edit_manifest_keeps_its_separate_permissions(self):
        from auto_monitor.function_tasks import validate

        source = {**tasks()[0], 'edit_files': ['a.py', 'tests/test_costs.py'],
                  'test_files': ['tests/test_costs.py']}
        saved = copy.deepcopy(source)
        normalized = validate(source)
        self.assertEqual(normalized['edit_files'], ['a.py'])
        self.assertEqual(normalized['test_files'], ['tests/test_costs.py'])
        self.assertEqual(source, saved)
        unowned = validate({**source, 'test_files': []})
        self.assertIn('tests/test_costs.py', unowned['edit_files'])

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.run = self.root / 'run'
        for name in ('a.py', 'b.py'):
            (self.root / name).write_text('def parse_input():\n    return 0\n')

    def monitor(self, worker, reviewer, resume=False, **extra):
        return Supervisor(RunConfig('' if resume else 'Implement both functions.', self.root, worker,
            reviewer=reviewer, workflow='auto' if resume else 'review-first', full_function_plan=True,
            function_dispatch=True, run_dir=self.run, resume=resume, git_history='off',
            checks=[CHECK], max_rounds=5, retry_delay_s=0, **extra), log=lambda _: None)

    def worker(self):
        return FunctionWorker('worker', [{**result('F1', 'done', file='a.py'), 'touch':'a.py'},
            {**result('F2', 'done', file='b.py', status='done'), 'touch':'b.py'}])

    def test_full_plan_saved_before_worker_and_serially_claimed_after_acceptance(self):
        first, final = tasks()
        root = self.run
        class ObservingWorker(FunctionWorker):
            def _command(inner, *args, **kwargs):
                saved = json.loads((root / 'state.json').read_text())
                self.assertEqual([task['id'] for task in saved['function_plan']['tasks']], ['F1', 'F2'])
                return super()._command(*args, **kwargs)
        worker = ObservingWorker('worker', self.worker().scripts)
        first_review = complete_plan(first, final)
        body = json.loads(first_review['text'])
        body['next_task_id'] = body.pop('next_task')['id']
        first_review['text'] = json.dumps(body)
        reviewer = ScriptedProvider('reviewer', [first_review,
            result('F1', 'accepted', file='a.py'), result('F2', 'accepted', file='b.py', status='done')])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(reviewer.calls), 3)
        self.assertIn('COMPLETE ordered list', reviewer.calls[0]['prompt'])
        self.assertIn('Given setup | When operation | Then expected observation', reviewer.calls[0]['prompt'])
        self.assertNotIn('"id": "F2"', worker.calls[0]['prompt'])
        saved = json.loads((self.run / 'state.json').read_text())
        self.assertEqual([item['task']['id'] for item in saved['function_tasks']['accepted']], ['F1', 'F2'])
        self.assertTrue(saved['full_function_plan'])

    def test_coverage_keeps_independent_successors_moving_without_waiting_for_unrelated_work(self):
        from auto_monitor import requirement_coverage
        from auto_monitor.function_tasks import validate
        from tests.test_function_dispatch import verification_task

        head = {**verification_task('FIRST'), 'delivery_scope': 'function'}
        blocked = {**verification_task('BLOCKED'), 'delivery_scope': 'function'}
        dependent = {**verification_task('DEPENDENT', depends=['BLOCKED']), 'delivery_scope': 'function'}
        independent = {**verification_task('SECOND', depends=['FIRST']), 'delivery_scope': 'function'}
        final = verification_task('FINAL', depends=['DEPENDENT', 'SECOND'])
        head, blocked, dependent, independent, final = map(validate, (head, blocked, dependent, independent, final))
        planned = {'next_task': head, 'function_plan': [head, blocked, dependent, independent, final]}
        reviewed = {'status': 'revise', 'affected_tasks': [{'task_ids': ['BLOCKED']}],
                    'independent_task_ids': ['FIRST', 'DEPENDENT', 'SECOND', 'FINAL']}
        approvals = requirement_coverage.independent_tasks(reviewed, planned, [])
        self.assertEqual(list(approvals), ['FIRST', 'SECOND'])
        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []))
        monitor.modules = ModuleLedger([{'id': 'main', 'title': 'Main', 'acceptance': ['Verify the result.']}])
        monitor.function_plan = {'tasks': planned['function_plan']}
        ledger = FunctionTasks({'accepted': [{'task': head, 'round': 1, 'tree': 'a' * 64, 'evidence': []}],
                                'current': None})
        limited = {'approved_tasks': approvals, 'tree': 'a' * 64}
        with (patch.object(monitor, '_validate_function_plan'),
              patch.object(monitor, '_validate_complete_function_plan') as validate):
            monitor._select_independent_successor(ledger, limited, 'b' * 64)
            self.assertIsNone(ledger.current)
            monitor._select_independent_successor(ledger, limited, 'a' * 64)
            self.assertEqual(ledger.current['id'], 'SECOND')
            self.assertEqual([item['id'] for item in validate.call_args.args[0]],
                             ['SECOND', 'BLOCKED', 'DEPENDENT', 'FINAL'])

    def test_saved_single_dispatch_receipt_uses_the_current_queue_fields(self):
        from auto_monitor import requirement_coverage

        record = {'status': 'revise', 'summary': '采集下一项所需的回执', 'tree': 'a' * 64,
                  'findings': [{'source_id': 'original', 'quote': '保留结果', 'gap': '缺少结果回执'}],
                  'affected_tasks': [{'task_ids': ['FINAL'], 'evidence_needed': '结果回执', 'owner': 'Watcher'}],
                  'independent_next_task': 'READY'}
        restored = requirement_coverage.parse_receipt(record, {'original': '验证并保留结果'})
        self.assertEqual(restored['independent_task_ids'], ['READY'])
        self.assertEqual(restored['affected_tasks'], record['affected_tasks'])
        self.assertNotIn('independent_next_task', restored)
        self.assertNotIn('tree', restored)
        self.assertEqual(record['independent_next_task'], 'READY')

    def test_replanning_restores_registered_follow_ups_from_the_approved_queue(self):
        from auto_monitor.function_tasks import validate
        from auto_monitor.requirement_context import resolve_next_task
        from tests.test_function_dispatch import verification_task

        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []))
        baseline = validate({**task('BASE', 'a.py'), 'test_files': ['test_a.py']})
        accepted = validate({**task('ACCEPTED', 'b.py'), 'test_files': ['test_b.py']})
        monitor.function_tasks = FunctionTasks({'current': None, 'accepted': [
            {'task': accepted, 'round': 1, 'tree': 'a' * 64, 'evidence': []}]})
        supplement = validate({**verification_task('SUPPLEMENT', depends=['BASE', 'ACCEPTED']),
            'delivery_scope': 'function', 'check_ids': ['regression:1'], 'publication_check_ids': ['regression:1']})
        omitted = validate({**verification_task('OMITTED', depends=['BASE']), 'delivery_scope': 'function'})
        dependent = validate({**verification_task('DEPENDENT', depends=['SUPPLEMENT']), 'delivery_scope': 'function'})
        ready = validate({**verification_task('READY'), 'delivery_scope': 'function'})
        final = validate(verification_task('FINAL', depends=['DEPENDENT', 'READY', 'OMITTED', 'SUPPLEMENT']))
        saved = [ready, baseline, supplement, omitted, dependent, final]
        monitor.function_plan = {'version': 1, 'cycle': 1, 'tasks': copy.deepcopy(saved)}
        monitor._plan_changes = [{'cycle': 1, 'status': 'applied',
            'proposal': {'assignment': item}} for item in (supplement, omitted)]

        rewritten = {**supplement, 'publication_source_task': 'ACCEPTED', 'verification': ['Rewritten assertion.']}
        response = {'status': 'ready', 'next_task_id': 'READY', 'function_plan': [
            {'id': 'READY'}, rewritten, {**dependent, 'depends_on': []}, {**final, 'depends_on': ['DEPENDENT', 'READY']}]}
        with self.assertRaisesRegex(ValueError, '批准台账'):
            resolve_next_task(response)
        normalized = resolve_next_task(response, monitor.function_plan)
        proposed = normalized['function_plan']
        with patch.object(monitor, '_unplanned_directions', return_value=True):
            head, merged = monitor._merge_planned_follow_ups(normalized['next_task'], proposed, 1)
        self.assertEqual(head, ready)
        self.assertEqual(merged, saved)
        self.assertEqual(monitor.function_plan['tasks'], saved)
        self.assertEqual(proposed[1], rewritten)

    def test_replanning_restores_unchanged_tail_after_replaying_accepted_and_duplicate_rows(self):
        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []))
        accepted, middle = tasks()
        middle = {**middle, 'delivery_scope': 'function'}
        final = {**task('FINAL', 'b.py', depends=['F2'], scope='requirement'), 'kind': 'verification'}
        monitor.function_tasks = FunctionTasks({'current': None, 'accepted': [
            {'task': accepted, 'round': 1, 'tree': 'a' * 64, 'evidence': []}]})
        monitor.function_plan = {'version': 1, 'cycle': 1, 'tasks': [accepted, middle, final]}
        monitor.modules = ModuleLedger([{'id': 'main', 'title': 'Main', 'acceptance': ['Verify the result.']}])
        brief = {**BRIEF, 'cycle': 1}
        proposed = [middle, accepted, middle]
        with patch.object(monitor, '_validate_function_plan'), patch.object(monitor, '_validate_new_assignment_tests'):
            _, staged, complete = monitor._stage_requirement_plan(
                middle, [], proposed, brief, tree='a' * 64, next_function=True)
        self.assertEqual(staged.current['id'], 'F2')
        self.assertEqual([row['id'] for row in complete['tasks']], ['F2', 'FINAL'])
        self.assertEqual([row['task']['id'] for row in staged.accepted], ['F1'])
        changed = {**middle, 'objective': 'A different check'}
        self.assertEqual(function_plan.carry_forward([changed, accepted], changed, monitor.function_plan,
                                                      monitor.function_tasks), [changed, accepted])

    def test_coverage_dispatches_approved_work_when_the_first_plan_item_is_blocked(self):
        from auto_monitor import requirement_coverage
        from tests.test_function_dispatch import verification_task

        blocked = {**verification_task('BLOCKED', 'a.py'), 'delivery_scope': 'function'}
        ready = {**verification_task('READY', 'b.py'), 'delivery_scope': 'function'}
        final = verification_task('FINAL', 'a.py', depends=['BLOCKED', 'READY'])
        proposal = plan(blocked)
        body = json.loads(proposal['text'])
        body['next_task_id'] = body.pop('next_task')['id']
        body['function_plan'] = [blocked, ready, final]
        proposal['text'] = json.dumps(body)
        coverage = {'status': 'revise', 'summary': '首项缺少检查证据',
                    'findings': [{'source_id': 'original', 'quote': 'Implement both functions.', 'gap': '首项待补验'}],
                    'affected_tasks': [{'task_ids': ['BLOCKED'], 'owner': 'Reviewer', 'evidence_needed': '实际输出'}],
                    'independent_task_ids': ['READY']}
        worker = FunctionWorker('worker', [result('READY', 'done', file='b.py')])
        reviewer = ScriptedProvider('reviewer', [proposal, {'text': json.dumps(coverage), 'verdict': {}},
                                                 result('READY', 'accepted', file='b.py')])
        monitor = self.monitor(worker, reviewer)
        emit = monitor._event

        def stop_after_acceptance(name, **fields):
            emit(name, **fields)
            if name == 'function_accepted':
                monitor.request_stop()

        with (patch.object(requirement_coverage, 'requires_review', return_value=True),
              patch.object(monitor, '_event', side_effect=stop_after_acceptance)):
            report = monitor.run()
        self.assertEqual(report.status, 'stopped', report.summary)
        self.assertEqual([item['task']['id'] for item in monitor.function_tasks.accepted], ['READY'])
        self.assertEqual([item['id'] for item in function_plan.waiting(monitor.function_plan, monitor.function_tasks)],
                         ['BLOCKED', 'FINAL'])

    def test_coverage_revision_can_reference_unchanged_tasks_from_its_own_draft(self):
        from auto_monitor import requirement_coverage

        first, final = tasks()
        proposal = complete_plan(first, final)
        body = json.loads(proposal['text'])
        body['next_task_id'] = body.pop('next_task')['id']
        body['function_plan'] = [
            {**first, 'verification': ['Verify parse_input returns 42.']},
            {'id': final['id']},
        ]
        coverage = {'status': 'revise', 'summary': '首项验收描述需要明确结果',
                    'findings': [{'source_id': 'original', 'quote': 'Implement both functions.',
                                  'gap': '首项应明确预期返回结果'}],
                    'affected_tasks': [{'task_ids': ['F1'], 'owner': 'Reviewer', 'evidence_needed': '预期返回值'}],
                    'independent_task_ids': []}
        approved = {'status': 'pass', 'summary': '验收描述已补齐', 'findings': [], 'affected_tasks': [],
                    'independent_task_ids': []}
        reviewer = ScriptedProvider('reviewer', [proposal, {'text': json.dumps(coverage), 'verdict': {}},
            {'text': json.dumps(body), 'verdict': {}}, {'text': json.dumps(approved), 'verdict': {}},
            result('F1', 'accepted', file='a.py'), result('F2', 'accepted', file='b.py', status='done')])
        monitor = self.monitor(self.worker(), reviewer)
        invoke = monitor._invoke_planning_reviewer
        reference_variants = []

        def capture_references(*args, **kwargs):
            schema = json.loads(monitor.schema_path.read_text())
            if plan_schema := schema['properties'].get('function_plan'):
                variants = plan_schema['items']['anyOf']
                reference_variants.append([row['properties']['id']['enum'] for row in variants
                                           if row['required'] == ['id']])
            return invoke(*args, **kwargs)

        with (patch.object(requirement_coverage, 'requires_review', return_value=True),
              patch.object(monitor, '_invoke_planning_reviewer', side_effect=capture_references)):
            report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(reference_variants, [[], [['F1', 'F2']]])
        state = json.loads((self.run / 'state.json').read_text())
        accepted = [entry['task'] for entry in state['function_tasks']['accepted']]
        self.assertEqual([row['id'] for row in accepted], ['F1', 'F2'])
        self.assertEqual(accepted[0]['verification'], body['function_plan'][0]['verification'])

    def test_plan_validation_repair_can_reference_new_definitions_from_rejected_draft(self):
        first, final = tasks()
        proposal = complete_plan(first, final)
        repaired = json.loads(proposal['text'])
        repaired['next_task_id'] = repaired.pop('next_task')['id']
        repaired['function_plan'] = [{'id': first['id']}, {'id': final['id']}]
        reviewer = ScriptedProvider('reviewer', [proposal, {'text': json.dumps(repaired), 'verdict': {}},
            result('F1', 'accepted', file='a.py'), result('F2', 'accepted', file='b.py', status='done')])
        monitor = self.monitor(self.worker(), reviewer)
        stage = monitor._stage_requirement_plan
        attempts = []

        def reject_first(*args, **kwargs):
            attempts.append(args[0]['id'])
            if len(attempts) == 1:
                raise ValueError('Correct the pending dependency order')
            return stage(*args, **kwargs)

        with patch.object(monitor, '_stage_requirement_plan', side_effect=reject_first):
            report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(monitor.config.provider.calls), 2)
        self.assertEqual(len(reviewer.calls), 4)
        self.assertIn('Correct the pending dependency order', reviewer.calls[1]['prompt'])
        self.assertEqual([row['task']['id'] for row in monitor.function_tasks.accepted], ['F1', 'F2'])

    def test_inserting_a_test_keeps_carried_regression_checks_bound_to_the_original_file(self):
        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []))
        first, final = tasks()
        first = {**first, 'test_files': ['test_original.py'], 'check_ids': ['check:1', 'auto:1']}
        final = {**final, 'kind': 'verification', 'check_ids': ['check:1', 'regression:1']}
        introduced = {**task('METRICS', 'b.py'), 'test_files': ['test_metrics.py'],
                      'check_ids': ['check:1', 'auto:1']}
        monitor.function_tasks = FunctionTasks()
        monitor.function_plan = {'version': 1, 'cycle': 1, 'tasks': [first, final]}
        monitor.modules = ModuleLedger([{'id': 'main', 'title': 'Main', 'acceptance': ['Verify result']}])
        proposal = [introduced, first, final]
        original = copy.deepcopy(proposal)
        with patch.object(monitor, '_validate_new_assignment_tests'):
            _, _, complete = monitor._stage_requirement_plan(introduced, [], proposal,
                {**BRIEF, 'cycle': 1}, tree='a' * 64, next_function=True)
        carried = complete['tasks'][-1]
        self.assertEqual(carried['check_ids'], ['check:1', 'regression:2'])
        self.assertEqual(proposal, original)

    def test_read_only_auto_reference_binds_only_to_a_unique_pending_test_owner(self):
        from auto_monitor import plan_changes

        producer = {**task('METRICS', 'a.py'), 'test_files': ['test_metrics.py']}
        verify = {**task('VERIFY', 'a.py', depends=['METRICS', 'ACCEPTED']), 'kind': 'verification',
                  'check_ids': ['check:1', 'auto:1', 'regression:1'], 'test_files': [],
                  'publication_check_ids': ['auto:1'], 'verification': ['核对 auto:1 的实际结果']}
        rows = [producer, copy.deepcopy(verify)]
        plan_changes.bind_dependency_tests(rows, ['test_old.py'], [], is_remote=lambda task: False)
        self.assertEqual(rows[1]['check_ids'], ['check:1', 'regression:2', 'regression:1'])
        self.assertEqual(rows[1]['publication_check_ids'], ['regression:2'])
        self.assertEqual(rows[1]['verification'], ['核对 regression:2 的实际结果'])
        other = {**producer, 'id': 'OTHER', 'test_files': ['test_other.py']}
        ambiguous = [producer, other, {**verify, 'depends_on': ['METRICS', 'OTHER']}]
        plan_changes.bind_dependency_tests(ambiguous, [], [], is_remote=lambda task: False)
        self.assertIn('auto:1', ambiguous[-1]['check_ids'])
        missing = [{**verify, 'depends_on': ['ACCEPTED']}]
        plan_changes.bind_dependency_tests(missing, [], [], is_remote=lambda task: False)
        self.assertIn('auto:1', missing[0]['check_ids'])

    def test_interrupted_planning_revalidates_the_same_input_draft_before_reusing_it(self):
        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []))
        monitor.config.resume = True
        self.run.mkdir(exist_ok=True)
        (self.run/'910001-reviewer.log').write_text('saved planner transcript')
        first, final = tasks()
        body = json.loads(complete_plan(first, final)['text'])
        context = {'source': 'saved requirement analysis', 'previous_response': body,
                   'workspace_changed': False, 'checks_changed': False, 'directions_changed': False}
        with patch.object(monitor, '_stage_requirement_plan') as validate:
            turn = monitor._saved_ready_dispatch(context, {'status': 'reviewing'}, index=910001,
                                                tree='a' * 64, next_function=True)
            self.assertEqual(json.loads(turn.text), body)
            validate.assert_called_once()
        with patch.object(monitor, '_stage_requirement_plan', side_effect=ValueError('still invalid')):
            self.assertIsNone(monitor._saved_ready_dispatch(context, {'status': 'reviewing'}, index=910001,
                                                          tree='a' * 64, next_function=True))
        with patch.object(monitor, '_stage_requirement_plan') as validate:
            self.assertIsNone(monitor._saved_ready_dispatch({**context, 'directions_changed': True},
                {'status': 'reviewing'}, index=910001, tree='a' * 64, next_function=True))
            validate.assert_not_called()

    def test_complete_plan_rejects_an_accepted_implementation_reissued_under_a_new_id(self):
        from auto_monitor.function_tasks import validate

        first, final = tasks()
        first = validate({**first, 'test_files': []})
        ledger = FunctionTasks({'current': None, 'accepted': [
            {'task': first, 'round': 1, 'tree': 'a' * 64, 'evidence': []}]})
        modules = ModuleLedger([{'id': 'main', 'title': 'Main', 'acceptance': ['Verify the result.']}])
        renamed = {**first, 'id': 'REISSUED', 'depends_on': ['F1']}

        with self.assertRaisesRegex(ValueError, 'REISSUED 与已验收派单 F1'):
            function_plan.validate([renamed, final], ledger, modules.items, BRIEF)
        changed = {**renamed, 'verification': ['Verify a rejected input raises a validation error.']}
        self.assertEqual(function_plan.validate([changed, final], ledger, modules.items, BRIEF)['tasks'][0]['id'],
                         'REISSUED')

    def test_blocked_limited_dispatch_can_defer_to_another_approved_assignment(self):
        from auto_monitor import requirement_context, requirement_coverage
        from auto_monitor.function_tasks import validate
        from auto_monitor.workspace import workspace_fingerprint
        from tests.test_function_dispatch import verification_task

        self.run.mkdir()
        monitor = self.monitor(FunctionWorker('worker', []), ScriptedProvider('reviewer', []))
        monitor.modules = ModuleLedger([{'id': 'main', 'title': 'Main', 'acceptance': ['Verify the result.']}])
        blocked = validate({**verification_task('BLOCKED'), 'delivery_scope': 'function'})
        unrelated = validate({**verification_task('UNAPPROVED'), 'delivery_scope': 'function'})
        ready = validate({**verification_task('READY'), 'delivery_scope': 'function'})
        final = validate(verification_task('FINAL', depends=['BLOCKED', 'UNAPPROVED', 'READY']))
        monitor.function_tasks.assign(blocked, monitor.modules.items)
        monitor.function_plan = {'version': 1, 'cycle': 1, 'tasks': [blocked, unrelated, ready, final]}
        tree = workspace_fingerprint(self.root, ignore_dir=self.run)
        monitor.requirements_review = {'limited_dispatch': {'tree': tree,
            'checks': requirement_context.checks_digest(monitor.config.checks),
            'approved_tasks': {task['id']: requirement_coverage.digest(task) for task in (blocked, ready)}}}
        with (patch.object(monitor, '_validate_function_plan'),
              patch.object(monitor, '_validate_complete_function_plan', side_effect=lambda tasks, *args: {'tasks': tasks}),
              patch.object(monitor, '_record_assignment'), patch.object(monitor, '_write_state')):
            self.assertTrue(monitor._advance_local_assignment([], missing_inputs=True))
        self.assertEqual(monitor.function_tasks.current, ready)
        self.assertEqual([task['id'] for task in monitor.function_plan['tasks']],
                         ['READY', 'BLOCKED', 'UNAPPROVED', 'FINAL'])

    def test_missing_incomplete_or_invalid_full_plan_never_starts_worker(self):
        first, final = tasks()
        values = []
        for changes in ({'function_plan':None}, {'function_plan':[first]},
                        {'function_plan':[final, first]}, {'function_plan':[first, first, final]}):
            value = json.loads(complete_plan(first, final)['text']);value.update(changes);values.append(value)
        bad = json.loads(complete_plan(first, final)['text']);bad['function_plan'][1]['check_ids']=['invented:1'];values.append(bad)
        for index, value in enumerate(values):
            with self.subTest(index=index):
                self.run = self.root / ('invalid-' + str(index))
                worker = ScriptedProvider('worker', [])
                reviewer = ScriptedProvider('reviewer', [{'verdict':{},'text':json.dumps(value)} for _ in range(2)])
                report = self.monitor(worker, reviewer).run()
                self.assertEqual(report.status, 'action_required', report.summary)
                self.assertEqual(worker.calls, [])

    def test_resume_keeps_current_assignment_and_pending_plan_without_replanning(self):
        first, final = tasks()
        worker = self.worker()
        reviewer = ScriptedProvider('reviewer', [complete_plan(first, final), result('F1', 'accepted', file='a.py')])
        monitor = self.monitor(worker, reviewer)
        monitor.log = lambda message: monitor.request_stop() if 'worker status=' in message else None
        self.assertEqual(monitor.run().status, 'stopped')
        saved = json.loads((self.run / 'state.json').read_text())
        self.assertEqual(saved['function_tasks']['current']['id'], 'F1')
        self.assertEqual(len(saved['function_plan']['tasks']), 2)
        worker = FunctionWorker('worker', [{**result('F2','done',file='b.py',status='done'),'touch':'b.py'}])
        reviewer = ScriptedProvider('reviewer', [result('F1','accepted',file='a.py'),
            result('F2','accepted',file='b.py',status='done')])
        resumed = self.monitor(worker, reviewer, resume=True)
        resumed.config.full_function_plan = False
        report = resumed.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertTrue(resumed.config.full_function_plan)
        self.assertEqual(len(worker.calls),1)
        self.assertNotIn('COMPLETE ordered list', reviewer.calls[0]['prompt'])

    def test_resume_repairs_an_unstarted_assignment_that_claims_an_existing_test(self):
        first, final = tasks()
        occupied = 'test_browser.cjs'
        first['test_files'] = [occupied]
        first['check_ids'].append('auto:1')
        first['verification'] = ['auto:1 checks that the card retains its width after reload at a narrow browser viewport']
        initial = ScriptedProvider('reviewer', [complete_plan(first, final)])
        monitor = self.monitor(ScriptedProvider('worker', []), initial)
        record_assignment = monitor._record_assignment

        def stop_after_assignment(assignment):
            record_assignment(assignment)
            monitor.request_stop()

        with patch.object(monitor, '_record_assignment', side_effect=stop_after_assignment):
            self.assertEqual(monitor.run().status, 'stopped')
        self.assertFalse((self.run / 'function-baseline.json.gz').exists())
        (self.root / occupied).write_text('// existing test asset\n')

        repaired = {**first, 'test_files': [], 'check_ids': ['check:1'],
                    'verification': ['check:1 checks that the card retains its width after reload at a narrow browser viewport']}
        wrong_scope = {**repaired, 'outputs': 'Unexpected expansion'}
        reviewer = ScriptedProvider('reviewer', [complete_plan(wrong_scope, final), complete_plan(repaired, final),
            result('F1', 'accepted', file='a.py'), result('F2', 'accepted', file='b.py', status='done')])
        worker = self.worker()
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual((self.root / occupied).read_text(), '// existing test asset\n')
        self.assertIn('Correct test_files, review_test and check_ids in the current assignment', reviewer.calls[0]['prompt'])
        self.assertIn('Verify the user-visible operation', reviewer.calls[0]['prompt'])
        self.assertIn('Test path repair changed protected assignment fields: outputs', reviewer.calls[1]['prompt'])
        self.assertEqual(len(worker.calls), 2)

    def test_plan_validation_rejects_dependency_cycles_and_missing_criteria(self):
        first, final = tasks()
        modules = {item['id']:item for item in _verdict('continue')['modules']}
        ledger = FunctionTasks()
        bad = copy.deepcopy(first);bad['depends_on']=['F2']
        with self.assertRaisesRegex(ValueError, 'dependencies'):
            function_plan.validate([bad, final], ledger, modules, BRIEF)
        bad = copy.deepcopy(final);bad['criterion_ids']=['main:1']
        with self.assertRaisesRegex(ValueError, 'unplanned'):
            function_plan.validate([first,bad],ledger,modules,BRIEF)

    def test_layout_behaviors_share_a_target_but_have_distinct_assertions_and_followup_verification(self):
        impact = ModuleLedger([
            {'id': 'main', 'title': 'Layout', 'acceptance': ['Retain the visible layout'],
             'files': ['v3/assets/canvas.js', 'v3/assets/styles.css']},
        ])
        source = 'v3/assets/canvas.js'
        switch = {**task('switch', source), 'symbol': 'renderCanvasStage',
                  'edit_files': ['v3/assets/styles.css'],
                  'verification': ['Given a 1000px viewport | When switching to custom and reloading | '
                                   'Then card rectangles match the preset']}
        resize = {**switch, 'id': 'resize',
                  'verification': ['Given a 1000px viewport | When dragging a resize handle | '
                                   'Then card width changes while the pointer is down']}
        verify = {**switch, 'id': 'verify-layouts', 'kind': 'verification', 'edit_files': [],
                  'delivery_scope': 'module', 'verification': ['Check saved and visible card rectangles match']}
        final = {**verify, 'id': 'verify-delivery', 'delivery_scope': 'requirement',
                 'criterion_ids': ['main:1', 'req:1:1', 'req:1:2']}

        def validate(backlog, **kwargs):
            return function_plan.validate(backlog, FunctionTasks(), impact.items, BRIEF, impact=impact, **kwargs)

        self.assertEqual(validate([switch, resize, verify, final])['tasks'], [switch, resize, verify, final])
        duplicate = {**resize, 'verification': [switch['verification'][0].upper() + '.']}
        with self.assertRaisesRegex(ValueError, r'resize\.verification duplicates switch'):
            validate([{**switch, 'verification': [*switch['verification'], 'Card IDs stay unchanged']},
                      duplicate, verify, final])
        self.assertTrue(validate([switch, {**resize, 'verification': [
            *switch['verification'], *resize['verification'],
        ]}, verify, final]))
        with self.assertRaisesRegex(ValueError, r'verify-layouts\.delivery_scope: resize affects module main'):
            validate([switch, verify, resize, final])
        self.assertTrue(validate([switch, verify, resize, {**verify, 'id': 'reverify-layouts'}, final]))
        for assertion in ('全部测试通过', 'Given page | When resizing | Then works correctly'):
            under_specified = {**resize, 'verification': [assertion]}
            with self.assertRaisesRegex(ValueError, r'resize\.verification'):
                validate([switch, under_specified, verify, final])
            self.assertTrue(validate([under_specified, switch, verify, final], preserved_id='resize'))

    def test_new_test_file_has_one_owner_across_accepted_and_planned_assignments(self):
        first, final = tasks()
        modules = {item['id']: item for item in _verdict('continue')['modules']}
        path = 'tests/test_behavior.py'
        first['test_files'] = final['test_files'] = [path]
        with self.assertRaisesRegex(ValueError, r'F2\.test_files: .* already belongs to F1'):
            function_plan.validate([first, final], FunctionTasks(), modules, BRIEF)

        final['criterion_ids'].append('req:1:1')
        ledger = FunctionTasks({'current': None, 'accepted': [
            {'task': first, 'round': 1, 'tree': 'a' * 64, 'evidence': []},
        ]})
        with self.assertRaisesRegex(ValueError, r'F2\.test_files: .* already belongs to F1'):
            function_plan.validate([final], ledger, modules, BRIEF)
        final['test_files'] = ['tests/test_other_behavior.py']
        self.assertEqual(function_plan.validate([final], ledger, modules, BRIEF)['tasks'], [final])

    def test_existing_incremental_task_gains_full_plan_without_replacing_its_current_assignment(self):
        first, final = tasks()
        worker = FunctionWorker('worker',[{**result('F1','incomplete',file='a.py'),'touch':'a.py'}])
        reviewer = ScriptedProvider('reviewer',[plan(first)])
        monitor = self.monitor(worker,reviewer);monitor.config.full_function_plan=False
        monitor.log=lambda message:monitor.request_stop() if 'worker status=' in message else None
        self.assertEqual(monitor.run().status,'stopped')
        saved=json.loads((self.run/'state.json').read_text())
        self.assertIsNone(saved['function_plan']);self.assertEqual(saved['function_tasks']['current']['id'],'F1')
        planned=complete_plan(first,final);value=json.loads(planned['text']);value['modules']=[];planned['text']=json.dumps(value)
        worker=self.worker();reviewer=ScriptedProvider('reviewer',[planned,result('F1','accepted',file='a.py'),
            result('F2','accepted',file='b.py',status='done')])
        report=self.monitor(worker,reviewer,resume=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertIn('COMPLETE ordered list',reviewer.calls[0]['prompt'])
        self.assertNotIn('Use this exact next_task or null',reviewer.calls[0]['prompt'])
        self.assertIn('"id": "F1"',worker.calls[0]['prompt'])

    def test_reviewer_cannot_jump_to_an_unplanned_assignment_without_replanning(self):
        first, final = tasks();extra=task('F3','c.py',depends=['F1'])
        (self.root/'c.py').write_text('def parse_input():\n    return 0\n')
        worker=FunctionWorker('worker',[{**result('F1','done',file='a.py'),'touch':'a.py'},
            {**result('F2','done',file='b.py',status='done'),'touch':'b.py'}])
        reviewer=ScriptedProvider('reviewer',[complete_plan(first,final),result('F1','accepted',file='a.py',next_task=extra),
            result('F2','accepted',file='b.py',status='done')])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertIn('function_next_assignment_rejected', (self.run / 'events.jsonl').read_text())
        self.assertEqual((self.root / 'c.py').read_text(), 'def parse_input():\n    return 0\n')
        saved=json.loads((self.run/'state.json').read_text())
        self.assertEqual([item['task']['id'] for item in saved['function_tasks']['accepted']],['F1','F2'])


    def test_known_cross_module_references_are_valid_without_expanding_scope(self):
        from auto_monitor.function_gate import validate_task
        first,final=tasks()
        modules={item['id']:item for item in _verdict('continue')['modules']}
        modules['recap']={'id':'recap','title':'Recap','acceptance':['Record goals'],
                          'checks':['echo separately approved check']}
        first['criterion_ids'].append('recap:1')
        final['criterion_ids']=['main:1','recap:1','req:1:1','req:1:2']
        value=function_plan.validate([first,final],FunctionTasks(),modules,BRIEF)
        self.assertEqual(value['tasks'][0]['file'],'a.py')
        self.assertEqual(value['tasks'][0]['symbol'],'parse_input')
        validate_task(first,self.root,modules,[CHECK],BRIEF)
        bad=copy.deepcopy(first);bad['check_ids']=['recap:check:1']
        with self.assertRaisesRegex(ValueError,'approved check IDs'):
            validate_task(bad,self.root,modules,[CHECK],BRIEF)
        bad=copy.deepcopy(first);bad['criterion_ids']=['recap:1']
        with self.assertRaisesRegex(ValueError,'its module criteria'):
            validate_task(bad,self.root,modules,[CHECK],BRIEF)

    def test_plan_reports_all_unknown_criteria_instead_of_stopping_at_first(self):
        first,final=tasks()
        modules={item['id']:item for item in _verdict('continue')['modules']}
        first['criterion_ids'].append('missing:1')
        final['criterion_ids'].append('main:999')
        with self.assertRaises(ValueError) as caught:
            function_plan.validate([first,final],FunctionTasks(),modules,BRIEF)
        for text in ['F1','missing:1','F2','main:999']:
            self.assertIn(text,str(caught.exception))

    def test_invalid_future_plan_is_repaired_readonly_before_worker_dispatch(self):
        first,final=tasks()
        invalid=complete_plan(first,final)
        value=json.loads(invalid['text'])
        value['function_plan'][1]['verification']=['All tests pass.']
        invalid['text']=json.dumps(value)
        reviewer=ScriptedProvider('reviewer',[invalid,complete_plan(first,final),
            result('F1','accepted',file='a.py'),result('F2','accepted',file='b.py',status='done')])
        worker=self.worker()
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertIn('F2.verification',reviewer.calls[1]['prompt'])
        self.assertIn('plan validation errors',reviewer.calls[1]['prompt'])
        self.assertTrue(all(call['read_only'] for call in reviewer.calls))
        self.assertEqual(len(worker.calls),2)

    def test_preflight_does_not_leak_partial_modules_or_dispatch_when_plan_is_invalid(self):
        first,final=tasks()
        value=json.loads(complete_plan(first,final)['text'])
        value['function_plan'][1]['check_ids']=['check:999']
        reviewer=ScriptedProvider('reviewer',[{'verdict':{},'text':json.dumps(value)} for _ in range(2)])
        worker=ScriptedProvider('worker',[])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'action_required',report.summary)
        self.assertEqual(worker.calls,[])
        saved=json.loads((self.run/'state.json').read_text())
        self.assertIsNone(saved['function_tasks']['current'])
        self.assertIsNone(saved['function_plan'])
        self.assertEqual(saved['modules'],[])


if __name__ == '__main__':
    unittest.main()
