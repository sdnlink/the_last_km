"""Atomic app changes keep explicit permissions and recover without unchanged writers."""
import unittest

from auto_monitor import function_tasks
from tests.support import final_task

class AssignmentEditScopeTests(unittest.TestCase):
    def test_verification_or_integration_cannot_expand_scope_through_edit_files(self):
        value={**final_task(),'kind':'verification','edit_files':['routes.json']}
        with self.assertRaisesRegex(ValueError,'verified implementation'):
            function_tasks.validate(value)


if __name__=='__main__':unittest.main()
