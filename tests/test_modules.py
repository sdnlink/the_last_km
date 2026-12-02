import copy
import json
import tempfile
import unittest
from pathlib import Path

from auto_monitor.modules import ModuleLedger, definitions
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import ScriptedProvider, _verdict


PLAN = [
    {"id": "A", "title": "Module A", "acceptance": ["A works", "A failure path passes"]},
    {"id": "B", "title": "Module B", "acceptance": ["B works with A"]},
]


def outcome(ids, scope="module", plan=None):
    value = _verdict("done", scope=scope, evidence=["app.py"])
    value.update(module_ids=ids, modules=copy.deepcopy(plan or []))
    return value


class ModuleTests(unittest.TestCase):
    def test_definitions_are_stable_and_additions_are_atomic(self):
        ledger = ModuleLedger(PLAN)
        changed = copy.deepcopy(PLAN[0])
        changed["acceptance"] = ["weaker check"]
        with self.assertRaisesRegex(ValueError, "cannot change"):
            ledger.merge([{"id": "C", "title": "C", "acceptance": ["C works"]}, changed])
        self.assertEqual(set(ledger.items), {"A", "B"})
        ledger.merge([])
        self.assertEqual(set(ledger.items), {"A", "B"})

    def test_invalid_definitions_do_not_enter_ledger(self):
        for value in (None, {}, [{"id": "A"}], [PLAN[0], PLAN[0]], [{**PLAN[0], "acceptance": []}], [{**PLAN[0], "id": "bad id"}]):
            with self.subTest(value=value), self.assertRaises(ValueError):
                definitions(value)


    def test_module_definitions_have_total_size_limit(self):
        large = [{"id": f"m{index}", "title": "title", "acceptance": ["x" * 2000] * 30} for index in range(3)]
        with self.assertRaisesRegex(ValueError, "128 KiB"):
            ModuleLedger(large)


if __name__ == "__main__":
    unittest.main()
