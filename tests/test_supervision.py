import json
import shlex
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.cli import build_parser
from auto_monitor.supervisor import RunConfig, Supervisor, run_command
from auto_monitor.providers import PreparedCommand
from auto_monitor.workspace import file_lock
from tests.support import ScriptedProvider, _verdict


class SupervisionTests(unittest.TestCase):


    def test_cli_exposes_supervision_controls(self):
        args = build_parser().parse_args(["run", "task", "--reviewer", "codex", "--check", "true", "--check", "echo ok", "--check-timeout", "2m"])
        self.assertEqual(args.check, ["true", "echo ok"])
        self.assertEqual(args.check_timeout, "2m")

    def test_acceptance_output_is_not_mistaken_for_agent_input_request(self):
        with tempfile.TemporaryDirectory() as tmp:
            code = "import time; print('Would you like me to proceed?', flush=True); time.sleep(0.3); print('passed')"
            result = run_command(PreparedCommand([sys.executable, "-c", code]), Path(tmp), detect_input_requests=False, input_grace_s=0.01)
            self.assertEqual(result.exit_code, 0)
            self.assertEqual(result.interruption, "")


if __name__ == "__main__":
    unittest.main()
