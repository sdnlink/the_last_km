"""Accepted work is excluded by the production planning context."""
import unittest

from tests import test_protocol_pipeline as protocol_tests
from tests.test_protocol_pipeline import ProtocolProvider


class ApprovedHistoryPlanTests(unittest.TestCase):
    setUp = protocol_tests.ProtocolPipelineTests.setUp
    monitor = protocol_tests.ProtocolPipelineTests.monitor
    planned = protocol_tests.ProtocolPipelineTests.planned
    def test_accepted_work_is_absent_from_pending_and_duplicate_context(self):
        from auto_monitor.protocol_pipeline import _context, _input_revision
        accepted_task = {**self.final, 'id': 'DONE', 'objective': 'same work',
                         'edit_files': ['shared.py'], 'verification': ['same check']}
        pending = {**accepted_task, 'id': 'NEXT'}
        monitor = self.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []))
        monitor.function_tasks.accepted = [{'task': accepted_task}]
        revision = _input_revision(monitor)
        state = {'input_revision': revision,
                 'plan_draft': {'input_revision': revision, 'plan': [pending]}}
        context = _context(monitor, state, 'plan')
        self.assertEqual(context['accepted'][0]['task']['id'], 'DONE')
        self.assertEqual([row['id'] for row in context['plan_draft']['plan']], ['NEXT'])
        self.assertFalse(any('DONE' in row['task_ids'] for row in context['duplicate_candidates']))
        self.assertFalse(any('NEXT' in row['task_ids'] for row in context['duplicate_candidates']))


if __name__ == '__main__':
    unittest.main()
