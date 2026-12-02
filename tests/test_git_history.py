import json
import re
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.git_history import GitHistory, GitHistoryError
from auto_monitor.review_impact import python_impact
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.workspace import evidence_paths, file_snapshot
from console.git_records import GitRecordError, read_git_record
from tests.support import ScriptedProvider, _verdict


def git(cwd, *args):
    return subprocess.run(['git', '-C', str(cwd), *args], check=True, capture_output=True).stdout


class GitProjectFixture(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.project = self.root / 'project'
        self.project.mkdir()
        self.run = self.root / 'run'
        self.run.mkdir()
        git(self.project, 'init', '-q')
        (self.project / 'app.py').write_text('original\n')
        git(self.project, 'add', '.')
        git(self.project, '-c', 'user.name=Test', '-c', 'user.email=test@localhost', 'commit', '-qm', 'original')

    def tearDown(self):
        self.temp.cleanup()


class GitHistoryTests(GitProjectFixture):
    def test_python_impact_reads_changed_symbols_and_calls_from_candidate(self):
        (self.project / 'app.py').write_text('def render():\n    return False\n')
        (self.project / 'test_app.py').write_text('from app import render\ndef test_render():\n    assert not render()\n')
        git(self.project, 'add', '.')
        base = git(self.project, 'write-tree').decode().strip()
        (self.project / 'app.py').write_text('def render():\n    return True\n')
        git(self.project, 'add', 'app.py')
        head = git(self.project, 'write-tree').decode().strip()
        (self.project / 'test_app.py').unlink()

        history = GitHistory.open(self.project, self.run)
        impact = python_impact(history.git, base, head)
        self.assertIn('app.py:1 render', impact)
        self.assertIn('test_app.py:3 test_render calls render', impact)

    def test_console_reads_immutable_git_object_and_preserves_worktree_and_index(self):
        history = GitHistory.open(self.project, self.run)
        (self.project / 'app.py').write_text('staged input\n')
        git(self.project, 'add', 'app.py')
        (self.project / 'app.py').write_text('unstaged input\n')
        record = history.record(1, 'worker', {'summary': 'committed conclusion'}, before=history.begin_round(1))
        (self.project / record['record']).write_text('tampered physical record')
        before = [git(self.project, *args) for args in [('rev-parse', 'HEAD'), ('show', ':app.py'), ('diff',)]]
        result = read_git_record(self.project, history.export(), record)
        self.assertEqual(result['content']['result']['summary'], 'committed conclusion')
        self.assertEqual(result['commit'], record['commit'])
        self.assertEqual(result['current_branch'], git(self.project, 'symbolic-ref', '--short', 'HEAD').decode().strip())
        self.assertIn(history.ref.rsplit('/', 1)[-1], result['log_command'])
        after = [git(self.project, *args) for args in [('rev-parse', 'HEAD'), ('show', ':app.py'), ('diff',)]]
        self.assertEqual(before, after)

    def test_console_rejects_foreign_commit_path_or_record_identity(self):
        history = GitHistory.open(self.project, self.run)
        record = history.record(1, 'worker', {}, before=history.begin_round(1))
        for override in ({'commit': git(self.project, 'rev-parse', 'HEAD').decode().strip()},
                         {'record': '../app.py'}, {'round': 2}, {'role': 'reviewer'}, {'commit': '--all'}):
            with self.subTest(override=override), self.assertRaises(GitRecordError):
                read_git_record(self.project, history.export(), {**record, **override})

    def test_dirty_baseline_and_real_index_are_preserved(self):
        (self.project / 'app.py').write_text('staged input\n')
        git(self.project, 'add', 'app.py')
        (self.project / 'app.py').write_text('unstaged input\n')
        original_head = git(self.project, 'rev-parse', 'HEAD')
        original_index = git(self.project, 'show', ':app.py')
        baseline = file_snapshot(self.project)
        history = GitHistory.open(self.project, self.run, 'required')
        before = history.begin_round(1)
        (self.project / 'app.py').write_text('worker implementation\n')
        worker = history.record(1, 'worker', {'status': 'continue', 'summary': 'first conclusion'}, before=before)
        diff = git(self.project, 'diff', before, worker['commit'], '--', 'app.py').decode()
        self.assertIn('-unstaged input', diff)
        self.assertIn('+worker implementation', diff)
        self.assertEqual(git(self.project, 'rev-parse', 'HEAD'), original_head)
        self.assertEqual(git(self.project, 'show', ':app.py'), original_index)
        self.assertEqual(worker['changed_files'], ['app.py'])
        self.assertEqual(evidence_paths(self.project, [worker['record']], baseline=baseline), [])
        data = json.loads(git(self.project, 'show', worker['commit'] + ':' + worker['record']))
        self.assertEqual(data['result']['summary'], 'first conclusion')
        review = history.record(1, 'reviewer', {'status': 'continue'}, before=worker['commit'])
        review_data = json.loads(git(self.project, 'show', review['commit'] + ':' + review['record']))
        self.assertEqual(review_data['reviewed_worker']['commit'], worker['commit'])

    def test_added_deleted_binary_and_symlink_changes_are_traced(self):
        history = GitHistory.open(self.project, self.run)
        before = history.begin_round(1)
        (self.project / 'app.py').unlink()
        (self.project / 'new [file].bin').write_bytes(b'\0\xffbinary')
        (self.project / 'link').symlink_to('new [file].bin')
        worker = history.record(1, 'worker', {'status': 'continue'}, before=before)
        self.assertEqual(set(worker['changed_files']), {'app.py', 'new [file].bin', 'link'})
        self.assertEqual(git(self.project, 'show', worker['commit'] + ':new [file].bin'), b'\0\xffbinary')
        self.assertIn(b'120000 blob', git(self.project, 'ls-tree', worker['commit'], 'link'))
        self.assertIn('deleted file', history.review_context())

    def test_unchanged_rounds_and_resume_keep_immutable_past_records(self):
        history = GitHistory.open(self.project, self.run)
        first = history.record(1, 'worker', {'status': 'continue', 'summary': 'original result'},
                               before=history.begin_round(1), raw='timeout detail')
        (self.project / first['record']).write_text('tampered physical record')
        restored = GitHistory.open(self.project, self.run)
        second = restored.record(2, 'worker', {'status': 'continue'}, before=restored.begin_round(2))
        self.assertNotEqual(first['commit'], second['commit'])
        self.assertEqual(second['changed_files'], [])
        old = json.loads(git(self.project, 'show', second['commit'] + ':' + first['record']))
        self.assertEqual(old['result']['summary'], 'original result')
        self.assertEqual(old['raw_conclusion'], 'timeout detail')
        with self.assertRaises(GitHistoryError):
            restored.record(1, 'worker', {}, before=restored.head)
        with self.assertRaises(GitHistoryError):
            GitHistory.open(self.project, self.run, 'off')
        git(self.project, 'update-ref', restored.ref, restored.initial)
        with self.assertRaises(GitHistoryError):
            restored.begin_round(3)

    def test_subdirectory_projects_keep_history_paths_and_scope(self):
        sub = self.project / 'sub [project]'
        sub.mkdir()
        (sub / 'feature.py').write_text('before\n')
        history = GitHistory.open(sub, self.run)
        before = history.begin_round(1)
        (sub / 'feature.py').write_text('after\n')
        (self.project / 'app.py').write_text('outside project\n')
        first = history.record(1, 'worker', {'status': 'continue'}, before=before)
        second = history.record(2, 'worker', {'status': 'continue'}, before=history.begin_round(2))
        self.assertEqual(first['changed_files'], ['feature.py'])
        prefix = sub.relative_to(self.project).as_posix() + '/'
        self.assertIn(b'"status": "continue"', git(self.project, 'show', second['commit'] + ':' + prefix + first['record']))
        self.assertNotIn(b'app.py', git(self.project, 'ls-tree', '-r', '--name-only', second['commit']))
        self.assertEqual(read_git_record(sub, history.export(), first)['content']['round'], 1)

    def test_unborn_repository_and_plain_project_modes(self):
        plain = self.root / 'plain'
        plain.mkdir()
        self.assertIsNone(GitHistory.open(plain, self.run))
        with self.assertRaises(GitHistoryError):
            GitHistory.open(plain, self.run, 'required')
        git(plain, 'init', '-q')
        history = GitHistory.open(plain, self.run)
        self.assertEqual(git(plain, 'rev-parse', history.ref).decode().strip(), history.initial)
        git(plain, 'update-ref', '-d', history.ref)
        with self.assertRaises(GitHistoryError):
            history.verify()

    def test_linked_worktree_has_independent_audit_and_original_head(self):
        linked = self.root / 'linked'
        git(self.project, 'worktree', 'add', '-qb', 'linked', str(linked))
        self.assertTrue((linked / '.git').is_file())
        head = git(linked, 'rev-parse', 'HEAD')
        history = GitHistory.open(linked, self.run)
        before = history.begin_round(1)
        (linked / 'app.py').write_text('linked implementation\n')
        record = history.record(1, 'worker', {'status': 'continue'}, before=before)
        self.assertEqual(record['changed_files'], ['app.py'])
        self.assertEqual(git(linked, 'rev-parse', 'HEAD'), head)
        self.assertEqual((self.project / 'app.py').read_text(), 'original\n')


class DiffReviewer(ScriptedProvider):
    def _command(self, session_id, prompt_file, read_only):
        prompt = prompt_file.read_text()
        match = re.search(r'Worker checkpoint: ([0-9a-f]{40,64})', prompt)
        if not match:
            raise AssertionError('Missing exact Git worker checkpoint')
        checkpoint = match.group(1)
        base = re.search(r'Round baseline: ([0-9a-f]{40,64})', prompt).group(1)
        cwd = Path(json.loads((prompt_file.parent / 'git-history.json').read_text())['project'])
        self.actual_diff = git(cwd, 'diff', base, checkpoint, '--', 'app.py').decode()
        self.scripts[0]['verdict']['evidence'].append('git diff checkpoint ' + checkpoint)
        return super()._command(session_id, prompt_file, read_only)


class GitSupervisorTests(GitProjectFixture):
    # Integration uses actual Git and local scripted processes; no model is called.


    def test_old_history_directory_keeps_run_identity_and_existing_records(self):
        run = self.project / 'run'
        run.mkdir()
        history = GitHistory.open(self.project, run)
        legacy = self.project / '.auto-moniter' / 'history' / history.key
        legacy.parent.mkdir(parents=True)
        history.directory.rename(legacy)
        restored = GitHistory.open(self.project, run)
        self.assertEqual(restored.directory, legacy)
        self.assertEqual(restored.ref, history.ref)
        self.assertEqual(restored.head, history.head)
