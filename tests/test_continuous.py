import json
import shlex
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.cli import build_parser
from auto_monitor.providers import PreparedCommand, ProviderError, resolve_provider
from auto_monitor.supervisor import RunConfig, Supervisor, run_command
from auto_monitor.workspace import file_snapshot, preserve_tree, restore_reviewer_writes
from tests.support import ScriptedProvider, _verdict


SESSION = "11111111-1111-1111-1111-111111111111"


class ContinuousLoopTests(unittest.TestCase):


    def test_retry_wait_is_interruptible_and_capped(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            supervisor = Supervisor(RunConfig("task", root, ScriptedProvider("worker", []), retry_delay_s=5), log=lambda _: None)
            supervisor.run_dir.mkdir(parents=True)
            messages = []
            supervisor.log = messages.append
            with patch.object(supervisor._stop_event, "wait") as wait, \
                 patch.object(supervisor, "_check_budget") as check_budget, \
                 patch("auto_monitor.supervisor.time.monotonic", side_effect=[0, 0, 0, 60]):
                supervisor._retry_pause(1000, "failure")
                wait.assert_called_once_with(0.2)
                check_budget.assert_called_once_with()
            self.assertIn("retrying in 60s", messages[0])
            started = threading.Event()

            def wait_for_retry():
                started.set()
                supervisor._retry_pause(1, "failure")

            thread = threading.Thread(target=wait_for_retry)
            thread.start()
            started.wait(1)
            supervisor.request_stop()
            thread.join(1)
            self.assertFalse(thread.is_alive())


class ReviewerRollbackTests(unittest.TestCase):
    def test_contents_deletions_modes_symlinks_and_directories_are_restored(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            project, run = root / "project", root / "run"
            project.mkdir()
            (project / "empty").mkdir()
            (project / "empty").chmod(0o755)
            target = project / "app.py"
            target.write_text("worker implementation")
            target.chmod(0o755)
            (project / "deleted.py").write_text("must restore")
            (project / "link.py").symlink_to("app.py")
            before = file_snapshot(project)
            backup = preserve_tree(project, run)
            target.write_text("reviewer damage")
            target.chmod(0o600)
            (project / "deleted.py").unlink()
            (project / "empty").rmdir()
            (project / "new/dir").mkdir(parents=True)
            (project / "new/dir/file").write_text("reviewer")
            (project / "link.py").unlink()
            (project / "link.py").symlink_to("deleted.py")
            changed = restore_reviewer_writes(project, backup)
            self.assertIn("app.py", changed)
            self.assertIn("deleted.py", changed)
            self.assertEqual(before, file_snapshot(project))
            self.assertTrue((project / "empty").is_dir())
            self.assertFalse((project / "new").exists())
            self.assertFalse(backup.root.exists())

    def test_reviewer_cannot_break_restoration_with_restrictive_permissions(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            project = root / "project"
            (project / "src").mkdir(parents=True)
            target = project / "src/app.py"
            target.write_text("worker")
            backup = preserve_tree(project, root / "run")
            target.chmod(0)
            (project / "src").chmod(0)
            try:
                changed = restore_reviewer_writes(project, backup)
                self.assertIn("src/app.py", changed)
                self.assertEqual(target.read_text(), "worker")
            finally:
                (project / "src").chmod(0o755)
                target.chmod(0o644)

    def test_replaced_directory_symlink_does_not_modify_external_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            project, outside = root / "project", root / "outside"
            (project / "src").mkdir(parents=True)
            outside.mkdir()
            (project / "src/app.py").write_text("worker")
            (outside / "app.py").write_text("external")
            backup = preserve_tree(project, root / "run")
            (project / "src/app.py").unlink()
            (project / "src").rmdir()
            (project / "src").symlink_to(outside, target_is_directory=True)
            restore_reviewer_writes(project, backup)
            self.assertEqual((project / "src/app.py").read_text(), "worker")
            self.assertEqual((outside / "app.py").read_text(), "external")


class LiveInterruptionTests(unittest.TestCase):
    def test_live_confirmation_is_detected_without_waiting_for_exit(self):
        with tempfile.TemporaryDirectory() as tmp:
            started = time.monotonic()
            result = run_command(PreparedCommand([sys.executable, "-c", "import time; print('是否继续执行？', flush=True); time.sleep(30)"]), Path(tmp), input_grace_s=0.1)
            self.assertEqual(result.interruption, "input request")
            self.assertFalse(result.timed_out)
            self.assertLess(time.monotonic() - started, 3)
            self.assertIn("是否继续", result.stdout)

    def test_tool_output_containing_a_question_is_not_a_live_confirmation(self):
        with tempfile.TemporaryDirectory() as tmp:
            event = json.dumps({"type": "tool_result", "result": "Would you like me to proceed?"})
            code = f"import time; print({event!r}, flush=True); time.sleep(0.4); print('finished', flush=True)"
            result = run_command(PreparedCommand([sys.executable, "-c", code]), Path(tmp), input_grace_s=0.05)
            self.assertEqual(result.interruption, "")
            self.assertEqual(result.exit_code, 0)


if __name__ == "__main__":
    unittest.main()
