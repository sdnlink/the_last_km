import tempfile
import unittest
from pathlib import Path

from console.protocol_view import read_artifact


class ProtocolArtifactTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.addCleanup(self.tmp.cleanup)
        self.run = Path(self.tmp.name)/'run'
        self.root = self.run/'worker-execution'/'69'
        self.root.mkdir(parents=True)
        self.state = {'pipeline_mode':'protocol', 'rounds':[{'role':'worker', 'index':69,
            'watcher_result':{'protocol':{'execution_results':[{'stdout':'raw.txt', 'stderr':'', 'artifacts':[]}]}}}]}

    def test_declared_worker_output_is_read_without_exposing_other_files(self):
        (self.root/'raw.txt').write_text('actual stdout')
        self.assertEqual(read_artifact(self.run, self.state, '69/raw.txt'), b'actual stdout')
        (self.root/'private.txt').write_text('not declared')
        for name in ['69/private.txt', '../state.json', '/etc/passwd']:
            with self.assertRaises(ValueError): read_artifact(self.run, self.state, name)

    def test_symlink_files_and_parent_directories_cannot_escape_execution_root(self):
        secret = Path(self.tmp.name)/'secret'; secret.write_text('outside')
        (self.root/'raw.txt').symlink_to(secret)
        with self.assertRaises(OSError): read_artifact(self.run, self.state, '69/raw.txt')
        (self.root/'raw.txt').unlink()
        self.root.rename(self.root.with_name('saved'))
        self.root.symlink_to(Path(self.tmp.name), target_is_directory=True)
        (Path(self.tmp.name)/'raw.txt').write_text('outside parent')
        with self.assertRaises(OSError): read_artifact(self.run, self.state, '69/raw.txt')

    def test_absolute_report_path_must_still_be_inside_the_recorded_root(self):
        (self.root/'raw.txt').write_text('inside')
        row=self.state['rounds'][0]['watcher_result']['protocol']['execution_results'][0]
        row['stdout']=str(self.root/'raw.txt')
        self.assertEqual(read_artifact(self.run,self.state,'69/raw.txt'),b'inside')
        row['stdout']='/etc/passwd'
        with self.assertRaises(ValueError): read_artifact(self.run,self.state,'69/raw.txt')
