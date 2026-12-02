"""Immutable-plan failures must repair the report against the same candidate."""
import copy
import json
import tempfile
import unittest
from pathlib import Path

from auto_monitor.modules import ModuleLedger
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict


class ModuleReportRepairTests(unittest.TestCase):
    def run_case(self, root, conclusions, **options):
        plan = [{'id': 'A', 'title': 'A', 'acceptance': ['Preserve failure behavior']}]
        completed = {**_verdict('done', evidence=['app.py']), 'module_ids': ['A'], 'modules': []}
        worker = ScriptedProvider('worker', [{'verdict': completed, 'touch': 'app.py'}])
        reviewer = ScriptedProvider('reviewer', [
            {'verdict': {}, 'text': json.dumps(BRIEF)},
            *[{'verdict': {**completed, 'modules': proposal}} for proposal in conclusions],
        ])
        monitor = Supervisor(RunConfig('Implement A', root, worker, reviewer=reviewer,
            workflow='review-first', git_history='off', modules=plan, run_dir=root/'run',
            max_rounds=1, retry_delay_s=0, **options), log=lambda _: None)
        return monitor.run(), worker, reviewer, monitor


    def test_field_diagnostics_are_specific_and_proposal_remains_atomic(self):
        ledger = ModuleLedger([{'id': 'A', 'title': 'A', 'acceptance': ['one', 'two']}])
        before = copy.deepcopy(ledger.export())
        with self.assertRaisesRegex(ValueError, r'acceptance\[1\].*saved="two".*proposed="changed"'):
            ledger.merge([{'id': 'C', 'title': 'C', 'acceptance': ['new']},
                          {'id': 'A', 'title': 'A', 'acceptance': ['one', 'changed']}])
        self.assertEqual(ledger.export(), before)


if __name__ == '__main__':
    unittest.main()
