"""Build data belongs to the project; old evidence paths survive cache relocation."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor import worker_cache
from auto_monitor.isolation import EvidenceIsolation, WorkerIsolation
from auto_monitor.providers import PreparedCommand
from auto_monitor.quota import tree_bytes


class WorkerCacheTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.project = self.root/'project'
        self.project.mkdir()
        self.run = self.root/'runs'/'task'
        self.run.mkdir(parents=True)

    def test_default_cache_is_in_project_and_not_in_run_directory(self):
        cache = worker_cache.prepare(self.project, self.run)
        self.assertEqual(cache, self.project/'.auto-monitor/worker-cache')
        self.assertFalse((self.run/'worker-cache').exists())
        self.assertEqual(worker_cache.directory(self.project, self.run), cache)

    def test_legacy_cache_moves_without_losing_old_paths_or_counting_as_run_storage(self):
        old = self.run/'worker-cache/target/compiled.bin'
        old.parent.mkdir(parents=True)
        old.write_bytes(b'x'*20000)
        cache = worker_cache.prepare(self.project, self.run)
        self.assertEqual((cache/'target/compiled.bin').read_bytes(), b'x'*20000)
        self.assertTrue((self.run/'worker-cache').is_symlink())
        self.assertEqual(old.read_bytes(), b'x'*20000)
        self.assertLess(tree_bytes(self.run), 20000)
        self.assertEqual(worker_cache.prepare(self.project, self.run), cache)
        (self.run/'worker-cache').unlink()
        self.assertEqual(worker_cache.prepare(self.project, self.run), cache)
        self.assertTrue(old.exists())

    def test_existing_project_cache_is_preserved_while_reusing_this_runs_builds(self):
        default = worker_cache.prepare(self.project, self.run)
        (default/'existing').write_text('other build')
        old = self.run/'worker-cache/target/compiled'
        old.parent.mkdir(parents=True)
        old.write_text('this build')
        moved = worker_cache.prepare(self.project, self.run)
        self.assertTrue(moved.is_relative_to(default))
        self.assertEqual((default/'existing').read_text(), 'other build')
        self.assertEqual((moved/'target/compiled').read_text(), 'this build')
        self.assertEqual(worker_cache.directory(self.project, self.run), moved)

    def test_migrated_cargo_target_keeps_existing_build_outputs_as_the_default(self):
        old = self.run/'worker-cache/cargo-target/deps/compiled'
        old.parent.mkdir(parents=True)
        old.write_text('existing build')
        cache = worker_cache.prepare(self.project, self.run)
        self.assertEqual(worker_cache.cargo_target(self.project, self.run), cache/'cargo-target')
        self.assertTrue((worker_cache.cargo_target(self.project, self.run)/'deps/compiled').exists())

    def test_cache_binding_and_symlinks_cannot_redirect_project_writes(self):
        marker = self.run/worker_cache.LOCATION_FILE
        for value in [{'version':1,'path':str(self.root/'outside')}, {'version':1}]:
            marker.write_text(json.dumps(value))
            with self.assertRaises(ValueError):worker_cache.prepare(self.project, self.run)
        marker.unlink()
        outside = self.root/'outside'
        outside.mkdir()
        (self.project/'.auto-monitor').symlink_to(outside, target_is_directory=True)
        with self.assertRaises(ValueError):worker_cache.prepare(self.project, self.run)
        self.assertFalse((outside/'worker-cache').exists())

    def test_readonly_verification_and_strict_worker_mount_the_project_cache(self):
        execution = self.run/'worker-execution/1'
        execution.mkdir(parents=True)
        with patch('auto_monitor.isolation.shutil.which', return_value='/usr/bin/bwrap'):
            wrappers = [EvidenceIsolation(self.project, self.run, execution), WorkerIsolation(self.project, self.run)]
            commands = [wrappers[0].wrap(PreparedCommand(['worker']), 'codex'),
                        wrappers[1].with_artifacts(PreparedCommand(['worker']), 'codex', execution)]
        target = str(self.project/'.auto-monitor/worker-cache/target')
        for command in commands:
            self.assertIn(target, command.argv)
            self.assertNotIn(str(self.run/'worker-cache'), command.argv)
