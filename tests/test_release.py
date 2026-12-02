import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.cli import main
from auto_monitor.providers import resolve_provider
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import ScriptedProvider


class ReleaseTests(unittest.TestCase):


    def test_selftest_runs_without_paid_provider_and_cleans_project(self):
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(main(["selftest"]), 0)
        value = json.loads(output.getvalue())
        self.assertTrue(value["passed"])
        self.assertEqual(value["paid_model_calls"], 0)

    def test_doctor_is_offline_and_does_not_create_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            with patch("subprocess.Popen", side_effect=AssertionError("doctor must not launch agents")), contextlib.redirect_stdout(io.StringIO()) as output:
                self.assertEqual(main(["doctor", "-C", str(root)]), 0)
            self.assertTrue(json.loads(output.getvalue())["supported"])
            self.assertEqual(list(root.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
