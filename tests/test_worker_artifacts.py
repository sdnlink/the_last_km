import tempfile
import unittest
from pathlib import Path

from auto_monitor import worker_artifacts
from auto_monitor.quota import tree_bytes


class WorkerArtifactTests(unittest.TestCase):
    def setUp(self):
        temporary=tempfile.TemporaryDirectory();self.addCleanup(temporary.cleanup)
        self.root=Path(temporary.name)
        self.project=self.root/'project';self.project.mkdir()
        self.run=self.root/'runs/task';self.run.mkdir(parents=True)

    def test_new_execution_directory_is_project_local_without_legacy_run_data(self):
        root=worker_artifacts.prepare(self.project,self.run)
        self.assertEqual(root,self.project/'.worker-execution/task')
        self.assertFalse((self.run/'worker-execution').exists())
        self.assertEqual(tree_bytes(self.run),0)

    def test_idle_migration_preserves_evidence_and_relocates_resume_context(self):
        old=self.run/'worker-execution'
        output=old/'73/raw.txt';output.parent.mkdir(parents=True);output.write_bytes(b'x'*20000)
        root=worker_artifacts.prepare(self.project,self.run)
        self.assertEqual((root/'73/raw.txt').read_bytes(),b'x'*20000)
        self.assertTrue(old.is_symlink())
        self.assertEqual(output.read_bytes(),b'x'*20000)
        self.assertLess(tree_bytes(self.run),20000)
        state={'execution_root':str(old/'73'),'execution_source':str(old/'73/source'),
               'worker_report_root':str(old/'72')}
        worker_artifacts.relocate_context(state,self.project,self.run)
        self.assertEqual(state['execution_root'],str(root/'73'))
        self.assertEqual(state['execution_source'],str(root/'73/source'))
        self.assertEqual(state['worker_report_root'],str(root/'72'))
        self.assertEqual(worker_artifacts.prepare(self.project,self.run),root)

    def test_execution_directory_symlink_cannot_redirect_writes(self):
        outside=self.root/'outside';outside.mkdir()
        (self.project/'.worker-execution').symlink_to(outside,target_is_directory=True)
        with self.assertRaises(ValueError):worker_artifacts.prepare(self.project,self.run)
        self.assertFalse((outside/'task').exists())

    def test_existing_destination_cannot_redirect_collision_migration(self):
        root=worker_artifacts.prepare(self.project,self.run)
        outside=self.root/'outside';outside.mkdir()
        (root/'migrated').symlink_to(outside,target_is_directory=True)
        old=self.run/'worker-execution/73/raw.txt'
        old.parent.mkdir(parents=True);old.write_text('evidence')
        with self.assertRaises(ValueError):worker_artifacts.prepare(self.project,self.run)
        self.assertEqual(old.read_text(),'evidence')
        self.assertEqual(list(outside.iterdir()),[])
