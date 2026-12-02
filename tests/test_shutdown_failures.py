import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.providers import resolve_provider, TurnResult
from auto_monitor.supervisor import RecoveryError, RunConfig, Supervisor
from tests.support import ScriptedProvider, _verdict


class ShutdownFailureTests(unittest.TestCase):


    def test_live_native_process_identity_is_not_forgotten(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            monitor = Supervisor(RunConfig("task", root, ScriptedProvider("worker", []),
                                           reviewer=ScriptedProvider("reviewer", []), run_dir=root / "run"), log=lambda _: None)
            monitor.run_dir.mkdir()
            child = subprocess.Popen([sys.executable, "-c", "import time;time.sleep(30)"], start_new_session=True)
            try:
                monitor._remember_child(child)
                saved = (monitor.run_dir / "process.json").read_bytes()
                with self.assertRaises(RecoveryError):
                    monitor._forget_child()
                self.assertEqual((monitor.run_dir / "process.json").read_bytes(), saved)
            finally:
                child.kill()
                child.wait(timeout=3)
            monitor._forget_child()
            self.assertFalse((monitor.run_dir / "process.json").exists())


if __name__ == "__main__":
    unittest.main()
