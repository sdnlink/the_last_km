"""Queued requests start after acceptance, never as amendments to the current work."""
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor import recovery_wait
from auto_monitor.requirement_queue import RequirementQueue
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor
from console.tasks import TaskError, TaskStore
from tests.test_requirement_follow_up import CitingReviewer
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict
from tests.support import FunctionWorker, task, plan, result, CHECK


class RequirementQueueTests(unittest.TestCase):


    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.run = self.root / 'run'
        self.queue = RequirementQueue(self.run)
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True)
        subprocess.run(['git', '-C', str(self.root), 'config', 'user.name', 'Fixture'], check=True)
        subprocess.run(['git', '-C', str(self.root), 'config', 'user.email', 'fixture@local'], check=True)
        (self.root / 'app.py').write_text('base\n')
        subprocess.run(['git', '-C', str(self.root), 'add', 'app.py'], check=True)
        subprocess.run(['git', '-C', str(self.root), 'commit', '-qm', 'base'], check=True)

    def monitor(self, worker, reviewer, resume=False, **extra):
        return Supervisor(RunConfig('' if resume else 'Implement current requirement only.', self.root,
            worker, reviewer=reviewer, workflow='auto' if resume else 'review-first', resume=resume,
            run_dir=self.run, git_history='required', checks=['test -f app.py'],
            max_rounds=10, retry_delay_s=0, **extra), log=lambda _: None)

    def reviewer(self, count):
        scripts = []
        for _ in range(count):
            scripts.extend([{'verdict': {}, 'text': json.dumps(BRIEF)},
                            {'verdict': _verdict('done', evidence=['app.py']), 'cite': True}])
        return CitingReviewer(scripts, self.root)

    def worker(self, count):
        return ScriptedProvider('worker', [{'verdict': _verdict('done', evidence=['app.py']),
                                           'touch': 'app.py'} for _ in range(count)])


    def test_active_or_completed_request_cannot_be_removed_or_used_as_insert_anchor(self):
        first = self.queue.append('ACTIVE')
        second = self.queue.append('WAITING')
        write_json(self.run / 'state.json', {'workflow': 'review-first', 'status': 'running',
                   'active_queued_requirement': first, 'requirement_cycles': []})
        for operation in (lambda: self.queue.remove(first['id']), lambda: self.queue.append('NEW', first['id'])):
            with self.assertRaises(ValueError):
                operation()
        self.queue.remove(second['id'])
        self.assertEqual(self.queue.snapshot()['waiting'], [])
        self.assertEqual(self.queue.snapshot()['active'], first)

    def test_invalid_content_and_finished_runs_are_rejected_without_overwriting_queue(self):
        self.queue.append('KEEP')
        path = self.run / 'requirement-queue.json'
        before = path.read_bytes()
        for text in ('', ' ', 'x' * 4001, None, 'bad\0value'):
            with self.subTest(text=str(text)[:20]), self.assertRaises(ValueError):
                self.queue.append(text)
            self.assertEqual(path.read_bytes(), before)
        write_json(self.run / 'state.json', {'status': 'done'})
        with self.assertRaises(ValueError):
            self.queue.append('TOO-LATE')
        self.assertEqual(path.read_bytes(), before)

    def test_console_appending_queue_does_not_resume_or_amend_current_work(self):
        with patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(self.root / 'state')}):
            store = TaskStore(self.root / 'data', self.root)
            task = store.create({'title': 'Task', 'requirement': 'CURRENT'})
            with patch.object(store, '_launch') as launch:
                first = store.queued_requirements(task['id'], {'text': 'LATER'})
                second = store.queued_requirements(task['id'], {'text': 'PRIORITY', 'position': 'first'})
                launch.assert_not_called()
            self.assertEqual([x['text'] for x in second['waiting']], ['PRIORITY', 'LATER'])
            self.assertEqual(store.detail(task['id'])['directions'], [])
            self.assertEqual(store.detail(task['id'])['requirement'], 'CURRENT')
            with self.assertRaises(TaskError):
                store.queued_requirements(task['id'], {'text': 'BAD', 'position': 'missing'})
            self.assertEqual(first['waiting'][0]['text'], 'LATER')

    def test_console_submission_can_request_merge_into_current_requirement(self):
        with patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': str(self.root / 'state')}):
            store = TaskStore(self.root / 'data', self.root)
            task = store.create({'title': 'Task', 'requirement': 'CURRENT'})
            with patch.object(store, '_launch') as launch:
                store.queued_requirements(task['id'], {'text': 'LATER'})
                view = store.queued_requirements(task['id'], {'text': 'MERGE', 'position': 'current'})
                launch.assert_not_called()
            self.assertEqual([item['text'] for item in view['waiting']], ['LATER'])
            self.assertEqual([(item['text'], item['planned']) for item in view['amendments']], [('MERGE', False)])


if __name__ == '__main__':
    unittest.main()
