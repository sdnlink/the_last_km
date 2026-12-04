import json
import os
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor import runtime_cleanup
from auto_monitor.project_workspace import create, git
from auto_monitor.storage import write_json
from auto_monitor.worker_artifacts import directory, readable_directory
from console.protocol_view import read_artifact


class RuntimeCleanupTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        environment = patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(self.root / 'state')})
        environment.start()
        self.addCleanup(environment.stop)
        self.cwd = self.root / 'project'
        self.cwd.mkdir()
        self.run = self.root / 'run'
        self.run.mkdir()
        self.artifacts = directory(self.cwd, self.run)
        self.artifacts.mkdir(parents=True)

    def cargo(self, path):
        path.mkdir(parents=True)
        (path / 'CACHEDIR.TAG').write_text('Signature: 8a477f597d28d172789f06886806bc55\n')
        debug = path / 'debug'
        debug.mkdir()
        (debug / 'binary').write_bytes(b'build' * 1000)
        return path

    def test_round_cleanup_reclaims_builds_and_temporary_data_preserving_declared_evidence(self):
        old = self.artifacts / '1'
        build = self.cargo(old / 'target')
        (old / 'stdout.log').write_text('actual result')
        database = old / 'tmp/database'
        database.mkdir(parents=True)
        (database / 'rows').write_text('required crash evidence')
        (old / 'tmp/discard').write_text('temporary')
        state = {'execution_root': str(self.artifacts / '2')}
        write_json(self.run / '001-worker-execution.json', {'round': 1, 'report': {
            'execution_results': [{'stdout': 'stdout.log', 'stderr': '',
                                   'artifacts': [str(database), str(build / 'debug/binary')]}]}})
        active = self.cargo(self.artifacts / '2/target')
        disposable = self.cargo(old / 'other-target')
        outside = self.root / 'outside'
        outside.mkdir()
        (outside / 'keep').write_text('external')
        (old / 'linked-target').symlink_to(outside, target_is_directory=True)
        plan = runtime_cleanup.cleanup(self.cwd, self.run, state)
        self.assertGreater(plan['bytes'], 0)
        self.assertTrue(disposable.exists())
        runtime_cleanup.cleanup(self.cwd, self.run, state, apply=True)
        self.assertFalse(disposable.exists())
        self.assertTrue(active.exists())
        self.assertTrue((build / 'debug/binary').exists())
        self.assertTrue((database / 'rows').exists())
        self.assertFalse((old / 'tmp/discard').exists())
        self.assertEqual((old / 'stdout.log').read_text(), 'actual result')
        self.assertTrue((outside / 'keep').exists())
        self.assertFalse(runtime_cleanup.cleanup(self.cwd, self.run, state, apply=True)['removed'])

    def completed(self):
        git(self.cwd, 'init', '-q')
        git(self.cwd, 'config', 'user.name', 'Test')
        git(self.cwd, 'config', 'user.email', 'test@local')
        (self.cwd / 'app.py').write_text('initial')
        (self.cwd / '.gitignore').write_text('.worker-execution/\n.auto-monitor/\n')
        git(self.cwd, 'add', '.')
        git(self.cwd, 'commit', '-qm', '初始版本')
        manifest = create(self.cwd, self.run, 'b' * 32, 'cleanup', [], [], [])
        checkout = Path(manifest['cwd'])
        (checkout / 'app.py').write_text('delivered')
        git(checkout, 'commit', '-qam', '完成修改')
        commit = git(checkout, 'rev-parse', 'HEAD')
        git(self.cwd, 'merge', '--ff-only', commit)
        (checkout / 'draft.txt').write_text('unrelated unfinished draft')
        root = directory(checkout, self.run)
        root.mkdir(parents=True)
        (root / '1').mkdir()
        (root / '1/output.txt').write_text('verified output')
        self.cargo(root / '1/target')
        write_json(self.run / '001-worker-execution.json', {'round': 1, 'report': {
            'execution_results': [{'stdout': str(root / '1/output.txt'), 'stderr': '', 'artifacts': []}]}})
        state = {'status': 'done', 'pipeline_mode': 'protocol', 'cwd': str(checkout), 'rounds': [],
                 'auto_merge_main': True, 'git_history': {'business_head': {'ref': manifest['branch'], 'commit': commit}}}
        write_json(self.run / 'state.json', state)
        write_json(self.run / 'report.json', {'status': 'done', 'rounds': 1, 'summary': '完成', 'stop_reason': 'done'})
        for name in ('guardian.lock', 'supervisor.lock'):
            (self.run / name).touch()
        return manifest, state, root, commit

    def test_shared_cache_survives_rounds_while_old_round_cache_is_removed(self):
        from auto_monitor.worker_cache import directory as cache_directory, mark_used
        cache=cache_directory(self.cwd,self.run)
        shared=self.cargo(cache/'target')
        obsolete=self.cargo(cache/'round-12')
        old=self.cargo(self.artifacts/'1/container-target')
        mark_used(self.cwd,self.run)
        state={'phase':'plan'}
        for _ in range(2):
            runtime_cleanup.cleanup(self.cwd,self.run,state,apply=True)
        self.assertTrue((shared/'debug/binary').exists())
        self.assertFalse(old.exists())
        self.assertFalse(obsolete.exists())
        runtime_cleanup.cleanup(self.cwd,self.run,state,apply=True,final=True)
        self.assertFalse(shared.exists())

    def test_shared_cache_expires_and_capacity_keeps_only_newest_target(self):
        import time
        from auto_monitor.worker_cache import directory as cache_directory
        cache=cache_directory(self.cwd,self.run)
        older=self.cargo(cache/'cargo-target')
        newest=self.cargo(cache/'container-target')
        now=time.time()
        os.utime(older,(now-100,now-100))
        os.utime(newest,(now,now))
        runtime_cleanup.cleanup(self.cwd,self.run,{'phase':'plan'},apply=True,
                                shared_cache_limit=runtime_cleanup._cache_bytes(newest)+1)
        self.assertFalse(older.exists())
        self.assertTrue(newest.exists())
        os.utime(newest,(now-90000,now-90000))
        runtime_cleanup.cleanup(self.cwd,self.run,{'phase':'plan'},apply=True)
        self.assertFalse(newest.exists())

    def test_cache_capacity_does_not_double_count_cargo_hardlinks(self):
        from auto_monitor.worker_cache import directory as cache_directory
        target=self.cargo(cache_directory(self.cwd,self.run)/'target')
        size=runtime_cleanup._cache_bytes(target)
        os.link(target/'debug/binary',target/'debug/binary-alias')
        self.assertEqual(runtime_cleanup._cache_bytes(target),size)
        runtime_cleanup.cleanup(self.cwd,self.run,{'phase':'plan'},apply=True,shared_cache_limit=size+1)
        self.assertTrue((target/'debug/binary').exists())

    def test_planning_reclaims_finished_execution_and_merge_builds(self):
        execution=self.artifacts/'1'
        merge=self.artifacts/'main-merge/evidence'
        old=self.cargo(execution/'container-target')
        old_merge=self.cargo(merge/'container-target')
        (merge/'stdout.log').write_text('real merge evidence')
        state={'phase':'plan','execution_root':str(merge),'worker_report_root':str(execution),
               'execution_source':str(execution),
               'main_merge':{'status':'merged','execution_root':str(merge)},
               'worker_report':{'execution_results':[{'stdout':str(merge/'stdout.log')}]}}
        runtime_cleanup.cleanup(self.cwd,self.run,state,apply=True)
        self.assertFalse(old.exists())
        self.assertFalse(old_merge.exists())
        self.assertEqual((merge/'stdout.log').read_text(),'real merge evidence')

    def test_round_directory_reference_does_not_reserve_nested_build_caches(self):
        old = self.artifacts/'1'
        build = self.cargo(old/'candidate/execution_cache')
        (build/'CACHEDIR.TAG').unlink()
        (build/'debug/deps').mkdir()
        (build/'debug/.fingerprint').mkdir()
        evidence = old/'stdout.log'
        evidence.write_text('actual output')
        keep = build/'debug/verified-binary'
        keep.write_bytes(b'accepted binary')
        active = self.cargo(self.artifacts/'2/target')
        write_json(self.run/'001-worker-execution.json', {'round':1,'report':{
            'execution_results':[{'artifacts':[str(old),str(keep)],'stdout':str(evidence)}]}})
        runtime_cleanup.cleanup(self.cwd,self.run,{'execution_root':str(active.parent)},apply=True)
        self.assertFalse((build/'debug/binary').exists())
        self.assertFalse((build/'debug/deps').exists())
        self.assertEqual(keep.read_bytes(),b'accepted binary')
        self.assertEqual(evidence.read_text(),'actual output')
        self.assertTrue((active/'debug/binary').exists())

    def test_auto_cleanup_runs_at_idle_round_boundary_and_keeps_shared_evidence(self):
        from types import SimpleNamespace
        old=self.artifacts/'1'
        cache=self.cargo(old/'target')
        write_json(self.run/'001-worker-execution.json',{'round':1,'report':{
            'execution_results':[{'artifacts':[str(old)]}]}})
        events=[]
        host=SimpleNamespace(_next_round=3,config=SimpleNamespace(cwd=self.cwd),run_dir=self.run,
                             _protocol_role_active=True,_event=lambda *args,**kwargs:events.append((args,kwargs)))
        state={'execution_root':str(self.artifacts/'2')}
        runtime_cleanup.maintain(host,state)
        self.assertTrue(cache.exists())
        host._protocol_role_active=False
        runtime_cleanup.maintain(host,state)
        self.assertFalse(cache.exists())
        self.assertTrue(events)
        self.assertTrue((self.run/'runtime-cleanup.json').is_file())

    def test_completed_worktree_is_removed_after_evidence_and_drafts_are_archived(self):
        manifest, state, root, commit = self.completed()
        cache = Path(manifest['target_root']) / 'execution_cache'
        self.cargo(cache)
        database = cache / 'debug/database'
        database.mkdir()
        (database / 'rows').write_text('persisted evidence')
        write_json(self.run / '002-worker-execution.json', {'round': 2, 'report': {
            'execution_results': [{'artifacts': [str(database)]}]}})
        nested = root / 'main-merge-test/source'
        git(self.cwd, 'worktree', 'add', '--detach', str(nested), commit)
        (root / 'main-merge-test/evidence').mkdir()
        output = root / 'main-merge-test/evidence/merged.txt'
        output.write_text('merge output')
        write_json(self.run / '001-main-merge.json', {'execution_root': str(output.parent),
            'worker_report': {'execution_results': [{'stdout': str(output), 'stderr': '', 'artifacts': []}]}})
        receipt = runtime_cleanup.completed_workspace(self.run)
        self.assertEqual(receipt['status'], 'removed')
        self.assertFalse(Path(manifest['target_root']).exists())
        self.assertEqual(git(self.cwd, 'rev-parse', manifest['branch']), commit)
        self.assertEqual(read_artifact(self.run, state, '1/output.txt'), b'verified output')
        self.assertEqual(read_artifact(self.run, state, 'main-merge-test/evidence/merged.txt'), b'merge output')
        self.assertEqual(readable_directory(state['cwd'], self.run), self.run / 'delivery-evidence')
        self.assertFalse((self.run / 'delivery-evidence/1/target').exists())
        with tarfile.open(receipt['source_archive']) as archive:
            self.assertEqual(archive.extractfile('draft.txt').read(), b'unrelated unfinished draft')
            self.assertTrue(archive.getmember('.git-index'))
            self.assertEqual(archive.extractfile('execution_cache/debug/database/rows').read(), b'persisted evidence')
            self.assertNotIn('execution_cache/debug/binary', archive.getnames())
        self.assertEqual(runtime_cleanup.completed_workspace(self.run), receipt)

    def test_completion_cleanup_waits_for_processes_and_required_merge(self):
        manifest, state, root, commit = self.completed()
        from auto_monitor.workspace import file_lock
        with file_lock(self.run / 'guardian.lock'):
            self.assertEqual(runtime_cleanup.completed_workspace(self.run), {})
        git(self.cwd, 'update-ref', manifest['source_ref'], manifest['source_commit'], commit)
        self.assertEqual(runtime_cleanup.completed_workspace(self.run), {})
        self.assertTrue(Path(manifest['target_root']).is_dir())
        self.assertTrue((root / '1/output.txt').exists())

    def test_archival_failure_preserves_worktree_and_drafts(self):
        manifest, state, root, commit = self.completed()
        with patch.object(runtime_cleanup.shutil, 'copytree', side_effect=OSError('disk full')):
            result = runtime_cleanup.finish_cleanup(self.run)
        self.assertEqual(result, {})
        self.assertTrue(Path(manifest['target_root']).is_dir())
        self.assertEqual((Path(manifest['target_root']) / 'draft.txt').read_text(), 'unrelated unfinished draft')

    def test_archival_retry_replaces_partial_archive_containing_symlinks(self):
        manifest, state, root, commit = self.completed()
        (root / '1/output-link').symlink_to('output.txt')
        with patch.object(runtime_cleanup.tarfile, 'open', side_effect=OSError('archive write failed')):
            self.assertEqual(runtime_cleanup.finish_cleanup(self.run), {})
        self.assertTrue(Path(manifest['target_root']).is_dir())
        receipt = runtime_cleanup.completed_workspace(self.run)
        self.assertEqual(receipt['status'], 'removed')
        self.assertTrue((self.run / 'delivery-evidence/1/output-link').is_symlink())
        self.assertEqual(read_artifact(self.run, state, '1/output.txt'), b'verified output')


if __name__ == '__main__':
    unittest.main()
