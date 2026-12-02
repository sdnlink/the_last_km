"""New branch input must continue work while invalidating old approval and checks."""
import json
import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.approved_history import ApprovedHistory
from auto_monitor.git_history import GitHistoryError
from auto_monitor.quality import Quality
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.workspace import file_snapshot
from auto_monitor.business_recovery import update_baseline
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict


class SnapshotReviewer(ScriptedProvider):
    def _command(self, session, prompt, read_only):
        match = re.search(r'Worker checkpoint: ([0-9a-f]{40,64})', prompt.read_text())
        if match:
            self.scripts[0]['verdict']['evidence'].append(match[1])
        return super()._command(session, prompt, read_only)


class BusinessRecoveryTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.project = self.root/'project'
        self.project.mkdir()
        self.run = self.root/'run'
        self.run.mkdir()
        self.git('init', '-q')
        (self.project/'app.py').write_text('original\n')
        (self.project/'.gitignore').write_text('.auto-monitor/\n')
        (self.project/'.github/workflows').mkdir(parents=True)
        (self.project/'.github/workflows/check.yml').write_text('original check\n')
        self.git('add', '.')
        self.commit('original')
        self.original = self.git('rev-parse', 'HEAD')

    def git(self, *args):
        return subprocess.check_output(['git', '-C', str(self.project), *args]).decode().strip()

    def commit(self, message):
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@local', 'commit', '--allow-empty', '-qm', message)
        return self.git('rev-parse', 'HEAD')

    def external(self, name='external.py', content='external input\n'):
        (self.project/name).write_text(content)
        self.git('add', '--', name)
        return self.commit('external input')

    def rewrite(self, commit, *parents, tree=None):
        argv = ['-c', 'user.name=New Author', '-c', 'user.email=new@local', 'commit-tree',
                tree or self.git('show', '-s', '--format=%T', commit)]
        for parent in parents:
            argv.extend(('-p', parent))
        return self.git(*argv, '-m', 'Rewritten metadata')

    def monitor(self, worker, reviewer, **options):
        return Supervisor(RunConfig('Original requirement', self.project, worker, reviewer=reviewer,
            workflow='review-first', git_history='required', run_dir=self.run, retry_delay_s=0,
            quality_policy={'protect_tests':True}, max_rounds=5, max_agent_calls=12,
            checks=['git diff --check'], **options), log=lambda _:None)

    def pause_before_work(self):
        monitor = self.monitor(ScriptedProvider('worker', []), ScriptedProvider('reviewer', []))
        monitor.request_stop()
        self.assertEqual(monitor.run().status, 'stopped')
        return json.loads((self.run/'state.json').read_text())

    def delivery(self, **options):
        worker = ScriptedProvider('worker', [{'verdict':_verdict('done', evidence=['app.py']), 'touch':'project/app.py'}])
        reviewer = SnapshotReviewer('reviewer', [{'verdict':{}, 'text':json.dumps(BRIEF)},
            {'verdict':_verdict('done', evidence=['app.py'])}])
        return self.monitor(worker, reviewer, **options), worker, reviewer


    def test_branch_switch_and_rewritten_history_are_rejected_without_changing_history(self):
        history = ApprovedHistory(self.project, self.run)
        before = (self.run/'git-history.json').read_bytes()
        self.git('checkout', '-qb', 'another')
        with self.assertRaisesRegex(GitHistoryError, 'branch changed'):
            history.reconcile_business_head()
        self.assertEqual((self.run/'git-history.json').read_bytes(), before)
        self.git('checkout', '-q', history.business_head['ref'].removeprefix('refs/heads/'))
        (self.project/'app.py').write_text('different source\n')
        self.git('add', 'app.py')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=f@local', 'commit', '--amend', '-qm', 'rewrite')
        with self.assertRaisesRegex(GitHistoryError, 'history was rewritten'):
            history.reconcile_business_head()
        self.assertEqual((self.run/'git-history.json').read_bytes(), before)

    def test_same_tip_tree_does_not_allow_different_parent_content(self):
        old_head = self.external()
        history = ApprovedHistory(self.project, self.run)
        saved = history.state_path.read_bytes()
        # Preserve the old tip's code but substitute a different root tree.
        different_root = self.rewrite(self.original, tree=self.git('show', '-s', '--format=%T', old_head))
        unrelated = self.rewrite(old_head, different_root)
        self.git('update-ref', 'HEAD', unrelated, old_head)
        with self.assertRaisesRegex(GitHistoryError, 'history was rewritten'):
            history.reconcile_business_head()
        self.assertEqual(history.state_path.read_bytes(), saved)

    def test_task_ref_tampering_remains_an_error(self):
        history = ApprovedHistory(self.project, self.run)
        self.external()
        self.git('update-ref', history.work_ref, self.git('rev-parse', 'HEAD'))
        with self.assertRaisesRegex(GitHistoryError, 'Task work ref changed'):
            history.reconcile_business_head()

    def test_new_and_deleted_committed_acceptance_assets_follow_the_current_commit(self):
        history = ApprovedHistory(self.project, self.run)
        baseline = file_snapshot(self.project)
        (self.project/'.github/workflows/check.yml').unlink()
        (self.project/'test_new.py').write_text('new committed check\n')
        self.git('add', '--', '.github/workflows/check.yml', 'test_new.py')
        self.commit('replace check')
        before = dict(history.business_head)
        history.reconcile_business_head()
        current = file_snapshot(self.project)
        result = update_baseline(history, Quality({'protect_tests':True}, baseline), before, current)
        self.assertNotIn(str(self.project/'.github/workflows/check.yml'), result)
        self.assertEqual(result[str(self.project/'test_new.py')], current[str(self.project/'test_new.py')])


    def test_unmerged_paths_are_not_adopted(self):
        history = ApprovedHistory(self.project, self.run)
        self.external()
        blob = self.git('rev-parse', 'HEAD:app.py')
        subprocess.run(['git', '-C', str(self.project), 'update-index', '--index-info'],
            input=f'0 {"0"*40}\tapp.py\n100644 {blob} 1\tapp.py\n100644 {blob} 2\tapp.py\n100644 {blob} 3\tapp.py\n',
            text=True, check=True)
        with self.assertRaisesRegex(GitHistoryError, 'unresolved merge conflicts'):
            history.reconcile_business_head()
