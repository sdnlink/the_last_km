"""User amendments have stable provenance without rewriting old requirements."""
import json
import tempfile
import unittest
from pathlib import Path

from auto_monitor.directions import Directions
from auto_monitor.supervisor import RunConfig, Supervisor
from console.tasks import TaskStore
from tests.support import ScriptedProvider, _verdict


class RequirementRevisionTests(unittest.TestCase):
    def test_legacy_amendments_form_stable_parent_linked_versions(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            messages = [{'id': 'a', 'text': 'Use Rust', 'at': 'earlier'},
                        {'id': 'b', 'text': 'Use PostgreSQL', 'at': 'later'}]
            raw = json.dumps({'version': 1, 'messages': messages})
            (run/'directions.json').write_text(raw)
            directions = Directions(run)
            revision = directions.revision('Original request\r\n')
            self.assertEqual(revision, Directions(run).revision('Original request\n'))
            self.assertEqual(revision['version'], 3)
            self.assertEqual(revision['amendments'][0]['parent_sha256'], revision['original_sha256'])
            self.assertEqual(revision['amendments'][1]['parent_sha256'], revision['amendments'][0]['sha256'])
            self.assertEqual(revision['sha256'], revision['amendments'][-1]['sha256'])
            self.assertEqual((run/'directions.json').read_text(), raw)
            altered = [messages[0], {**messages[1], 'text': 'Use a different database'}]
            self.assertNotEqual(revision['sha256'], directions.revision('Original request', altered)['sha256'])
            self.assertNotEqual(revision['sha256'], directions.revision('Original request', messages[::-1])['sha256'])

    def test_task_detail_exposes_latest_version_even_before_supervisor_consumes_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            store = TaskStore(root/'data', root)
            task = store.create({'title': 'Versioned', 'requirement': 'Use SQLite'})
            self.assertEqual(task['requirement_revision']['version'], 1)
            amended = store.add_direction(task['id'], {'text': 'Use PostgreSQL instead'})
            self.assertEqual(amended['requirement_revision']['version'], 2)
            self.assertEqual(amended['requirement'], 'Use SQLite')
            restored = TaskStore(root/'data', root).detail(task['id'])
            self.assertEqual(restored['requirement_revision'], amended['requirement_revision'])


if __name__ == '__main__':
    unittest.main()
