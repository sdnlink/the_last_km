"""End-to-end planning regressions through the protocol Supervisor entry."""
import unittest

from tests import test_protocol_pipeline as protocol_tests
from tests.test_protocol_pipeline import ProtocolProvider, message
from tests.support import _verdict


class ProtocolPlanRepairTests(unittest.TestCase):
    setUp = protocol_tests.ProtocolPipelineTests.setUp
    monitor = protocol_tests.ProtocolPipelineTests.monitor
    planned = protocol_tests.ProtocolPipelineTests.planned

    def test_duplicate_hints_use_actual_write_scope_without_comparing_task_to_itself(self):
        from auto_monitor.protocol_plans import duplicate_candidates
        first={**self.final,'id':'A','edit_files':[],'test_files':[]}
        other={**first,'id':'B'}
        findings=duplicate_candidates([{'id':'A'},first,dict(first),other])
        self.assertEqual([row['task_ids'] for row in findings],[['A','B']])
        differently_cased={**other,'file':'App.py'}
        self.assertEqual(duplicate_candidates([first,differently_cased]),[])
        different_test={**other,'test_files':['tests/test_other.py']}
        self.assertEqual(duplicate_candidates([first,different_test]),[])
    def test_plan_repair_preserves_rows_and_reviewer_gets_duplicate_evidence(self):
        first = {**self.final, 'id': 'A', 'delivery_scope': 'function',
                 'objective': 'same outcome', 'edit_files': ['a.py'], 'verification': ['same assertion']}
        unaffected = {**self.final, 'id': 'B', 'delivery_scope': 'function',
                      'objective': 'other outcome', 'edit_files': ['b.py'], 'verification': ['other assertion']}
        duplicate = {**first, 'id': 'C'}
        similar = {**first, 'id': 'D', 'verification': ['different assertion']}
        worker = ProtocolProvider('worker', [message('submit') for _ in range(12)])
        observations = {}

        def inspect_plan(context):
            observations['plan_input'] = context

        observed_stages = []
        def stage(context):
            observed_stages.append((context['stage'], len(observed_stages)))

        def inspect_later_plan(context):
            observations['later_plan_input'] = context
            stage(context)

        planning_response = message('dispatch', 'A 与 C（task ID）在 objective、edit_files、verification 三项匹配；三个字段完全相同是重叠证据。建议将 C 合并至 A。D 与 A 的验收断言不同，具体差异为 different assertion，因此保持 D 独立。',
                                    plan=[first, unaffected, duplicate, similar],
                                    modules=_verdict('continue')['modules'])
        reviewer = ProtocolProvider('reviewer', [
            {**planning_response, 'inspect': lambda context: (inspect_plan(context), stage(context))},
            {**message('accept'), 'inspect': stage},  # coverage approval for the four-row proposal
            {**message('accept'), 'inspect': lambda context: (observations.setdefault('review_input', context), stage(context))},
            *[{**message('accept'), 'inspect': stage} for _ in range(3)],
            {**message('dispatch', 'C 与 A 等价，建议合并；D 的验收断言不同，保持独立。', plan=[self.final], modules=_verdict('continue')['modules']), 'inspect': lambda context: (inspect_later_plan(context),)},
            {**message('accept'), 'inspect': stage}])
        report = self.monitor(worker, reviewer, max_rounds=12).run()
        self.assertEqual(report.status, 'done', f'{report.summary}; phases={observed_stages}')

        planning_report = planning_response['verdict']
        self.assertEqual(planning_report['action'], 'dispatch')
        self.assertIn('A 与 C', planning_report['summary'])
        self.assertIn('objective、edit_files、verification', planning_report['summary'])
        self.assertIn('完全相同是重叠证据', planning_report['summary'])
        self.assertIn('将 C 合并至 A', planning_report['summary'])
        self.assertIn('D 与 A 的验收断言不同', planning_report['summary'])
        self.assertIn('different assertion', planning_report['summary'])
        self.assertIn('保持 D 独立', planning_report['summary'])

        planning_call = reviewer.calls[6]['prompt']
        context = observations['plan_input']
        duplicate_context = observations['later_plan_input']
        self.assertEqual(context['stage'], 'plan')
        self.assertIn('C', planning_call)
        self.assertIn('D', planning_call)
        findings = duplicate_context['duplicate_candidates']
        finding = next(row for row in findings if row['task_ids'] == ['A', 'C'])
        self.assertEqual(finding['matching_fields'], ['objective', 'edit_files', 'verification'])
        self.assertIn('完全相同', finding['evidence'])
        self.assertFalse(any('D' in row['task_ids'] for row in findings), findings)
        self.assertEqual([row['id'] for row in duplicate_context['plan']], ['A', 'B', 'C', 'D'])
        self.assertIn('duplicate_candidates', planning_call)
        review_context = observations['review_input']
        self.assertEqual(review_context['stage'], 'review')
        revised_plan = review_context['plan']
        self.assertEqual([row['id'] for row in revised_plan], ['A', 'B', 'C', 'D'])
        self.assertEqual(revised_plan[0], first)
        self.assertEqual(revised_plan[1], unaffected)
        self.assertEqual(revised_plan[2], duplicate)
        self.assertEqual(revised_plan[3]['id'], 'D')
        self.assertEqual(revised_plan[3]['verification'], ['different assertion'])
        self.assertEqual(review_context['plan'][0], first)
        self.assertEqual(review_context['plan'][1], unaffected)
        self.assertEqual(review_context['plan'][2], duplicate)
        self.assertEqual(review_context['plan'][3], similar)
        self.assertEqual(len(worker.calls), 5)


if __name__ == '__main__':
    unittest.main()
