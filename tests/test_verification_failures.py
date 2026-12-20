import json
import tempfile
import unittest
from pathlib import Path

from auto_monitor.guardian import Guardian
from auto_monitor.supervisor import RunConfig
from tests.support import ScriptedProvider


class VerificationFailureTests(unittest.TestCase):
    def test_guardian_requires_matching_state_before_using_an_orphan_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            run.mkdir()
            guardian = Guardian(RunConfig("task", root, ScriptedProvider("worker", []), reviewer=ScriptedProvider("reviewer", []), run_dir=run))
            report = {"status": "done", "rounds": 1, "summary": "delivered", "stop_reason": "done"}
            (run / "report.json").write_text(json.dumps(report))
            for content in (None, "{", json.dumps({"status": "running"}), json.dumps({"status": "failed"})):
                with self.subTest(content=content):
                    if content is not None:
                        (run / "state.json").write_text(content)
                    self.assertIsNone(guardian._new_report(0))
            (run / "state.json").write_text(json.dumps({"status": "done"}))
            self.assertEqual(guardian._new_report(0), report)
            self.assertIsNone(guardian._new_report((run / "report.json").stat().st_mtime_ns + 1))
            (run / "process.json").write_text("{}")
            self.assertIsNone(guardian._new_report(0))
            (run / "process.json").unlink()
            for field, value in (("rounds", -1), ("rounds", "1"), ("summary", []), ("stop_reason", None)):
                (run / "report.json").write_text(json.dumps({**report, field: value}))
                self.assertIsNone(guardian._new_report(0))
            for status in ("running", "unknown", None, []):
                (run / "state.json").write_text(json.dumps({"status": status}))
                (run / "report.json").write_text(json.dumps({**report, "status": status}))
                self.assertIsNone(guardian._new_report(0))


if __name__ == "__main__":
    unittest.main()
