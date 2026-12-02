"""Real Git isolation, dependency acceptance, and concurrent-input recovery."""
import concurrent.futures
import json
import os
import subprocess
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.locking import workspace_lease
from auto_monitor.project_workspace import ProjectWorkspace, create, dirty_state, git, task_status, validate_scope
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.workspace import file_lock, file_snapshot
from tests.test_business_recovery import SnapshotReviewer
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict


class ProjectWorkspaceTests(unittest.TestCase):


    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.source = self.root/'project'
        self.source.mkdir()
        self.env = patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR':str(self.root/'state')})
        self.env.start()
        self.addCleanup(self.env.stop)
        git(self.source,'init','-q')
        git(self.source,'config','user.name','Fixture')
        git(self.source,'config','user.email','fixture@local')
        for name in ['app.py','other.py','shared.py']:
            (self.source/name).write_text('original\n')
        (self.source/'.gitignore').write_text('.auto-monitor/\n')
        git(self.source,'add','.')
        git(self.source,'commit','-qm','baseline')
        self.baseline = git(self.source,'rev-parse','HEAD')
        self.count = 0

    def workspace(self,scope=None,dependencies=None,**options):
        self.count += 1
        ident = f'{self.count:032x}'
        manifest = create(self.source,self.root/('run'+str(self.count)),ident,'task '+str(self.count),
                          ['app.py'] if scope is None else scope,dependencies or [],['git diff --check'],**options)
        return ProjectWorkspace.open(manifest['cwd'],manifest['run_dir'])

    def commit(self,root,name,content='external\n'):
        (root/name).write_text(content)
        git(root,'add','--',name)
        git(root,'commit','-qm','external input')
        return git(root,'rev-parse','HEAD')

    def complete(self,project):
        (project.run/'supervisor.lock').touch()
        write_json(project.run/'state.json',{'status':'done','git_history':{
            'last_business_commit':{'commit':git(project.cwd,'rev-parse','HEAD')},
            'business_head':{'ref':project.manifest['branch']}}})
        write_json(project.run/'report.json',{'status':'done','rounds':1,'summary':'accepted','stop_reason':'done'})

    def test_disjoint_tasks_hold_independent_leases_and_preserve_source_edits(self):
        (self.source/'app.py').write_text('human draft\n')
        a,b=self.workspace(),self.workspace(['other.py'])
        with workspace_lease(a.cwd),workspace_lease(b.cwd):
            (a.cwd/'app.py').write_text('task A\n')
            (b.cwd/'other.py').write_text('task B\n')
        self.assertEqual((self.source/'app.py').read_text(),'human draft\n')
        self.assertEqual((b.cwd/'app.py').read_text(),'original\n')
        self.assertNotEqual(a.manifest['branch'],b.manifest['branch'])
        a.observe(force=True)
        self.assertIn('app.py',a.context()['source_dirty'])

    def test_peer_observation_does_not_refresh_or_lock_the_index(self):
        project = self.workspace([])
        index = Path(git(project.cwd, 'rev-parse', '--git-path', 'index'))
        if not index.is_absolute():
            index = project.cwd/index
        before = index.read_bytes()
        stamp = index.stat().st_mtime_ns
        # Force Git to notice a tracked file's stat change; ordinary status
        # would optionally refresh the index even though observation is read-only.
        source = project.cwd/'app.py'
        info = source.stat()
        os.utime(source, ns=(info.st_atime_ns, info.st_mtime_ns + 2_000_000_000))
        (project.cwd/'other.py').write_text('peer draft\n')
        original = subprocess.check_output
        def observed(*args, **kwargs):
            self.assertEqual(kwargs.get('env', {}).get('GIT_OPTIONAL_LOCKS'), '0')
            return original(*args, **kwargs)
        with patch.dict(os.environ, {'GIT_OPTIONAL_LOCKS': '1'}), patch(
                'auto_monitor.project_workspace.subprocess.check_output', side_effect=observed):
            result = dirty_state(project.cwd)
        self.assertIn('other.py', result['files'])
        self.assertEqual(index.read_bytes(), before)
        self.assertEqual(index.stat().st_mtime_ns, stamp)
        self.assertFalse(index.with_name('index.lock').exists())

    def test_overlapping_tasks_require_dependencies_and_invalid_scope_is_rejected(self):
        a=self.workspace()
        with self.assertRaisesRegex(ValueError,'重叠'):
            self.workspace()
        b=self.workspace(dependencies=[a.manifest['id']])
        b.observe(force=True)
        self.assertEqual(b.waiting(),[a.manifest['id']])
        for scope in [['.'],['../outside'],['src/*'],['.git/config'],None,'app.py']:
            with self.subTest(scope=scope),self.assertRaises(ValueError):
                validate_scope(scope)

    def test_unscoped_tasks_can_share_files_with_legacy_scoped_tasks(self):
        legacy = self.workspace()
        project = self.workspace([])
        before = file_snapshot(project.cwd)
        (project.cwd/'app.py').write_text('independent task edit\n')
        (project.cwd/'new_test.py').write_text('new regression asset\n')
        self.assertEqual(project.scope_errors(before,file_snapshot(project.cwd)),[])
        self.assertEqual(project.pending_scope_errors(),[])
        self.assertEqual(ProjectWorkspace.open(project.cwd,project.run).scope,[])
        self.assertEqual((legacy.cwd/'app.py').read_text(),'original\n')

    def test_existing_linked_source_worktree_uses_repository_relative_ownership(self):
        self.workspace()
        linked=self.root/'linked-source'
        git(self.source,'worktree','add','-qb','linked-source',str(linked))
        manifest=create(linked,self.root/'linked-run','f'*32,'linked task',['other.py'],[],['git diff --check'])
        self.assertTrue(Path(manifest['cwd']).is_dir())
        with self.assertRaisesRegex(ValueError,'重叠'):
            create(linked,self.root/'overlap-run','e'*32,'overlap',['app.py'],[],['git diff --check'])

    def test_failed_creation_validation_does_not_reserve_ownership(self):
        def reject(_): raise ValueError('bad acceptance assets')
        with self.assertRaisesRegex(ValueError,'bad acceptance'):
            self.workspace(validate=reject)
        self.assertEqual(len(git(self.source,'worktree','list','--porcelain').split('worktree '))-1,1)
        self.assertEqual(git(self.source,'for-each-ref','--format=%(refname)','refs/heads/auto-moniter-task/'),'')
        self.workspace()

    def test_dependency_waits_for_final_watcher_report_and_lock_release(self):
        a=self.workspace()
        b=self.workspace(['other.py'],[a.manifest['id']])
        self.commit(a.cwd,'app.py','accepted peer\n')
        write_json(a.run/'state.json',{'status':'done'})
        b.sync()
        self.assertEqual((b.cwd/'app.py').read_text(),'original\n')
        self.complete(a)
        with file_lock(a.run/'supervisor.lock'):
            self.assertEqual(task_status(a.run),'finalizing')
            b.sync()
            self.assertTrue(b.waiting())
        b.sync()
        self.assertFalse(b.waiting())
        self.assertEqual((b.cwd/'app.py').read_text(),'accepted peer\n')
        self.assertEqual((self.source/'app.py').read_text(),'original\n')

    def test_done_report_cannot_accept_later_unreviewed_branch_changes(self):
        a=self.workspace()
        b=self.workspace(['other.py'],[a.manifest['id']])
        self.complete(a)
        self.commit(a.cwd,'app.py','unreviewed change\n')
        b.sync()
        self.assertEqual(b.waiting(),[a.manifest['id']])
        self.assertEqual(b.current['peers'][0]['status'],'unverified_branch')
        self.assertEqual((b.cwd/'app.py').read_text(),'original\n')

    def test_peer_draft_changes_are_observed_but_never_imported(self):
        a=self.workspace()
        b=self.workspace(['other.py'])
        b.observe(force=True)
        b.mark_reviewed(b.signature)
        (a.cwd/'app.py').write_text('unaccepted draft\n')
        self.assertTrue(b.observe(force=True))
        self.assertTrue(b.needs_review)
        self.assertIn('app.py',b.current['peers'][0]['unaccepted_changes']['files'])
        b.sync()
        self.assertEqual((b.cwd/'app.py').read_text(),'original\n')

    def test_new_source_commit_merges_without_losing_worker_draft_or_untracked(self):
        a=self.workspace()
        (a.cwd/'app.py').write_text('worker draft\n')
        (a.cwd/'notes.txt').write_text('keep me')
        commit=self.commit(self.source,'shared.py')
        a.sync()
        self.assertFalse(a.sync_errors)
        self.assertEqual(git(a.cwd,'merge-base','HEAD',commit),commit)
        self.assertEqual((a.cwd/'app.py').read_text(),'worker draft\n')
        self.assertEqual((a.cwd/'notes.txt').read_text(),'keep me')
        a.mark_reviewed(a.signature)
        self.assertFalse(ProjectWorkspace.open(a.cwd,a.run).needs_review)

    def test_conflict_preserves_index_and_work_and_reports_to_reviewer(self):
        a=self.workspace()
        self.commit(a.cwd,'app.py','task commit\n')
        (a.cwd/'other.py').write_text('staged human draft\n')
        git(a.cwd,'add','other.py')
        self.commit(self.source,'app.py','source conflict\n')
        before=file_snapshot(a.cwd)
        index=git(a.cwd,'ls-files','--stage','-v','-z')
        head=git(a.cwd,'rev-parse','HEAD')
        a.sync()
        self.assertTrue(a.context()['sync_errors'])
        self.assertEqual(file_snapshot(a.cwd),before)
        self.assertEqual(git(a.cwd,'ls-files','--stage','-v','-z'),index)
        self.assertEqual(git(a.cwd,'rev-parse','HEAD'),head)
        self.assertEqual(git(a.cwd,'ls-files','--unmerged'),'')

    def test_actual_merge_conflict_is_aborted_without_losing_work(self):
        a=self.workspace()
        self.commit(a.cwd,'app.py','task commit\n')
        self.commit(self.source,'app.py','source commit\n')
        (a.cwd/'notes.txt').write_text('untracked human notes')
        before=file_snapshot(a.cwd)
        index=git(a.cwd,'ls-files','--stage','-v','-z')
        a.sync()
        self.assertIn('app.py',' '.join(a.sync_errors))
        self.assertEqual(file_snapshot(a.cwd),before)
        self.assertEqual(git(a.cwd,'ls-files','--stage','-v','-z'),index)
        self.assertEqual(git(a.cwd,'rev-parse','--verify','MERGE_HEAD',check=False),'')

    def test_source_rewrite_is_reported_without_merging(self):
        a=self.workspace()
        commit=self.commit(self.source,'shared.py')
        a.sync()
        self.assertFalse(a.sync_errors)
        git(self.source,'update-ref',a.manifest['source_ref'],self.baseline,commit)
        a=ProjectWorkspace.open(a.cwd,a.run)
        a.sync()
        self.assertIn('rewritten',' '.join(a.sync_errors))
        self.assertEqual(git(a.cwd,'rev-parse','HEAD'),commit)

    def test_scope_check_includes_prior_turn_changes_and_rename_source(self):
        a=self.workspace()
        (a.cwd/'other.py').write_text('out of scope\n')
        self.assertIn('other.py',a.pending_scope_errors())
        git(a.cwd,'mv','shared.py','app2.py')
        self.assertIn('shared.py',a.pending_scope_errors())
        self.assertIn('app2.py',a.pending_scope_errors())

    def monitor(self,project,worker,reviewer,**options):
        return Supervisor(RunConfig('Original requirement',project.cwd,worker,reviewer=reviewer,
            workflow='review-first',git_history='required',run_dir=project.run,retry_delay_s=0,
            max_rounds=4,max_agent_calls=15,checks=['git diff --check'],**options),log=lambda _:None)

    def worker(self,project,name='app.py',count=1):
        return ScriptedProvider('worker',[{'verdict':_verdict('done',evidence=[name]),
                'touch':str(project.cwd/name)} for _ in range(count)])

    def reviewer(self,count=1):
        return SnapshotReviewer('reviewer',[{'verdict':{},'text':json.dumps(BRIEF)} for _ in range(count)]
                      +[{'verdict':_verdict('done',evidence=['app.py'])}])
