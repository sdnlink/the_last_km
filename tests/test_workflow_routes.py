import unittest

from auto_monitor import workflow_routes


class WorkflowRoutesTests(unittest.TestCase):
    def test_compatibility_stages_follow_the_shared_role_and_target(self):
        for stage, role, action, target in [
            ('execute', 'Worker', 'submit', 'checking'),
            ('checking', 'Tool', 'pass', 'review'),
            ('review', 'Reviewer', 'accept', 'publish'),
            ('merge_execute', 'Worker', 'submit', 'merge_checking'),
            ('merge_checking', 'Tool', 'pass', 'merge_review'),
            ('merge_review', 'Reviewer', 'accept', 'merge_publish'),
            ('recover', 'Referee', 'retry_reviewer', 'merge_review'),
            ('wait', 'Human', 'resume-wait', 'checking'),
            ('wait', 'Watchdog', 'ready', 'merge_checking'),
        ]:
            with self.subTest(stage=stage, action=action):
                self.assertEqual(workflow_routes.transition(stage, role, action, target), target)

    def test_undeclared_handoffs_cannot_skip_roles_or_checks(self):
        for stage, role, action, target in [
            ('execute', 'Reviewer', 'submit', 'checking'),
            ('checking', 'Worker', 'pass', 'review'),
            ('review', 'Reviewer', 'accept', 'checking'),
            ('wait', 'Watchdog', 'ready', 'done'),
            ('wait', 'Human', 'approve-plan', 'execute'),
        ]:
            with self.subTest(stage=stage, action=action):
                with self.assertRaisesRegex(ValueError, '未登记交接'):
                    workflow_routes.transition(stage, role, action, target)
