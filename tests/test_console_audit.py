import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from auto_monitor.directions import Directions
from auto_monitor.live import LiveOutput, public_events
from auto_monitor.providers import PreparedCommand, resolve_provider
from auto_monitor.storage import write_json
from auto_monitor.supervisor import Supervisor
from console.recovery import resume_arguments
from console.tasks import TaskStore
from tests.support import ScriptedProvider, _verdict


class ConsoleAuditTests(unittest.TestCase):
    def test_business_state_file_does_not_hide_nested_runs(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': tmp + '/standard'}):
            root = Path(tmp)
            custom = root / 'custom'
            run = custom / 'runs/actual-task'
            run.mkdir(parents=True)
            write_json(custom / 'state.json', {'last_project': 'business-cache'})
            write_json(run / 'state.json', {'cwd': str(root), 'status': 'stopped', 'rounds': []})
            (run / 'requirement.md').write_text('Actual task')
            (run / 'supervisor.lock').touch()
            store = TaskStore(root / 'data', root, [custom])
            tasks = store.overview()['tasks']
            self.assertEqual([task['run_dir'] for task in tasks], [str(run)])

    def test_corrupt_receipt_keeps_running_task_visible_and_controllable(self):
        import fcntl
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, {'AUTO_MONITER_STATE_DIR': tmp + '/standard'}):
            root = Path(tmp)
            run = root / '.auto-monitor/run'
            run.mkdir(parents=True)
            write_json(run / 'state.json', {'cwd': str(root), 'status': 'running', 'rounds': [], 'usage': {}})
            (run / 'requirement.md').write_text('Task with damaged receipt')
            Directions(run).append('Check error paths')
            write_json(run / 'direction-receipts.json', {'worker': ['invalid']})
            with (run / 'supervisor.lock').open('a') as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                store = TaskStore(root / 'data', root)
                task = store.overview()['tasks'][0]
                self.assertEqual(task['status'], 'running')
                self.assertIn('stop', task['actions'])
                self.assertTrue(task['direction_error'])
                self.assertFalse(task['can_direct'])
                stopped = store.action(task['id'], 'stop')
                self.assertEqual(stopped['control'], 'stop')


    def test_oversized_record_is_discarded_until_its_line_ends(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            output = LiveOutput(root, 'worker', 1, 'fixture')
            event = json.dumps({'type': 'response_item', 'payload': {'type': 'reasoning',
                                  'text': 'private-data-' * 30000}}).encode() + b'\n'
            for start in range(0, len(event), 65536):
                output.feed(0, event[start:start + 65536])
            output.feed(0, b'public progress after large record\n')
            output.close()
            contents = (root / 'live.jsonl').read_text()
            self.assertNotIn('private-data-', contents)
            self.assertIn('public progress after large record', contents)


if __name__ == '__main__':
    unittest.main()
