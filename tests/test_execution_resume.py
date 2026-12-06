import shutil
from unittest.mock import patch
import contextlib
import io
import json
import shlex
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

from auto_monitor.cli import main
from auto_monitor.supervisor import RunConfig, Supervisor, _EXECUTION_DEFAULTS
from auto_monitor.providers import resolve_provider
from tests.support import ScriptedProvider, _verdict


class ExecutionResumeTests(unittest.TestCase):
    def test_pause_during_retry_wait_does_not_wait_for_backoff_deadline(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / 'run'
            run.mkdir()
            (run / 'control.json').write_text(json.dumps({'action': 'pause'}))
            monitor = Supervisor(RunConfig('task', root, ScriptedProvider('worker', []),
                                           reviewer=ScriptedProvider("reviewer", []), run_dir=run, retry_delay_s=30), log=lambda _: None)
            paused = threading.Event()
            beat = monitor._beat

            def observe(note):
                beat(note)
                if note == 'paused at a turn boundary':
                    paused.set()

            monitor._beat = observe
            thread = threading.Thread(target=monitor._retry_pause, args=(1, 'unfinished turn'))
            thread.start()
            try:
                self.assertTrue(paused.wait(2), 'Pause must be handled before the 30-second retry deadline')
            finally:
                monitor.request_stop()
                thread.join(timeout=3)
            self.assertFalse(thread.is_alive())

    def checkpoint(self, root, **settings):
        monitor = Supervisor(RunConfig("task", root, ScriptedProvider("worker", []),
                                       reviewer=ScriptedProvider("reviewer", []), run_dir=root / "run", **settings), log=lambda _: None)
        monitor.request_stop()
        self.assertEqual(monitor.run().status, "stopped")
        return root / "run"


    def test_cli_resume_distinguishes_omission_from_explicit_default(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            base = ["run", "task", "-C", str(root), "--provider", "command", "--exec", "echo unused",
                    "--reviewer", "codex", "--run-dir", str(run)]
            # A stop request lets us exercise the real CLI without launching an agent.
            run.mkdir()
            (run / "control.json").write_text(json.dumps({"action": "stop"}))
            original_which=shutil.which
            with contextlib.redirect_stdout(io.StringIO()), patch('auto_monitor.preflight.shutil.which',side_effect=lambda name: sys.executable if str(name).endswith('codex') else original_which(name)):
                self.assertEqual(main(base + ["--idle-timeout", "0", "--check-timeout", "1h", "--max-output-bytes", "1024"]), 1)
                self.assertEqual(main(base + ["--resume"]), 1)
            settings = json.loads((run / "state.json").read_text())["execution_settings"]
            self.assertEqual(settings["idle_timeout_s"], 0)
            self.assertEqual(settings["check_timeout_s"], 3600)
            self.assertEqual(settings["max_output_bytes"], 1024)
            with contextlib.redirect_stdout(io.StringIO()), patch('auto_monitor.preflight.shutil.which',side_effect=lambda name: sys.executable if str(name).endswith('codex') else original_which(name)):
                self.assertEqual(main(base + ["--resume", "--idle-timeout", "15m", "--max-output-bytes", "8388608"]), 1)
            settings = json.loads((run / "state.json").read_text())["execution_settings"]
            self.assertEqual(settings["idle_timeout_s"], 900)
            self.assertEqual(settings["max_output_bytes"], 8388608)
            self.assertEqual(settings["check_timeout_s"], 3600)


if __name__ == "__main__":
    unittest.main()
