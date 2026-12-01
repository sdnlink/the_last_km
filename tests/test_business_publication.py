"""Only reviewed code reaches the business branch; index and recovery stay safe."""
import json
import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.approved_history import ApprovedHistory
from auto_monitor.git_history import GitHistory, GitHistoryError
from auto_monitor.publication import publish, index_path, check_unborn_staging
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.workspace import workspace_fingerprint
from tests.test_review_first import BRIEF
from tests.test_supervisor import ScriptedProvider, _verdict


def git(root, *args):
    return subprocess.check_output(['git', '-C', str(root), *args]).decode().strip()


class UnbornPublicationTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name) / 'project'
        self.root.mkdir()
        self.run = Path(self.tmp.name) / 'run'
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True)
        (self.root / 'app.py').write_text('baseline\n')
        (self.root / 'other.py').write_text('other\n')

    def stage_baseline(self):
        subprocess.run(['git', '-C', str(self.root), 'add', 'app.py', 'other.py'], check=True)

    def commit_baseline(self):
        return git(self.root, '-c', 'user.name=Fixture', '-c', 'user.email=fixture@local',
                   'commit', '-qm', 'input baseline')

    def test_publication_replays_only_current_assignment_changes_in_shared_file(self):
        from auto_monitor.workspace import file_snapshot

        app = self.root / 'app.py'
        original = 'first = 1\n' + ''.join(f'# line {i}\n' for i in range(10)) + 'last = 1\n'
        app.write_text(original)
        self.stage_baseline()
        self.commit_baseline()
        previous_work = original.replace('first = 1', 'first = 2')
        app.write_text(previous_work)
        self.run.mkdir()
        history = ApprovedHistory(self.root, self.run)
        files = file_snapshot(self.root, ignore_dir=self.run)
        baseline = history.begin_round(1)
        app.write_text(previous_work.replace('last = 1', 'last = 2'))
        history.prepare_review(1, baseline, publication_paths=['app.py'])
        legacy = history.candidate['business_tree']
        self.assertIn('first = 2', git(self.root, 'show', legacy + ':app.py'))

        history = ApprovedHistory(self.root, self.run)
        history.refresh_assignment_preview(files)
        tree = history.candidate['business_tree']
        self.assertTrue(history.candidate['assignment_rebased'])
        self.assertEqual(git(self.root, 'show', tree + ':app.py'), original.replace('last = 1', 'last = 2').strip())
        self.assertEqual(app.read_text(), previous_work.replace('last = 1', 'last = 2'))

    def test_conflict_recovery_retains_candidate_and_only_applies_bound_resolution(self):
        from auto_monitor.publication_merge import RESOLUTION, resolution_key
        from auto_monitor.storage import write_json
        from auto_monitor.workspace import file_snapshot

        app = self.root / 'app.py'
        self.stage_baseline()
        self.commit_baseline()
        app.write_text('earlier draft\n')
        self.run.mkdir()
        history = ApprovedHistory(self.root, self.run)
        files = file_snapshot(self.root, ignore_dir=self.run)
        base = history.begin_round(1)
        app.write_text('candidate\n')
        history.prepare_review(1, base, publication_paths=['app.py'], assignment_files=files)

        history = ApprovedHistory(self.root, self.run)
        conflict = history.candidate['publication_conflict']
        self.assertEqual(conflict['paths'], ['app.py'])
        self.assertNotIn('business_tree', history.candidate)
        patch_text = 'diff --git a/app.py b/app.py\n--- a/app.py\n+++ b/app.py\n@@ -1 +1 @@\n-baseline\n+integrated\n'
        wrong_scope = patch_text.replace('app.py', 'other.py').replace('-baseline\n', '-other\n')
        write_json(self.run / RESOLUTION, {'binding': resolution_key(conflict), 'patch': wrong_scope})
        history.refresh_assignment_preview(files)
        self.assertIn('publication_conflict', history.candidate)

        write_json(self.run / RESOLUTION, {'binding': resolution_key(conflict), 'patch': patch_text, 'source': conflict})
        history.refresh_assignment_preview(files)
        self.assertNotIn('publication_conflict', history.candidate)
        self.assertEqual(git(self.root, 'show', history.candidate['business_tree'] + ':app.py'), 'integrated')
        self.assertEqual(git(self.root, 'show', 'HEAD:app.py'), 'baseline')
        self.assertEqual(app.read_text(), 'candidate\n')

        (self.root / 'other.py').write_text('new regression\n')
        history.prepare_review(2, history.begin_round(2), publication_paths=['app.py', 'other.py'],
                               assignment_files=files)
        tree = history.candidate['business_tree']
        self.assertEqual(git(self.root, 'show', tree + ':app.py'), 'integrated')
        self.assertEqual(git(self.root, 'show', tree + ':other.py'), 'new regression')

        app.write_text('another candidate\n')
        history.prepare_review(3, history.begin_round(3), publication_paths=['app.py', 'other.py'],
                               assignment_files=files)
        self.assertEqual(history.candidate['publication_conflict']['paths'], ['app.py'])

    def test_finds_assignment_baseline_older_than_one_hundred_work_snapshots(self):
        from auto_monitor.publication import assignment_baseline_tree
        from auto_monitor.workspace import file_snapshot

        self.stage_baseline()
        self.commit_baseline()
        app = self.root / 'app.py'
        app.write_text('approved assignment input\n')
        self.run.mkdir()
        history = ApprovedHistory(self.root, self.run)
        # The original task snapshot and business commit do not contain these bytes.
        app.write_text('saved assignment baseline\n')
        snapshot = file_snapshot(self.root, ignore_dir=self.run)
        original = history._tree()
        history.work_head = history.git('commit-tree', original, '-p', history.work_head,
                                       data=b'Assignment start\n').decode().strip()
        app.write_text('changed candidate\n')
        changed = history._tree()
        for index in range(101):
            history.work_head = history.git('commit-tree', changed, '-p', history.work_head,
                                           data=f'Candidate {index}\n'.encode()).decode().strip()
        self.assertEqual(assignment_baseline_tree(history, snapshot, ['app.py']), original)
        self.assertEqual(assignment_baseline_tree(history, snapshot, ['app.py'], saved_tree=original), original)

    def test_interrupted_publication_is_resumable_only_with_a_matching_submission(self):
        from auto_monitor.publication import BASELINE_ERROR, interrupted_baseline_publication

        worker = {'role': 'worker', 'task_id': 'DOCS', 'task_status': 'done', 'tree': 'a' * 64}
        state = {'status': 'failed', 'summary': 'GitHistoryError: ' + BASELINE_ERROR,
                 'git_history': {'approval_only': True, 'business_commits': True},
                 'function_tasks': {'current': {'id': 'DOCS'}}, 'tree': worker['tree'], 'rounds': [worker]}
        self.assertTrue(interrupted_baseline_publication(state))
        self.assertFalse(interrupted_baseline_publication({**state, 'tree': 'b' * 64}))
        self.assertFalse(interrupted_baseline_publication({**state, 'rounds': [{**worker, 'exit_code': 1}]}))
        self.assertFalse(interrupted_baseline_publication({**state, 'summary': 'GitHistoryError: Missing ref'}))

    def test_automatically_repairs_publication_and_runs_normal_acceptance(self):
        from tests.test_business_recovery import SnapshotReviewer
        from tests.test_function_dispatch import FunctionWorker, plan, result, task

        app = self.root / 'app.py'
        app.write_text('def parse_input():\n    return 0\n')
        self.stage_baseline()
        self.commit_baseline()
        app.write_text('def parse_input():\n    return 1\n')
        (self.root / 'view.html').write_text('<main>draft</main>\n')
        (self.root / 'unrelated.txt').write_text('out of scope\n')
        assignment = {**task('F1', 'app.py', scope='requirement'),
                      'criterion_ids': ['main:1', 'req:1:1', 'req:1:2'],
                      'edit_files': ['app.py', 'view.html']}
        worker = FunctionWorker('worker', [{**result('F1', 'done', status='done'), 'touch': str(app)}])
        repair = {'verdict': {'files': [{'path': 'app.py', 'content': None}]}}
        reviewer = SnapshotReviewer('reviewer', [plan(assignment), repair,
                                                 result('F1', 'accepted', status='done')])
        monitor = self.monitor(worker, reviewer, function_dispatch=True)
        monitor.config.checks = ["python3 -c 'from app import parse_input; assert parse_input() == 42'"]

        report = monitor.run()

        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(len(reviewer.calls), 3)
        self.assertTrue(reviewer.calls[1]['read_only'])
        self.assertIn('Watcher 请求解决发布冲突', reviewer.calls[1]['prompt'])
        self.assertEqual(reviewer.calls[2]['session_id'], '')
        self.assertNotIn('Watcher 请求解决发布冲突', reviewer.calls[2]['prompt'])
        self.assertIn('return 42', git(self.root, 'show', 'HEAD:app.py'))
        self.assertEqual(git(self.root, 'show', 'HEAD:view.html'), '<main>draft</main>')
        self.assertNotIn('unrelated.txt', git(self.root, 'ls-tree', '--name-only', 'HEAD'))
        state = json.loads((self.run / 'state.json').read_text())
        self.assertEqual(state['usage']['agent_calls'], 4)
        self.assertTrue((self.run / '001-reviewer-publication-repair-1.log').exists())
        self.assertTrue((self.run / '001-reviewer.log').exists())

    def monitor(self, worker=None, reviewer=None, **options):
        return Supervisor(RunConfig('task', self.root, worker or ScriptedProvider('worker', []),
            reviewer=reviewer or ScriptedProvider('reviewer', []), workflow='review-first',
            git_history='required', run_dir=self.run, retry_delay_s=0,
            max_rounds=3, checks=['test -f app.py'], **options), log=lambda _:None)

    def reviewer(self, planning=True):
        class Reviewer(ScriptedProvider):
            def _command(inner, session, prompt, read_only):
                match = re.search(r'Worker checkpoint: ([0-9a-f]{40,64})', prompt.read_text())
                if match:
                    inner.scripts[0]['verdict']['evidence'].append(match[1])
                return super()._command(session, prompt, read_only)
        return Reviewer('reviewer', ([{'verdict':{}, 'text':json.dumps(BRIEF)}] if planning else [])
                        + [{'verdict':_verdict('done', evidence=['app.py', 'new.py'])}])

    def test_staged_input_stops_before_any_agent_and_preserves_index_and_files(self):
        self.stage_baseline()
        index = self.root / '.git/index'
        original = index.read_bytes()
        worker = ScriptedProvider('worker', [])
        reviewer = ScriptedProvider('reviewer', [])
        result = self.monitor(worker, reviewer).run()
        self.assertEqual(result.status, 'action_required', result.summary)
        self.assertIn('no initial commit', result.summary)
        self.assertIn('2 staged source paths', result.summary)
        self.assertIn('app.py', result.summary)
        self.assertEqual(worker.calls, [])
        self.assertEqual(reviewer.calls, [])
        self.assertEqual(index.read_bytes(), original)
        self.assertEqual((self.root/'app.py').read_text(), 'baseline\n')
        self.assertEqual(git(self.root, 'for-each-ref', '--format=%(refname)', 'refs/heads'), '')
        self.assertEqual(json.loads((self.run/'state.json').read_text())['status'], 'action_required')
        self.assertEqual(json.loads((self.run/'report.json').read_text())['rounds'], 0)

    def test_first_commit_unblocks_same_run_and_preserves_untracked_candidate(self):
        self.stage_baseline()
        self.assertEqual(self.monitor().run().status, 'action_required')
        (self.root/'model.py').write_text('pending worker candidate\n')
        self.commit_baseline()
        baseline = git(self.root, 'rev-parse', 'HEAD')
        self.assertNotIn('model.py', git(self.root, 'ls-tree', '-r', '--name-only', 'HEAD'))
        worker = ScriptedProvider('worker', [{'verdict':_verdict('done', evidence=['app.py']), 'touch':'project/app.py'}])
        result = self.monitor(worker, self.reviewer(), resume=True).run()
        self.assertEqual(result.status, 'done', result.summary)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD^'), baseline)
        self.assertEqual(git(self.root, 'show', 'HEAD:model.py'), 'pending worker candidate')
        self.assertIn('Prior completion, review and check results need revalidation', worker.calls[0]['prompt'])

    def test_existing_approved_candidate_revalidates_after_first_baseline_commit(self):
        self.stage_baseline()
        worker = ScriptedProvider('worker', [{'verdict':_verdict('done', evidence=['new.py']), 'touch':'project/new.py'}])
        # Reproduce a run started before the startup preflight was added.
        with patch('auto_monitor.supervisor.check_unborn_staging'):
            result = self.monitor(worker, self.reviewer()).run()
        self.assertEqual(result.status, 'action_required', result.summary)
        self.assertTrue((self.run/'approval-ready.json').exists())
        candidate = (self.root/'new.py').read_bytes()
        self.commit_baseline()
        baseline = git(self.root, 'rev-parse', 'HEAD')
        self.assertNotIn('new.py', git(self.root, 'ls-tree', '-r', '--name-only', 'HEAD'))
        fresh_worker = ScriptedProvider('worker', [{'verdict':_verdict('done', evidence=['new.py'])}])
        fresh_review = self.reviewer(planning=False)
        resumed = self.monitor(fresh_worker, fresh_review, resume=True).run()
        self.assertEqual(resumed.status, 'done', resumed.summary)
        self.assertEqual(len(fresh_worker.calls), 1)
        self.assertEqual(len(fresh_review.calls), 1)
        self.assertEqual((self.root/'new.py').read_bytes(), candidate)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD^'), baseline)
        self.assertIn('new.py', git(self.root, 'ls-tree', '-r', '--name-only', 'HEAD'))

    def test_subproject_does_not_block_or_consume_staged_sibling(self):
        self.stage_baseline()
        sub = self.root/'sub'
        sub.mkdir()
        (sub/'app.py').write_text('subproject\n')
        self.run.mkdir()
        history = ApprovedHistory(sub, self.run)
        original = index_path(history).read_bytes()
        check_unborn_staging(history)
        history.prepare_review(1, history.begin_round(1))
        publish(history, 1, _verdict('done'), _verdict('done'), '', '')
        self.assertEqual(git(self.root, 'diff', '--cached', '--name-only').splitlines(), ['app.py', 'other.py'])
        self.assertEqual(git(self.root, 'show', ':app.py'), 'baseline')
        self.assertEqual(git(self.root, 'ls-tree', '-r', '--name-only', 'HEAD'), 'sub/app.py')
        self.assertNotEqual(index_path(history).read_bytes(), original)


class BusinessPublicationTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True)
        (self.root / '.gitignore').write_text('.auto-monitor/\n')
        (self.root / 'app.py').write_text('baseline\n')
        (self.root / 'other.py').write_text('other\n')
        subprocess.run(['git', '-C', str(self.root), 'add', '.'], check=True)
        subprocess.run(['git', '-C', str(self.root), '-c', 'user.name=Fixture', '-c',
                        'user.email=fixture@local', 'commit', '-qm', 'initial'], check=True)
        self.before = git(self.root, 'rev-parse', 'HEAD')
        self.run = self.root / '.auto-monitor/runs/test'
        self.run.mkdir(parents=True)

    def history(self, project=None):
        history = ApprovedHistory(project or self.root, self.run)
        before = history.begin_round(1)
        (history.cwd / 'app.py').write_text('reviewed code\n')
        history.prepare_review(1, before)
        return history

    def submit(self, history, index=1):
        worker = _verdict('done', evidence=['app.py'])
        review = _verdict('done', evidence=['app.py', history.candidate['commit']])
        tree = workspace_fingerprint(history.cwd, ignore_dir=self.run)
        return publish(history, index, {**worker, 'tree': tree}, {**review, 'tree': tree},
                       json.dumps(worker), json.dumps(review))

    def test_code_is_published_to_current_branch_and_audit_remains_hidden(self):
        history = self.history()
        first, second = self.submit(history)
        after = git(self.root, 'rev-parse', 'HEAD')
        self.assertNotEqual(after, self.before)
        self.assertEqual(git(self.root, 'show', 'HEAD:app.py'), 'reviewed code')
        self.assertEqual(git(self.root, 'show', ':app.py'), 'reviewed code')
        self.assertNotIn('.auto-monitor', git(self.root, 'ls-tree', '-r', '--name-only', 'HEAD'))
        self.assertEqual(git(self.root, 'status', '--porcelain'), '')
        self.assertTrue(history.ref.startswith('refs/auto-moniter/'))
        self.assertNotIn('auto-moniter/', git(self.root, 'branch', '--format=%(refname)'))
        self.assertEqual(first['business_commit']['commit'], after)
        self.assertNotEqual(second['commit'], after)
        audit_files=git(self.root,'ls-tree','-r','--name-only',history.ref).splitlines()
        self.assertTrue(audit_files)
        self.assertTrue(all(name.startswith('.auto-monitor/history/') for name in audit_files))
        self.assertEqual(ApprovedHistory(self.root, self.run).business_head['commit'], after)
        self.assertEqual(self.submit(history), (first, second))
        self.assertEqual(git(self.root, 'rev-list', '--count', 'HEAD'), '2')

    def assert_lock_setup_failure(self, phase):
        history = self.history()
        path = index_path(history)
        lock = path.with_name(path.name+'.lock')
        original_index = path.read_bytes()
        real_write, real_fsync = os.write, os.fsync
        descriptors = []
        error = KeyboardInterrupt if phase == 'interrupt' else OSError
        def write(descriptor, data):
            if data.startswith(b'auto-moniter publication '):
                descriptors.append(descriptor)
                if phase in {'write', 'interrupt'}:
                    raise error('fixture index-lock setup failure')
            return real_write(descriptor, data)
        def fsync(descriptor):
            if descriptor in descriptors:
                raise error('fixture index-lock setup failure')
            return real_fsync(descriptor)
        with patch('auto_monitor.publication.os.write', side_effect=write), \
             patch('auto_monitor.publication.os.fsync', side_effect=fsync):
            with self.assertRaisesRegex(error, 'fixture index-lock setup failure'):
                self.submit(history)
        leaked = False
        for descriptor in descriptors:
            try:
                os.fstat(descriptor)
            except OSError:
                continue
            leaked = True
            os.close(descriptor)
        self.assertFalse(lock.exists(), 'failed setup stranded the Git index lock')
        self.assertFalse(leaked, 'failed setup leaked its file descriptor')
        self.assertEqual(path.read_bytes(), original_index)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), self.before)
        self.assertFalse((self.run/'publication.json').exists())
        self.submit(history)
        self.assertEqual(git(self.root, 'show', 'HEAD:app.py'), 'reviewed code')

    def test_index_lock_write_failure_is_rolled_back_before_retry(self):
        self.assert_lock_setup_failure('write')

    def test_index_lock_fsync_failure_is_rolled_back_before_retry(self):
        self.assert_lock_setup_failure('fsync')

    def test_interrupt_during_index_lock_setup_does_not_strand_the_lock(self):
        self.assert_lock_setup_failure('interrupt')

    def test_preparation_failure_does_not_remove_a_replacement_index_lock(self):
        history = self.history()
        path = index_path(history)
        lock = path.with_name(path.name+'.lock')
        original_index = path.read_bytes()
        def replaced(*_args):
            lock.unlink()
            lock.write_bytes(b'owned by another Git operation')
            raise OSError('fixture preparation failed after replacement')
        with patch('auto_monitor.publication.business_tree', side_effect=replaced):
            with self.assertRaisesRegex(OSError, 'fixture preparation failed'):
                self.submit(history)
        self.assertEqual(lock.read_bytes(), b'owned by another Git operation')
        self.assertEqual(path.read_bytes(), original_index)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), self.before)

    def test_unrelated_staged_file_is_preserved(self):
        history = self.history()
        # The reviewer did not inspect this later staging operation; it must not
        # be overwritten or silently included by the publication.
        (self.root / 'staged-only.txt').write_text('human staging\n')
        subprocess.run(['git', '-C', str(self.root), 'add', 'staged-only.txt'], check=True)
        # Scope is the immutable reviewed candidate, not a fresh working-tree add.
        self.submit(history)
        self.assertEqual(git(self.root, 'show', ':staged-only.txt'), 'human staging')
        self.assertEqual(git(self.root, 'diff', '--cached', '--name-only'), 'staged-only.txt')
        self.assertNotIn('staged-only.txt', git(self.root, 'ls-tree', '-r', '--name-only', 'HEAD'))

    def test_staged_overlap_blocks_publication_without_losing_index(self):
        history = self.history()
        (self.root / 'app.py').write_text('human staged content\n')
        subprocess.run(['git', '-C', str(self.root), 'add', 'app.py'], check=True)
        original = index_path(history).read_bytes()
        with self.assertRaisesRegex(GitHistoryError, 'overlap existing staged'):
            self.submit(history)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), self.before)
        self.assertEqual(index_path(history).read_bytes(), original)
        self.assertFalse(Path(str(index_path(history))+'.lock').exists())
        self.assertFalse(history.head)

    def test_subdirectory_publish_keeps_siblings_and_unrelated_staging(self):
        sub = self.root / 'sub'
        sub.mkdir()
        (sub/'app.py').write_text('sub baseline\n')
        subprocess.run(['git', '-C', str(self.root), 'add', 'sub'], check=True)
        subprocess.run(['git', '-C', str(self.root), '-c', 'user.name=Fixture', '-c',
                        'user.email=fixture@local', 'commit', '-qm', 'sub baseline'], check=True)
        history = self.history(sub)
        (self.root/'other.py').write_text('human outside staging\n')
        subprocess.run(['git', '-C', str(self.root), 'add', 'other.py'], check=True)
        self.submit(history)
        self.assertEqual(git(self.root, 'show', 'HEAD:other.py'), 'other')
        self.assertEqual(git(self.root, 'show', ':other.py'), 'human outside staging')
        self.assertEqual(git(self.root, 'show', 'HEAD:sub/app.py'), 'reviewed code')
        self.assertEqual(git(self.root, 'show', 'HEAD:app.py'), 'baseline')

    def test_ref_batch_failure_advances_neither_reference(self):
        history = self.history()
        original = history.git
        def fail(*args, **kwargs):
            if args[:2] == ('update-ref', '--stdin'):
                raise GitHistoryError('simulated transaction rejection')
            return original(*args, **kwargs)
        with patch.object(history, 'git', side_effect=fail):
            with self.assertRaisesRegex(GitHistoryError, 'transaction rejection'):
                self.submit(history)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), self.before)
        self.assertFalse(history.head)
        self.assertFalse((self.run/'publication.json').exists())
        self.assertEqual(git(self.root, 'status', '--porcelain'), 'M app.py')

    def test_interruption_after_ref_transaction_is_reconciled_idempotently(self):
        history = self.history()
        original = history.git
        def interrupt(*args, **kwargs):
            value = original(*args, **kwargs)
            if args[:2] == ('update-ref', '--stdin'):
                raise OSError('interrupted after atomic ref update')
            return value
        with patch.object(history, 'git', side_effect=interrupt):
            with self.assertRaisesRegex(OSError, 'interrupted'):
                self.submit(history)
        restored = ApprovedHistory(self.root, self.run)
        self.assertEqual(git(self.root, 'show', ':app.py'), 'reviewed code')
        self.assertEqual(restored.business_head['commit'], git(self.root, 'rev-parse', 'HEAD'))
        self.submit(restored)
        self.assertEqual(git(self.root, 'rev-list', '--count', 'HEAD'), '2')

    def test_full_gate_never_publishes_before_checks_and_approved_result_can_resume(self):
        run = self.root / 'run'
        worker = ScriptedProvider('worker', [{'verdict':_verdict('done', evidence=['app.py']), 'touch':'app.py'}])
        owner = self
        class Reviewer(ScriptedProvider):
            def _command(inner, session, prompt, read_only):
                if inner.calls:
                    owner.assertEqual(git(owner.root,'rev-parse','HEAD'),owner.before)
                    inner.scripts[0]['verdict']['evidence'].append(re.search(r'Worker checkpoint: ([0-9a-f]{40,64})',prompt.read_text()).group(1))
                return super()._command(session,prompt,read_only)
        reviewer = Reviewer('reviewer',[{'verdict':{},'text':json.dumps(BRIEF)}, {'verdict':_verdict('done',evidence=['app.py'])}])
        monitor = Supervisor(RunConfig('task',self.root,worker,reviewer=reviewer,workflow='review-first',
            git_history='required',run_dir=run,max_rounds=1,retry_delay_s=0,checks=['test -f app.py']),log=lambda _:None)
        original = monitor._commit_approved
        def stop_after_publish(*args):
            value = original(*args)
            raise OSError('crash after durable publication but before module bookkeeping')
        with patch.object(monitor,'_commit_approved',side_effect=stop_after_publish):
            result = monitor.run()
        self.assertEqual(result.status,'failed')
        # A failed monitor remains a historical failure; simulate a recoverable
        # process exit, keeping the exact immutable approval and source state.
        state=json.loads((run/'state.json').read_text());state['status']='running'
        (run/'state.json').write_text(json.dumps(state))
        no_worker=ScriptedProvider('worker',[]);no_reviewer=ScriptedProvider('reviewer',[])
        report=Supervisor(RunConfig('',self.root,no_worker,reviewer=no_reviewer,workflow='auto',
            git_history='required',run_dir=run,resume=True,max_rounds=1,retry_delay_s=0),log=lambda _:None).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(no_worker.calls,[]);self.assertEqual(no_reviewer.calls,[])
        self.assertEqual(git(self.root,'rev-list','--count','HEAD'),'2')

    def test_staged_conflict_resume_reuses_approved_candidate_without_agents(self):
        (self.root/'app.py').write_text('human staged draft\n')
        subprocess.run(['git','-C',str(self.root),'add','app.py'],check=True)
        run=self.root/'run'
        worker=ScriptedProvider('worker',[{'verdict':_verdict('done',evidence=['app.py']),'touch':'app.py'}])
        class Reviewer(ScriptedProvider):
            def _command(inner,session,prompt,read_only):
                if inner.calls:
                    inner.scripts[0]['verdict']['evidence'].append(re.search(r'Worker checkpoint: ([0-9a-f]{40,64})',prompt.read_text()).group(1))
                return super()._command(session,prompt,read_only)
        reviewer=Reviewer('reviewer',[{'verdict':{},'text':json.dumps(BRIEF)}, {'verdict':_verdict('done',evidence=['app.py'])}])
        config=RunConfig('task',self.root,worker,reviewer=reviewer,workflow='review-first',
            git_history='required',run_dir=run,max_rounds=1,retry_delay_s=0,checks=['test -f app.py'])
        failed=Supervisor(config,log=lambda _:None).run()
        self.assertEqual(failed.status,'action_required')
        self.assertEqual(git(self.root,'show',':app.py'),'human staged draft')
        subprocess.run(['git','-C',str(self.root),'reset','-q','HEAD','--','app.py'],check=True)
        no_worker=ScriptedProvider('worker',[]);no_reviewer=ScriptedProvider('reviewer',[])
        resumed=Supervisor(RunConfig('',self.root,no_worker,reviewer=no_reviewer,workflow='auto',
            git_history='required',run_dir=run,resume=True,max_rounds=1,retry_delay_s=0),log=lambda _:None).run()
        self.assertEqual(resumed.status,'done',resumed.summary)
        self.assertEqual(no_worker.calls,[]);self.assertEqual(no_reviewer.calls,[])
        self.assertEqual(git(self.root,'show','HEAD:app.py'),'changed')

    def test_unapproved_candidate_survives_gc_without_becoming_a_branch(self):
        history=self.history()
        candidate=history.candidate['commit']
        subprocess.run(['git','-C',str(self.root),'reflog','expire','--expire=now','--all'],check=True)
        subprocess.run(['git','-C',str(self.root),'gc','--prune=now'],check=True,capture_output=True)
        restored=ApprovedHistory(self.root,self.run)
        self.assertEqual(restored.candidate['commit'],candidate)
        self.assertEqual(git(self.root,'show',candidate+':app.py'),'reviewed code')
        self.assertNotIn('auto-moniter',git(self.root,'branch','--format=%(refname)'))
        self.assertFalse(restored.head)

    def test_second_module_keeps_prior_committed_evidence_and_publishes_next_delta(self):
        from tests.test_modules import outcome,PLAN
        run=self.root/'run'
        worker=ScriptedProvider('worker',[
            {'verdict':outcome(['A'],plan=PLAN),'touch':'app.py'},
            {'verdict':outcome(['B'],'requirement')}])
        class Reviewer(ScriptedProvider):
            def _command(inner,session,prompt,read_only):
                if inner.calls:
                    inner.scripts[0]['verdict']['evidence'].append(re.search(r'Worker checkpoint: ([0-9a-f]{40,64})',prompt.read_text()).group(1))
                return super()._command(session,prompt,read_only)
        reviewer=Reviewer('reviewer',[{'verdict':{},'text':json.dumps(BRIEF)},
            {'verdict':outcome(['A'])},{'verdict':outcome(['B'],'requirement')}])
        report=Supervisor(RunConfig('task',self.root,worker,reviewer=reviewer,workflow='review-first',
            git_history='required',run_dir=run,max_rounds=2,retry_delay_s=0,checks=['test -f app.py']),log=lambda _:None).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),2)
        self.assertEqual(git(self.root,'diff','HEAD','--name-only'),'')
        state=json.loads((run/'state.json').read_text())
        self.assertTrue(all(v['status']=='accepted' for v in state['modules']))
        self.assertEqual(git(self.root,'rev-list','--count','HEAD'),'2')

    def test_web_resume_accepts_durable_approved_head_ahead_of_state(self):
        from console.recovery import resume_arguments
        from auto_monitor.providers import resolve_provider
        from types import SimpleNamespace
        history=self.history()
        prior=history.export()
        config=RunConfig('',self.root,resolve_provider('codex'),reviewer=resolve_provider('codex'))
        state={'cwd':str(self.root),'workflow':'review-first','checks':[],
               'provider_config':Supervisor._provider_config(SimpleNamespace(config=config)),
               'git_history':prior}
        self.submit(history)
        args=['run','--workflow','review-first','--cwd',str(self.root),'--run-dir',str(self.run),
              '--provider','codex','--reviewer','codex']
        self.assertIn('--resume',resume_arguments({'argv':args},self.run,state))
        subprocess.run(['git','-C',str(self.root),'-c','user.name=Fixture','-c','user.email=f@local',
                        'commit','--allow-empty','-qm','external unapproved change'],check=True)
        self.assertIn('--resume',resume_arguments({'argv':args},self.run,state))

    def test_archive_removes_temporary_candidate_ref_but_preserves_business_code(self):
        from auto_monitor.git_maintenance import maintenance, restore
        from console.git_records import read_git_record
        history=self.history();first,second=self.submit(history)
        state={'cwd':str(self.root),'state_version':1,'status':'done','git_history':history.export()}
        (self.run/'state.json').write_text(json.dumps(state));(self.run/'report.json').write_text(json.dumps({
            'status':'done','rounds':1,'summary':'fixture','stop_reason':'done','git_history':history.export()}))
        (self.run/'supervisor.lock').touch()
        code=git(self.root,'rev-parse','HEAD')
        result=maintenance(self.root,runs_dirs=[self.run.parent],operation='cleanup',
            older_than=0,keep_runs=0,apply=True)
        self.assertEqual(result['errors'],[])
        self.assertEqual(git(self.root,'rev-parse','HEAD'),code)
        self.assertEqual(git(self.root,'show','HEAD:app.py'),'reviewed code')
        self.assertFalse(history.git('rev-parse','--verify',history.work_ref,check=False))
        restore(self.root,self.run)
        shown=read_git_record(self.root,json.loads((self.run/'git-history.json').read_text()),second)
        self.assertEqual(shown['commit'],second['commit'])

    def test_later_round_deletes_file_created_by_previous_approved_round(self):
        history=ApprovedHistory(self.root,self.run)
        before=history.begin_round(1)
        (self.root/'new.py').write_text('temporary capability\n')
        history.prepare_review(1,before)
        self.submit(history)
        self.assertEqual(git(self.root,'show','HEAD:new.py'),'temporary capability')
        before=history.begin_round(2)
        (self.root/'new.py').unlink()
        history.prepare_review(2,before)
        self.submit(history,2)
        self.assertNotIn('new.py',git(self.root,'ls-tree','-r','--name-only','HEAD').splitlines())
        self.assertEqual(git(self.root,'status','--porcelain'),'')

    def test_file_directory_transitions_publish_exact_candidate(self):
        history=ApprovedHistory(self.root,self.run)
        before=history.begin_round(1)
        (self.root/'app.py').unlink();(self.root/'app.py').mkdir()
        (self.root/'app.py/child.py').write_text('nested source\n')
        history.prepare_review(1,before)
        self.submit(history)
        self.assertEqual(git(self.root,'show','HEAD:app.py/child.py'),'nested source')
        before=history.begin_round(2)
        (self.root/'app.py/child.py').unlink();(self.root/'app.py').rmdir()
        (self.root/'app.py').write_text('back to file\n')
        history.prepare_review(2,before)
        self.submit(history,2)
        self.assertEqual(git(self.root,'show','HEAD:app.py'),'back to file')
        self.assertEqual(git(self.root,'status','--porcelain'),'')

    def test_round_checkpoint_interrupted_after_work_ref_update_recovers(self):
        history=ApprovedHistory(self.root,self.run)
        before=history.begin_round(1)
        (self.root/'app.py').write_text('review candidate survives interruption\n')
        original=history._save
        def crash_before_save():
            raise OSError('interrupted before work checkpoint save')
        with patch.object(history,'_save',side_effect=crash_before_save):
            with self.assertRaisesRegex(OSError,'interrupted before work'):
                history.prepare_review(1,before)
        restored=ApprovedHistory(self.root,self.run)
        self.assertEqual(restored.candidate['round'],1)
        self.assertEqual(git(self.root,'show',restored.candidate['commit']+':app.py'),
                         'review candidate survives interruption')
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), self.before)

    def test_creation_interrupted_after_work_ref_creation_recovers(self):
        def crash_before_save(obj):
            raise OSError('interrupted initial checkpoint save')
        with patch.object(ApprovedHistory,'_save',crash_before_save):
            with self.assertRaisesRegex(OSError,'interrupted initial'):
                ApprovedHistory(self.root,self.run)
        restored=ApprovedHistory(self.root,self.run)
        self.assertTrue(restored.work_head)
        self.assertEqual(git(self.root,'show',restored.initial+':app.py'),'baseline')
        self.assertEqual(git(self.root,'rev-parse','HEAD'),self.before)

    def test_interrupted_partial_index_write_recovers_without_losing_staging(self):
        history=self.history()
        (self.root/'human.txt').write_text('keep staged\n')
        subprocess.run(['git','-C',str(self.root),'add','human.txt'],check=True)
        sync=os.fsync
        interrupted=False
        def partial_sync(fd):
            nonlocal interrupted
            target=Path(os.readlink('/proc/self/fd/'+str(fd)))
            if not interrupted and target==Path(str(index_path(history))+'.lock') and (self.run/'publication-index.next').exists():
                interrupted=True
                os.ftruncate(fd,17)
                sync(fd)
                raise OSError('interrupted in partial Git index write')
            return sync(fd)
        with patch('auto_monitor.publication.os.fsync',side_effect=partial_sync):
            with self.assertRaisesRegex(OSError,'partial Git index'):
                self.submit(history)
        restored=ApprovedHistory(self.root,self.run)
        self.assertEqual(git(self.root,'show',':app.py'),'reviewed code')
        self.assertEqual(git(self.root,'show',':human.txt'),'keep staged')
        self.assertEqual(git(self.root,'diff','--cached','--name-only'),'human.txt')
        self.assertFalse((self.run/'publication.json').exists())
        self.assertEqual(restored.business_head['commit'],git(self.root,'rev-parse','HEAD'))

    def test_checkpoint_recovery_refuses_external_work_ref_change(self):
        history=ApprovedHistory(self.root,self.run)
        before=history.begin_round(1)
        (self.root/'app.py').write_text('pending candidate\n')
        with patch.object(history,'_save',side_effect=OSError('interrupt checkpoint')):
            with self.assertRaises(OSError):
                history.prepare_review(1,before)
        history.git('update-ref',history.work_ref,self.before)
        with self.assertRaisesRegex(GitHistoryError,'changed externally'):
            ApprovedHistory(self.root,self.run)
        self.assertEqual(git(self.root,'rev-parse',history.work_ref),self.before)
        self.assertTrue((self.run/'work-checkpoint.json').is_file())

    def test_preexisting_unstaged_deletion_is_included_in_reviewed_publication(self):
        (self.root/'other.py').unlink()
        history=self.history()
        self.submit(history)
        self.assertNotIn('other.py',git(self.root,'ls-tree','-r','--name-only','HEAD').splitlines())
        self.assertEqual(git(self.root,'status','--porcelain'),'')

    def test_subproject_preexisting_deletion_preserves_sibling_and_excluded_files(self):
        sub=self.root/'sub';sub.mkdir()
        (sub/'app.py').write_text('before\n');(sub/'old.py').write_text('to remove\n')
        (sub/'build').mkdir();(sub/'build/retained.txt').write_text('tracked excluded file\n')
        subprocess.run(['git','-C',str(self.root),'add','sub'],check=True)
        subprocess.run(['git','-C',str(self.root),'-c','user.name=Fixture','-c','user.email=f@local',
                        'commit','-qm','subproject inputs'],check=True)
        (sub/'old.py').unlink()
        history=self.history(sub)
        self.submit(history)
        paths=git(self.root,'ls-tree','-r','--name-only','HEAD').splitlines()
        self.assertNotIn('sub/old.py',paths)
        self.assertIn('other.py',paths)
        self.assertIn('sub/build/retained.txt',paths)
