import contextlib
import io
import json
import shlex
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.cli import main
from auto_monitor.events import record
from auto_monitor.failures import classify
from auto_monitor.isolation import ReviewIsolation
from auto_monitor.providers import PreparedCommand, ProviderError
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import ScriptedProvider, _verdict


class EventsErrorsIsolationTests(unittest.TestCase):
    def test_event_history_rotates_and_has_bounded_storage(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for index in range(800):
                record(root, "failure", message="x"*2000, index=index)
            files = list(root.glob("events*.jsonl"))
            self.assertEqual(len(files), 2)
            self.assertLess(sum(path.stat().st_size for path in files), 530000)
            entries = [json.loads(line) for path in files for line in path.read_text().splitlines()]
            self.assertTrue(all(len(entry["message"]) <= 1000 for entry in entries))

    def test_error_categories(self):
        for text, expected in [("HTTP 401 unauthorized", ("authentication", "stop")), ("429 rate limit", ("rate_limit", "backoff")),
                               ("session not found", ("session", "fresh_session")), ("connection reset", ("network", "retry")),
                               ("test assertion failed", ("execution", "retry"))]:
            self.assertEqual(classify(text), expected)


    def test_strict_wrapper_enforces_mounts_and_rejects_daemon(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "run"
            run.mkdir()
            with patch("auto_monitor.isolation.shutil.which", return_value="/usr/bin/bwrap"):
                isolation = ReviewIsolation(root, run)
            command = isolation.wrap(PreparedCommand(["codex", "exec"], stdin_text="prompt"), "codex")
            self.assertIn("--unshare-pid", command.argv)
            self.assertIn("--ro-bind", command.argv)
            self.assertEqual(command.argv[-2:], ["codex", "exec"])
            self.assertEqual(command.stdin_text, "prompt")
            with self.assertRaises(ProviderError):
                isolation.wrap(PreparedCommand(["paseo", "run"]), "paseo")


if __name__ == "__main__":
    unittest.main()
