import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.cli import _progress_text
from auto_monitor.health import run_health
from auto_monitor.history import prune_files
from auto_monitor.providers import PreparedCommand
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor, run_command
from tests.support import ScriptedProvider, _verdict


class PersistenceAndProcessTests(unittest.TestCase):
    def test_atomic_write_failure_preserves_original_and_cleans_temporary_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / "state.json"
            target.write_text('{"original":true}')
            with patch("auto_monitor.storage.os.fsync", side_effect=OSError("disk error")):
                with self.assertRaises(OSError):
                    write_json(target, {"new": True}, durable=True)
            self.assertEqual(json.loads(target.read_text()), {"original": True})
            self.assertEqual([path.name for path in root.iterdir()], ["state.json"])

    def test_durable_write_syncs_file_and_parent_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "state.json"
            with patch("auto_monitor.storage.os.fsync", wraps=os.fsync) as sync:
                write_json(target, {"persisted": True}, durable=True)
            self.assertEqual(sync.call_count, 2)
            self.assertEqual(json.loads(target.read_text()), {"persisted": True})

    def test_successful_cli_cannot_leave_background_process_with_closed_pipes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            code = """import os,signal,time
from pathlib import Path
pid=os.fork()
if pid == 0:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    os.close(0); os.close(1); os.close(2)
    time.sleep(30)
else:
    Path('background.pid').write_text(str(pid))
"""
            result = run_command(PreparedCommand([sys.executable, "-c", code]), root, timeout_s=3)
            self.assertEqual(result.interruption, "background processes")
            self.assertNotEqual(result.exit_code, 0)
            pid = int((root / "background.pid").read_text())
            status = Path(f"/proc/{pid}/stat")
            self.assertTrue(not status.exists() or status.read_text().rpartition(") ")[2].split()[0] == "Z")


if __name__ == "__main__":
    unittest.main()
