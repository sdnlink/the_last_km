import json
import shlex
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from auto_monitor.providers import resolve_provider
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.workspace import acceptance_problems, file_snapshot
from tests.support import ScriptedProvider, _verdict


class EvidenceContractTests(unittest.TestCase):
    def test_deleted_baseline_file_is_evidence_in_git_and_plain_projects(self):
        for git in (False, True):
            with self.subTest(git=git), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                self.enterContext(patch.dict(__import__('os').environ, {'GIT_CEILING_DIRECTORIES':str(root.parent)}))
                target = root / "obsolete.py"
                target.write_text("old implementation")
                if git:
                    subprocess.run(["git", "init", "-q", str(root)], check=True, capture_output=True)
                    subprocess.run(["git", "add", "obsolete.py"], cwd=root, check=True, capture_output=True)
                baseline = file_snapshot(root)
                target.unlink()
                self.assertEqual(acceptance_problems(root, ["obsolete.py"], baseline=baseline), [])

    def test_missing_unknown_outside_link_and_directory_replacements_are_not_deletions(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            project = root / "project"
            project.mkdir()
            (project / "old.py").write_text("old")
            (project / "broken.py").write_text("old")
            outside = root / "outside.py"
            outside.write_text("outside")
            (project / "parent").mkdir()
            (project / "parent/nested.py").write_text("old")
            baseline = file_snapshot(project)
            (project / "old.py").unlink()
            (project / "old.py").mkdir()
            (project / "broken.py").unlink()
            (project / "broken.py").symlink_to("missing.py")
            (project / "parent/nested.py").unlink()
            (project / "parent").rmdir()
            (project / "parent").symlink_to(root, target_is_directory=True)
            for evidence in ("never-existed.py", "../outside.py", "old.py", "broken.py", "parent/nested.py"):
                with self.subTest(evidence=evidence):
                    self.assertTrue(acceptance_problems(project, [evidence], baseline=baseline))


if __name__ == "__main__":
    unittest.main()
