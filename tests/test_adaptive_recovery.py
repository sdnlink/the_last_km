"""Read historical repair experience without updating project state."""
import contextlib
import io
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.experience import Experience


class AdaptiveRecoveryTests(unittest.TestCase):
    def setUp(self):
        temporary=tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root=Path(temporary.name)
        env=patch.dict(os.environ,{'AUTO_MONITER_STATE_DIR':str(self.root/'private')})
        env.start();self.addCleanup(env.stop)
        self.run=self.root/'run';self.run.mkdir()
        self.experience=Experience(self.root,self.run)

    def test_cli_reads_saved_experience_without_rewriting_it(self):
        from auto_monitor.cli import main

        self.experience.directory.mkdir(parents=True)
        proof = {'run': str(self.run), 'round': 1, 'tree': 'candidate', 'task_id': 'F1'}
        lesson = {'id': '1e4862714f0a29457ee8f3799cfbcb4a6d4793bf892a8db4256e5c919b21717f',
                  'targets': ['app.py::parse_input'], 'failures': 1, 'successes': 1,
                  'observed': proof, 'recovered': {**proof, 'round': 2, 'tree': 'fixed'},
                  'confirmed': {**proof, 'round': 2, 'tree': 'fixed'}}
        saved = json.dumps({'version': 1, 'lessons': [lesson]})
        self.experience.path.write_text(saved)
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(main(['experience', '--cwd', str(self.root)]), 0)
        result = json.loads(output.getvalue())
        self.assertEqual(result['verified_repairs'], 1)
        self.assertEqual(result['lessons'], [{'targets': lesson['targets'], 'failures': 1, 'successes': 1}])
        self.assertEqual(self.experience.path.read_text(), saved)

    def test_memory_symlink_and_malformed_records_are_refused(self):
        self.experience.directory.mkdir(parents=True)
        self.experience.path.symlink_to(self.root/'missing')
        with self.assertRaises(ValueError):
            self.experience.read()
        self.experience.path.unlink()
        self.experience.path.write_text(json.dumps({'version':1,'lessons':[{'id':'bad'}]}))
        with self.assertRaises(ValueError):
            self.experience.read()

    def test_experience_cli_is_read_only_and_does_not_create_state(self):
        from auto_monitor.cli import main
        directory=self.experience.directory
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(main(['experience','--cwd',str(self.root)]),0)
        result=json.loads(output.getvalue())
        self.assertEqual(result['verified_repairs'],0)
        self.assertFalse(result['changes_permissions'])
        self.assertFalse(directory.exists())
