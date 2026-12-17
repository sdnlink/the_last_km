import json
import os
import shlex
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.guardian import Guardian
from auto_monitor.processes import recover_process
from auto_monitor.providers import resolve_provider
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.workspace import file_lock
from tests.support import _verdict, write_planning_reviewer


def finish_then_crash(config, sender):
    Supervisor(config).run()
    os._exit(9)


def crash_before_checkpoint_once(config, sender):
    from auto_monitor.guardian import _monitor

    requirement = config.run_dir / 'requirement.md'
    if not requirement.exists():
        requirement.write_text(config.requirement + '\n', encoding='utf-8')
        os._exit(9)
    _monitor(config, sender)


class GuardianTests(unittest.TestCase):

    def _command(self, root, body):
        script = root / "agent.py"
        script.write_text("import json, os, signal, time\nfrom pathlib import Path\n" + body)
        return resolve_provider("command", command=shlex.join([sys.executable, str(script)]))


    def test_cli_signal_stops_guardian_and_monitor_without_restart(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            worker = self._command(root, "Path('.auto-monitor/agent.pid').write_text(str(os.getpid()))\ntime.sleep(30)\n")
            write_planning_reviewer(root/'bin/codex')
            (root/'.auto-monitor').mkdir(exist_ok=True)
            environment = {**os.environ, 'PATH': str(root/'bin')+os.pathsep+os.environ.get('PATH','')}
            process = subprocess.Popen([
                sys.executable, "-m", "auto_monitor", "run", "task", "--cwd", str(root),
                "--provider", "command", "--exec", worker.start_template, "--reviewer", "codex",
                "--task-type", "documentation", "--run-dir", str(root / "run"), "--guard", "--guard-delay", "0",
            ], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=environment)
            try:
                deadline = time.monotonic() + 5
                while time.monotonic() < deadline and not (root / ".auto-monitor/agent.pid").exists():
                    if process.poll() is not None:
                        self.fail(str(process.communicate()))
                    time.sleep(0.02)
                self.assertTrue((root / ".auto-monitor/agent.pid").exists())
                process.terminate()
                stdout, stderr = process.communicate(timeout=10)
                self.assertEqual(process.returncode, 1, stdout + stderr)
                guard = json.loads((root / "run/guardian.json").read_text())
                self.assertEqual(guard["restarts"], 0)
                self.assertEqual(json.loads((root / "run/report.json").read_text())["status"], "stopped")
                self.assertFalse((root / "run/process.json").exists())
            finally:
                if process.poll() is None:
                    process.kill()
                process.communicate(timeout=3)
                saved = root / "run/process.json"
                if saved.exists():
                    recover_process(json.loads(saved.read_text()), timeout_s=0.1)


if __name__ == "__main__":
    unittest.main()
