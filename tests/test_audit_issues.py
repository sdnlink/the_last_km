import copy
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.audit import AuditCapacityError, AuditLedger, KEEP_CLOSED, MAX_BYTES, MAX_OPEN
from auto_monitor.health import run_health
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.test_modules import PLAN, outcome
from tests.support import ScriptedProvider, _verdict


TREE = "a" * 64


def resolution(ident="AUD-1", evidence=None):
    return {"id": ident, "summary": "Independently inspected the corrected behavior and test evidence",
            "evidence": ["app.py"] if evidence is None else evidence}


def reviewed(status="done", gaps=None, ids=()):
    return {**_verdict(status, gaps=gaps, evidence=["app.py"]),
            "issue_resolutions": [resolution(ident) for ident in ids]}


class AuditLedgerTests(unittest.TestCase):
    def test_structured_identity_survives_rewording_and_distinguishes_defects(self):
        ledger = AuditLedger()
        prefix = 'main/[main:1 | app.py#render | empty result | missing message]'
        self.assertEqual(ledger.record([prefix + ' Show the empty state'], 1, known_modules={'main'}), ['AUD-1'])
        saved = AuditLedger.restore(ledger.export())
        self.assertEqual(saved.record([prefix + ' No feedback for empty results'], 2, known_modules={'main'}), ['AUD-1'])
        self.assertEqual(saved.record([prefix.replace('missing message', 'spinner remains')], 3,
                                      known_modules={'main'}), ['AUD-2'])

    def test_check_evidence_requires_revalidation_after_candidate_changes(self):
        ledger = AuditLedger()
        ledger.record(['Missing empty state'], 1, ['main'])
        ledger.resolve([resolution(evidence=['check:001-check-01.log'])], 2, TREE, lambda evidence: [])
        self.assertEqual(ledger.invalidate('b' * 64, {'other'}, ['other.py']), ['AUD-1'])
        self.assertEqual(ledger.pending()[0]['status'], 'needs_review')

    def test_scoped_check_evidence_survives_unrelated_changes_after_resume(self):
        ledger = AuditLedger()
        ledger.record(['Missing empty state'], 1, ['main'])
        ledger.resolve([resolution(evidence=['check:001-check-01.log'])], 2, TREE, lambda evidence: [],
                       check_paths=lambda item, evidence: ['app.py', 'tests/test_empty.py'])
        restored = AuditLedger.restore(ledger.export())
        self.assertEqual(restored.invalidate('b' * 64, {'other'}, ['other.py']), [])
        self.assertFalse(restored.pending())
        self.assertEqual(restored.invalidate('c' * 64, {'other'}, ['tests/test_empty.py']), ['AUD-1'])

    def test_omission_and_dedup_preserve_stable_issue_ids(self):
        ledger = AuditLedger()
        self.assertEqual(ledger.record(["Missing test", "Missing route"], 1), ["AUD-1", "AUD-2"])
        ledger.record([" missing   TEST "], 2)
        self.assertEqual(len(ledger.pending()), 2)
        self.assertEqual(ledger.items[0]["last_seen_round"], 2)
        ledger.record([], 3)
        self.assertEqual([item["id"] for item in ledger.pending()], ["AUD-1", "AUD-2"])

    def test_unknown_duplicate_and_invalid_evidence_closures_are_atomic(self):
        for proposals in ([resolution(), resolution("AUD-99")], [resolution(), resolution()],
                          [resolution(), resolution("AUD-2", ["nonexistent"])]):
            ledger = AuditLedger()
            ledger.record(["one", "two"], 1)
            before = ledger.export()
            with self.subTest(proposals=proposals), self.assertRaises(ValueError):
                ledger.resolve(proposals, 2, TREE, lambda evidence: ["invalid"] if evidence == ["nonexistent"] else [])
            self.assertEqual(ledger.export(), before)

    def test_closure_requires_review_after_source_change_and_preserves_history(self):
        ledger = AuditLedger()
        ledger.record(["missing check"], 1, ["A"])
        ledger.resolve([resolution()], 2, TREE, lambda _: [])
        restored = AuditLedger.restore(ledger.export())
        self.assertFalse(restored.pending())
        self.assertEqual(restored.invalidate(TREE), [])
        self.assertEqual(restored.invalidate("b" * 64), ["AUD-1"])
        self.assertEqual(restored.pending()[0]["summary"], "missing check")
        self.assertEqual(restored.items[0]['status'], 'needs_review')
        self.assertEqual(restored.items[0]['resolution'], ledger.items[0]['resolution'])
        self.assertEqual(AuditLedger.restore(restored.export()).export(), restored.export())

    def test_module_scope_keeps_global_findings_and_blocks_only_relevant_modules(self):
        ledger = AuditLedger()
        ledger.record(["A issue"], 1, ["A"])
        ledger.record(["B issue"], 1, ["B"])
        ledger.record(["integration issue"], 2)
        self.assertEqual({item["id"] for item in ledger.pending({"A"})}, {"AUD-1", "AUD-3"})
        self.assertEqual(len(ledger.pending()), 3)

    def test_retention_never_drops_open_issues_and_capacity_failure_is_atomic(self):
        ledger = AuditLedger()
        ledger.record([f"open-{index}" for index in range(MAX_OPEN)], 1)
        before = ledger.export()
        with self.assertRaises(AuditCapacityError):
            ledger.record(["overflow"], 2)
        self.assertEqual(ledger.export(), before)
        for number in range(1, MAX_OPEN + 1):
            ledger.resolve([resolution(f"AUD-{number}")], 2, TREE, lambda _: [])
        self.assertEqual(len(ledger.items), KEEP_CLOSED)
        self.assertEqual(ledger.pruned_closed, MAX_OPEN - KEEP_CLOSED)
        self.assertLess(len(json.dumps(ledger.export()).encode()), MAX_BYTES)
        self.assertEqual(AuditLedger.restore(ledger.export()).export(), ledger.export())
        ledger.record(["new"], 3)
        self.assertEqual(ledger.pending()[0]["id"], f"AUD-{MAX_OPEN + 1}")

    def test_corrupt_saved_ledgers_are_refused(self):
        ledger = AuditLedger()
        ledger.record(["issue"], 1)
        valid = ledger.export()
        variants = [None, {}, {**valid, "next_id": 1}, {**valid, "pruned_closed": -1}]
        for field, value in [("status", "unknown"), ("resolution", {}), ("last_seen_round", -1),
                             ("summary", ""), ("module_ids", [42]), ("tree", TREE)]:
            variant = copy.deepcopy(valid)
            variant["items"][0][field] = value
            variants.append(variant)
        for variant in variants:
            with self.subTest(variant=variant), self.assertRaises(ValueError):
                AuditLedger.restore(variant)

    def test_closure_retention_leaves_room_to_reopen_without_exceeding_capacity(self):
        ledger = AuditLedger()
        ledger.record([f"original-{number}" for number in range(MAX_OPEN)], 1)
        ledger.resolve([resolution(f"AUD-{number}") for number in range(1, KEEP_CLOSED + 1)], 2, TREE, lambda _: [])
        ledger.record([f"new-{number}" for number in range(KEEP_CLOSED)], 3)
        self.assertEqual(len(ledger.items), MAX_OPEN)
        self.assertEqual(ledger.pruned_closed, KEEP_CLOSED)
        self.assertEqual(len(ledger.invalidate("b" * 64)), 0)
        self.assertEqual(AuditLedger.restore(ledger.export()).export(), ledger.export())
        ledger.resolve([resolution(f"AUD-{KEEP_CLOSED + 1}")], 4, "b" * 64, lambda _: [])
        self.assertEqual(len(ledger.invalidate("c" * 64)), 1)
        self.assertEqual(len(ledger.pending()), MAX_OPEN)

    def test_byte_capacity_and_oversized_finding_stop_without_partial_changes(self):
        ledger = AuditLedger()
        ledger.record(["keep original"], 1)
        before = ledger.export()
        with patch("auto_monitor.audit.MAX_BYTES", 100), self.assertRaises(AuditCapacityError):
            ledger.record(["new issue"], 2)
        self.assertEqual(ledger.export(), before)
        with self.assertRaises(AuditCapacityError):
            ledger.record(["large " * 500], 2)
        self.assertEqual(ledger.export(), before)


if __name__ == "__main__":
    unittest.main()
