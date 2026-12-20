import contextlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from auto_monitor.cli import main
from auto_monitor.providers import PreparedCommand
from auto_monitor.supervisor import run_command
from auto_monitor.workspace import file_snapshot, workspace_fingerprint


class WorkspaceScopeTests(unittest.TestCase):
    def test_generated_files_are_excluded_but_tracked_sources_are_protected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q", str(root)], check=True)
            (root / ".gitignore").write_text("cache/\n*.generated\n")
            (root / "app.py").write_text("source")
            tracked = root / "tracked.generated"
            tracked.write_text("tracked source")
            subprocess.run(["git", "-C", str(root), "add", "-f", tracked.name], check=True)
            for directory in ["target", "nested/target", "cache"]:
                path = root / directory
                path.mkdir(parents=True)
                (path / "artifact").write_text("generated content")
            before = file_snapshot(root)
            self.assertEqual({Path(name).relative_to(root).as_posix() for name in before}, {"app.py", ".gitignore", "tracked.generated"})
            fingerprint = workspace_fingerprint(root)
            (root / "target/artifact").write_text("new build output")
            self.assertEqual(workspace_fingerprint(root), fingerprint)


class UsefulOutputTests(unittest.TestCase):
    def test_watch_legacy_run_omits_baseline_and_old_history(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            state = {"status": "running", "next_round": 2, "baseline_files": {"irrelevant-build-artifact": "fingerprint"}, "rounds": [{"role": "worker", "summary": "old history"}], "last_worker": {"status": "continue", "summary": "integration checks pending"}}
            (root / "state.json").write_text(json.dumps(state))
            with contextlib.redirect_stdout(io.StringIO()) as output:
                self.assertEqual(main(["watch", str(root), "--once"]), 0)
            self.assertIn("integration checks pending", output.getvalue())
            self.assertNotIn("baseline_files", output.getvalue())
            self.assertNotIn("irrelevant-build-artifact", output.getvalue())
            self.assertNotIn("old history", output.getvalue())

    def test_large_fragmented_tool_output_cannot_request_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            event = json.dumps({"type": "item.completed", "item": {"type": "command_execution", "exit_code": 0, "aggregated_output": "x" * 20000 + " waiting for input " + "y" * 100}})
            split = len(event) - 50
            code = f"import sys,time; sys.stdout.write({event[:split]!r}); sys.stdout.flush(); time.sleep(0.4); print({event[split:]!r}, flush=True); time.sleep(0.4); print('finished', flush=True)"
            result = run_command(PreparedCommand([sys.executable, "-c", code]), Path(tmp), input_grace_s=0.05)
            self.assertEqual(result.exit_code, 0)
            self.assertEqual(result.interruption, "")
            self.assertIn("finished", result.stdout)

    def test_real_assistant_question_still_interrupts(self):
        with tempfile.TemporaryDirectory() as tmp:
            event = json.dumps({"type": "item.completed", "item": {"type": "agent_message", "text": "Would you like me to proceed?"}})
            code = f"import time; print({event!r}, flush=True); time.sleep(20)"
            result = run_command(PreparedCommand([sys.executable, "-c", code]), Path(tmp), input_grace_s=0.05)
            self.assertEqual(result.interruption, "input request")
            self.assertNotEqual(result.exit_code, 0)


if __name__ == "__main__":
    unittest.main()
