import subprocess
import tempfile
import unittest
from pathlib import Path
from auto_monitor.approved_history import ApprovedHistory


class ReviewFirstTests(unittest.TestCase):
 def setUp(self):
  self.temp=tempfile.TemporaryDirectory();self.root=Path(self.temp.name)
 def tearDown(self):self.temp.cleanup()
 def test_worker_cannot_advance_business_head_without_detection(self):
  from auto_monitor.git_history import GitHistoryError
  subprocess.run(['git','init','-q',str(self.root)],check=True)
  run=self.root/'run';run.mkdir();history=ApprovedHistory(self.root,run)
  subprocess.run(['git','-C',str(self.root),'-c','user.name=Fixture','-c','user.email=test@local','commit','--allow-empty','-qm','unauthorized'],check=True)
  with self.assertRaisesRegex(GitHistoryError,'Business HEAD'):history.verify()
