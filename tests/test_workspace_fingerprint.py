import tempfile
import unittest
from pathlib import Path
from auto_monitor.workspace import workspace_fingerprint


class SupervisorTests(unittest.TestCase):













    def test_fingerprint_changes_when_file_changes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / "a.txt"
            target.write_text("one", encoding="utf-8")
            before = workspace_fingerprint(root)
            target.write_text("two", encoding="utf-8")
            after = workspace_fingerprint(root)
        self.assertNotEqual(before, after)
