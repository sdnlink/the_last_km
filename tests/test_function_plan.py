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
from tests.support import FunctionWorker, task, plan, result, CHECK
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict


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


    def test_plan_reports_all_unknown_criteria_instead_of_stopping_at_first(self):
        first,final=tasks()
        modules={item['id']:item for item in _verdict('continue')['modules']}
        first['criterion_ids'].append('missing:1')
        final['criterion_ids'].append('main:999')
        with self.assertRaises(ValueError) as caught:
            function_plan.validate([first,final],FunctionTasks(),modules,BRIEF)
        for text in ['F1','missing:1','F2','main:999']:
            self.assertIn(text,str(caught.exception))


if __name__ == '__main__':
    unittest.main()
