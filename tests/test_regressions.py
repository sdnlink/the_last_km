import contextlib
import gzip
import io
import json
import os
import signal
import subprocess
import sys
import tempfile
import textwrap
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.cli import _parse_duration, main
from auto_monitor.providers import PreparedCommand, extract_session_id, extract_text, resolve_provider
from auto_monitor.supervisor import RunConfig, Supervisor, run_command
from auto_monitor.workspace import (
    acceptance_problems,
    file_lock,
    file_snapshot,
    preserve_tree,
    restore_reviewer_writes,
    workspace_diff,
    workspace_fingerprint,
)
from tests.support import ScriptedProvider, _verdict


class OutputRegressionTests(unittest.TestCase):


    def test_codex_item_message_is_extracted(self):
        conclusion = json.dumps(_verdict("done", evidence=["app.py"]))
        blob = "\n".join([
            json.dumps({"type": "item.completed", "item": {"type": "agent_message", "text": conclusion}}),
            json.dumps({"type": "turn.completed", "usage": {"input_tokens": 1}}),
        ])
        self.assertEqual(extract_text(blob)[0], conclusion)

    def test_claude_structured_output_takes_priority(self):
        blob = json.dumps({"type": "result", "result": "intermediate", "structured_output": _verdict("done")})
        text, structured = extract_text(blob)
        self.assertTrue(structured)
        self.assertEqual(json.loads(text)["status"], "done")

    def test_tool_and_user_output_cannot_supply_conclusion(self):
        for event in [
            {"type": "tool_result", "result": _verdict("done")},
            {"type": "user", "message": {"role": "user", "content": json.dumps(_verdict("done"))}},
        ]:
            with self.subTest(event=event):
                self.assertEqual(extract_text(json.dumps(event)), ("", False))

    def test_pretty_json_keeps_top_level_session(self):
        session = "11111111-1111-1111-1111-111111111111"
        blob = json.dumps({"session_id": session, "metadata": {"nested": True}}, indent=2)
        self.assertEqual(extract_session_id(blob), session)

    def test_command_prompt_placeholders_are_not_expanded_recursively(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            prompt = root / "prompt.md"
            text = "literal {cwd} {schema} {session_id} {model} ' $(echo injected) `whoami`"
            prompt.write_text(text)
            provider = resolve_provider("command", command="printf %s {prompt}")
            result = run_command(provider.start_command(prompt, root, prompt), root)
            self.assertEqual(result.exit_code, 0)
            self.assertEqual(result.stdout, text)

    def test_claude_receives_schema_json_and_codex_resume_has_valid_flags(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            prompt, schema = root / "prompt.md", root / "schema.json"
            prompt.write_text("task")
            schema.write_text('{"type":"object"}')
            cmd = resolve_provider("claude").start_command(prompt, root, schema).argv
            self.assertEqual(json.loads(cmd[cmd.index("--json-schema") + 1]), {"type": "object"})
            cmd = resolve_provider("codex").resume_command("session", prompt, root, schema, read_only=True).argv
            self.assertNotIn("--color", cmd[cmd.index("resume"):])
            self.assertNotIn("--sandbox", cmd[cmd.index("resume"):])
            self.assertEqual(cmd[cmd.index("--sandbox") + 1], "read-only")

    def test_paseo_prompt_limit_counts_utf8_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            prompt = root / "prompt.md"
            prompt.write_text("需求" * 25_000)
            command = resolve_provider("paseo").start_command(prompt, root, prompt)
            self.assertLess(len(command.argv[-1].encode("utf-8")), 100_000)
            self.assertEqual((root / ".auto-monitor/inbox-prompt.md").read_text(), prompt.read_text())


class WorkspaceRegressionTests(unittest.TestCase):
    def test_outside_evidence_and_run_artifacts_are_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            project = root / "project"
            project.mkdir()
            outside = root / "outside.py"
            outside.write_text("outside")
            (project / "link.py").symlink_to(outside)
            run = project / "run"
            run.mkdir()
            (run / "proof.md").write_text("log")
            for evidence in ["../outside.py", str(outside), "link.py", "run/proof.md"]:
                with self.subTest(evidence=evidence):
                    self.assertTrue(acceptance_problems(project, [evidence], baseline={}, ignore_dir=run))

    def test_evidence_supports_line_numbers_spaces_and_extensionless_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name, evidence in [("app.py", "app.py:12"), ("my app.py", "`my app.py:2`"), ("Dockerfile", "Dockerfile")]:
                (root / name).write_text("changed")
                with self.subTest(evidence=evidence):
                    self.assertEqual(acceptance_problems(root, [evidence], baseline={}), [])

    def test_reviewer_deletions_are_reported_and_empty_directories_kept(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "app.py").write_text("worker")
            (root / "empty").mkdir()
            before = preserve_tree(root, root / "unused")
            (root / "app.py").unlink()
            self.assertIn("app.py", restore_reviewer_writes(root, before))
            self.assertTrue((root / "empty").is_dir())

    def test_reviewer_symlink_does_not_delete_external_target(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            project = root / "project"
            project.mkdir()
            outside = root / "outside.txt"
            outside.write_text("keep")
            before = preserve_tree(project, root / "unused")
            (project / "link.txt").symlink_to(outside)
            self.assertIn("link.txt", restore_reviewer_writes(project, before))
            self.assertEqual(outside.read_text(), "keep")
            self.assertFalse((project / "link.txt").is_symlink())

    def test_fingerprint_reads_full_files_and_excludes_run_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q", str(root)], check=True)
            target = root / "big.txt"
            target.write_bytes(b"a" * 1_100_000)
            run = root / "run"
            run.mkdir()
            before = workspace_fingerprint(root, ignore_dir=run)
            (run / "log.txt").write_text("heartbeat")
            self.assertEqual(before, workspace_fingerprint(root, ignore_dir=run))
            stat = target.stat()
            with target.open("r+b") as handle:
                handle.seek(-1, 2)
                handle.write(b"b")
            os.utime(target, ns=(stat.st_atime_ns, stat.st_mtime_ns))
            self.assertNotEqual(before, workspace_fingerprint(root, ignore_dir=run))

    def test_git_acceptance_uses_paths_not_truncated_diff_or_matching_basename(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q", str(root)], check=True)
            (root / "a").mkdir()
            (root / "b").mkdir()
            first, second = root / "a/app.py", root / "b/app.py"
            first.write_text("old")
            baseline = file_snapshot(root)
            first.write_text("new")
            second.write_text("new")
            # Ignore a/app.py; the untracked b/app.py must not validate it.
            (root / ".gitignore").write_text("a/\n")
            self.assertTrue(acceptance_problems(root, ["a/app.py"], baseline=baseline, diff_text="b/app.py"))
            self.assertEqual(acceptance_problems(root, ["b/app.py"], baseline=baseline, diff_text="(truncated)"), [])

    def test_git_subdirectory_diff_excludes_tracked_run_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q", str(root)], check=True)
            project = root / "project"
            run = project / "run"
            run.mkdir(parents=True)
            target, log = project / "app.py", run / "log.md"
            target.write_text("old")
            log.write_text("original log")
            subprocess.run(["git", "-C", str(root), "add", "."], check=True)
            subprocess.run(["git", "-C", str(root), "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "-qm", "baseline"], check=True)
            baseline = file_snapshot(project, ignore_dir=run)
            target.write_text("new")
            log.write_text("should not be in review diff")
            diff = workspace_diff(project, ignore_dir=run)
            self.assertIn("app.py", diff)
            self.assertNotIn("should not be in review diff", diff)
            self.assertEqual(acceptance_problems(project, ["app.py"], baseline=baseline, ignore_dir=run), [])


class ProcessAndCliRegressionTests(unittest.TestCase):
    def test_timeout_kills_descendant_holding_pipes_after_parent_exits(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pid_file = root / "group.pid"
            helper = textwrap.dedent('''
                import os, signal, sys, time
                from pathlib import Path
                from auto_monitor.providers import PreparedCommand
                from auto_monitor.supervisor import run_command
                code = "import os, signal, time; pid=os.fork(); signal.signal(signal.SIGTERM, signal.SIG_IGN) if pid == 0 else None; time.sleep(30) if pid == 0 else None"
                result = run_command(PreparedCommand([sys.executable, '-c', code]), Path(sys.argv[1]), timeout_s=0.3,
                    on_child=lambda child: Path(sys.argv[2]).write_text(str(child.pid)))
                assert result.interruption == 'background processes', result
            ''')
            try:
                result = subprocess.run([sys.executable, "-c", helper, str(root), str(pid_file)], capture_output=True, text=True, timeout=4)
                self.assertEqual(result.returncode, 0, result.stderr)
            finally:
                if pid_file.exists():
                    try:
                        os.killpg(int(pid_file.read_text()), signal.SIGKILL)
                    except ProcessLookupError:
                        pass


    def test_timeout_collects_partial_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = run_command(PreparedCommand([sys.executable, "-c", "import time; print('started', flush=True); time.sleep(30)"]), Path(tmp), timeout_s=0.3)
            self.assertTrue(result.timed_out)
            self.assertIn("started", result.stdout)
            self.assertNotEqual(result.exit_code, 0)

    def test_invalid_duration_values_and_missing_files_are_cli_errors(self):
        for value in ["-1s", "nan", "inf", "nonsense", "1e999h"]:
            with self.subTest(value=value), self.assertRaises(ValueError):
                _parse_duration(value)
        self.assertEqual(_parse_duration("1.5m"), 90)
        with contextlib.redirect_stderr(io.StringIO()) as error:
            self.assertEqual(main(["run", "-f", "/nonexistent-auto-moniter-requirement.md", "--reviewer", "codex"]), 2)
        self.assertNotIn("Traceback", error.getvalue())

    def test_resume_does_not_wait_on_stdin(self):
        with patch("auto_monitor.cli.sys.stdin") as stdin, contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(main(["run", "--resume", "--reviewer", "codex"]), 2)
            stdin.read.assert_not_called()


if __name__ == "__main__":
    unittest.main()
