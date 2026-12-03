import tempfile
import unittest
import json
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

    def test_dot_prefixed_worker_output_paths_remain_readable(self):
        (self.root/'raw.txt').write_text('actual output')
        self.state['rounds'][0]['watcher_result']['protocol']['execution_results'][0]['stdout'] = './raw.txt'
        self.assertEqual(read_artifact(self.run, self.state, '69/./raw.txt'), b'actual output')
        with self.assertRaises(ValueError):read_artifact(self.run, self.state, '69/../raw.txt')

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

    def test_pruned_round_still_exposes_only_its_declared_manifest_artifacts(self):
        (self.root/'raw.txt').write_text('retained original output')
        manifest={'round':69,'candidate_id':'a'*64,
                  'report':self.state['rounds'][0]['watcher_result']['protocol']}
        (self.run/'069-worker-execution.json').write_text(json.dumps(manifest))
        self.state['rounds']=[]
        self.assertEqual(read_artifact(self.run,self.state,'69/raw.txt'),b'retained original output')
        with self.assertRaises(ValueError):read_artifact(self.run,self.state,'69/private.txt')

    def test_migrated_project_artifacts_keep_legacy_and_new_declared_paths_readable(self):
        from auto_monitor.worker_artifacts import prepare
        from auto_monitor.workspace import file_snapshot
        (self.root/'raw.txt').write_text('retained output')
        project=Path(self.tmp.name)/'project';project.mkdir()
        self.state['cwd']=str(project)
        row=self.state['rounds'][0]['watcher_result']['protocol']['execution_results'][0]
        row['stdout']=str(self.root/'raw.txt')
        root=prepare(project,self.run)
        self.assertEqual(read_artifact(self.run,self.state,'69/raw.txt'),b'retained output')
        row['stdout']=str(root/'69/raw.txt')
        self.assertEqual(read_artifact(self.run,self.state,'69/raw.txt'),b'retained output')
        self.assertEqual(file_snapshot(project),{})
        outside=Path(self.tmp.name)/'outside';outside.write_text('private')
        (root/'69/raw.txt').unlink();(root/'69/raw.txt').symlink_to(outside)
        with self.assertRaises(OSError):read_artifact(self.run,self.state,'69/raw.txt')

    def test_historical_artifacts_remain_readable_before_migration(self):
        (self.root/'raw.txt').write_text('old output')
        self.state['cwd']=str(Path(self.tmp.name)/'project')
        self.assertEqual(read_artifact(self.run,self.state,'69/raw.txt'),b'old output')

    def test_merge_verification_artifacts_only_expose_declared_evidence(self):
        root=self.root.parent/'main-merge-abc/evidence';root.mkdir(parents=True)
        (root/'stdout.txt').write_text('actual merge check')
        (root/'private.txt').write_text('not declared')
        manifest={'execution_root':str(root),'worker_report':{'execution_results':[
            {'stdout':'stdout.txt','stderr':'','artifacts':[]}]}}
        (self.run/'069-main-merge.json').write_text(json.dumps(manifest))
        self.assertEqual(read_artifact(self.run,self.state,'main-merge-abc/evidence/stdout.txt'),b'actual merge check')
        with self.assertRaises(ValueError):read_artifact(self.run,self.state,'main-merge-abc/evidence/private.txt')
        replacement={'execution_root':str(self.root.parent/'main-merge-new/evidence'),
                     'previous_verification':manifest}
        (self.run/'069-main-merge.json').write_text(json.dumps(replacement))
        self.assertEqual(read_artifact(self.run,self.state,'main-merge-abc/evidence/stdout.txt'),b'actual merge check')
        with self.assertRaises(ValueError):read_artifact(self.run,self.state,'main-merge-abc/evidence/private.txt')

    def test_protocol_role_logs_are_listed_and_read_in_console(self):
        from console.tasks import TaskStore
        name='069-reviewer-review-382.log'
        (self.run/name).write_text('actual Reviewer result')
        (self.run/'069-reviewer-review-382-text.md').write_text('full role text')
        (self.run/'069-reviewer-review-382-prompt.md').write_text('private input')
        store=TaskStore(self.run/'console',self.run)
        store._get=lambda _:{'run_dir':str(self.run)}
        names=store.logs('task')['files']
        self.assertIn(name,names);self.assertIn('069-reviewer-review-382-text.md',names)
        self.assertNotIn('069-reviewer-review-382-prompt.md',names)
        self.assertEqual(store.log_text('task',name),'actual Reviewer result')
