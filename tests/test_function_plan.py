"""The task manifest keeps declared test paths separate from edit paths."""
import copy
import unittest

from tests.support import task


class FunctionTaskContractTests(unittest.TestCase):
    def test_declared_test_repeated_in_edit_manifest_keeps_its_separate_permissions(self):
        from auto_monitor.function_tasks import validate

        source = {**task('F1', 'a.py'), 'edit_files': ['a.py', 'tests/test_costs.py'],
                  'test_files': ['tests/test_costs.py']}
        saved = copy.deepcopy(source)
        normalized = validate(source)
        self.assertEqual(normalized['edit_files'], ['a.py'])
        self.assertEqual(normalized['test_files'], ['tests/test_costs.py'])
        self.assertEqual(source, saved)
        unowned = validate({**source, 'test_files': []})
        self.assertIn('tests/test_costs.py', unowned['edit_files'])


if __name__ == '__main__':
    unittest.main()
