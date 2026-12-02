import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.audit import AuditLedger, MAX_OPEN
from auto_monitor.supervisor import Supervisor
from tests.test_audit_issues import resolution, reviewed
from tests.test_modules import PLAN, outcome
from tests.support import ScriptedProvider, _verdict


class CollaborationEdgeTests(unittest.TestCase):


    def test_numbered_followup_keeps_original_scope_and_description(self):
        ledger = AuditLedger()
        ledger.record(["original missing rejection case"], 1, ["A"])
        ledger.record(["AUD-1: rejection assertion still fails"], 2)
        ledger.record(["AUD-1：拒绝用例仍然失败"], 3)
        self.assertEqual(len(ledger.pending()), 1)
        self.assertEqual(ledger.pending()[0]["summary"], "original missing rejection case")
        self.assertEqual(ledger.pending()[0]["module_ids"], ["A"])
        self.assertEqual(ledger.pending()[0]["last_seen_round"], 3)

    def test_unknown_numbered_followup_is_rejected_without_assigning_another_id(self):
        ledger = AuditLedger()
        ledger.record(["original issue"], 1)
        before = ledger.export()
        with self.assertRaisesRegex(ValueError, "Unknown audit issue"):
            ledger.record(["AUD-999: still broken"], 2)
        self.assertEqual(ledger.export(), before)


    def test_failed_batch_preserves_new_findings_and_does_not_partially_close_old_issues(self):
        ledger = AuditLedger()
        ledger.record(["one", "two"], 1)
        with self.assertRaisesRegex(ValueError, "Unknown audit issue"):
            ledger.update(["new issue"], [resolution(), resolution("AUD-999")], 2, "a" * 64, [], lambda _: [])
        self.assertEqual([item["id"] for item in ledger.pending()], ["AUD-1", "AUD-2", "AUD-3"])
        self.assertEqual(AuditLedger.restore(ledger.export()).export(), ledger.export())


if __name__ == "__main__":
    unittest.main()
