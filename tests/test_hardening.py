import contextlib
import io
import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.guardian import Guardian
from auto_monitor.isolation import WorkerIsolation
from auto_monitor.paths import default_run_dir
from auto_monitor.paths import workspace_lock
from auto_monitor.providers import PreparedCommand, ProviderError, resolve_provider
from auto_monitor.redaction import redact, safe
from auto_monitor.service import main as service_main
from auto_monitor.supervisor import RunConfig, Supervisor, run_command
from tests.support import _verdict


def ignore_shutdown(config, sender):
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    (config.run_dir / "unresponsive.pid").write_text(str(os.getpid()))
    while True:
        time.sleep(1)


class HardeningTests(unittest.TestCase):
    def test_service_manifest_uses_argv_and_resumes_existing_checkpoint(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = root / "state"
            run.mkdir()
            (run / "state.json").write_text('{}')
            manifest = root / "task.json"
            manifest.write_text(json.dumps({"argv": ["run", "task", "--run-dir", str(run)]}))
            manifest.chmod(0o600)
            with patch.object(sys, "argv", ["service", str(manifest)]), patch("auto_monitor.service.os.execv") as execute:
                service_main()
                self.assertIn("--resume", execute.call_args.args[1])
                self.assertEqual(execute.call_args.args[1][:3], [sys.executable, "-m", "auto_monitor"])
            manifest.chmod(0o666)
            with patch.object(sys, "argv", ["service", str(manifest)]), self.assertRaises(ValueError):
                service_main()


    def test_private_default_state_is_outside_project(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.assertFalse(default_run_dir(root).is_relative_to(root))

    def test_real_worker_can_edit_project_but_cannot_change_state_or_protected_tests(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            project, run = base / "project", base / "private"
            project.mkdir(); run.mkdir()
            (project / "test.py").write_text("original")
            (run / "state.json").write_text(json.dumps({"protect_paths": ["test.py"]}))
            try:
                isolation = WorkerIsolation(project, run)
                isolation.verify("command")
            except ProviderError as exc:
                self.skipTest(str(exc))
            code = """from pathlib import Path
import sys
Path('work.py').write_text('ok')
for path in (Path('test.py'),Path(sys.argv[1])):
    try: path.write_text('forbidden')
    except OSError: pass
    else: raise SystemExit('write boundary failed')
"""
            command = isolation.wrap(PreparedCommand([sys.executable, "-c", code, str(run / "state.json")]), "command")
            result = run_command(command, project, timeout_s=3)
            self.assertEqual(result.exit_code, 0, result.stderr)
            self.assertEqual((project / "work.py").read_text(), "ok")
            self.assertEqual((project / "test.py").read_text(), "original")
            self.assertNotIn("forbidden", (run / "state.json").read_text())

    def test_inherited_memory_and_file_limits(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            code = "x=bytearray(256*1024*1024)"
            result = run_command(PreparedCommand([sys.executable, "-c", code]), root, memory_bytes=64*1024*1024, timeout_s=3)
            self.assertNotEqual(result.exit_code, 0)
            result = run_command(PreparedCommand([sys.executable, "-c", "open('large','wb').write(b'x'*1000000)"]), root, file_bytes=8192, timeout_s=3)
            self.assertNotEqual(result.exit_code, 0)
            self.assertLessEqual((root / "large").stat().st_size, 8192)


    def test_nested_redaction_reads_environment_once_per_payload(self):
        with patch.dict(os.environ, {"TEST_API_KEY": "first-test-credential"}):
            with patch.object(os.environ, "copy", wraps=os.environ.copy) as snapshot:
                self.assertEqual(safe({"rows": ["first-test-credential", {"detail": "Bearer example-token"}]}),
                                 {"rows": ["[REDACTED]", {"detail": "Bearer [REDACTED]"}]})
                self.assertEqual(snapshot.call_count, 1)
        with patch.dict(os.environ, {"TEST_API_KEY": "second-test-credential"}):
            self.assertEqual(safe(["second-test-credential"]), ["[REDACTED]"])


if __name__ == "__main__":
    unittest.main()
