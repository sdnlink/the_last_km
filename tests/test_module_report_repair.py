"""Immutable-plan failures must repair the report against the same candidate."""
import copy
import unittest

from auto_monitor.modules import ModuleLedger


class ModuleReportRepairTests(unittest.TestCase):
    def test_field_diagnostics_are_specific_and_proposal_remains_atomic(self):
        ledger = ModuleLedger([{'id': 'A', 'title': 'A', 'acceptance': ['one', 'two']}])
        before = copy.deepcopy(ledger.export())
        with self.assertRaisesRegex(ValueError, r'acceptance\[1\].*saved="two".*proposed="changed"'):
            ledger.merge([{'id': 'C', 'title': 'C', 'acceptance': ['new']},
                          {'id': 'A', 'title': 'A', 'acceptance': ['one', 'changed']}])
        self.assertEqual(ledger.export(), before)


if __name__ == '__main__':
    unittest.main()
