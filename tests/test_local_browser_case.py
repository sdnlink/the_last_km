"""Pinned local browser exports must preserve candidate and receipt identity."""

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor import browser_execution, field_handoff, local_browser_case
from auto_monitor.storage import write_json
from auto_monitor.workspace import workspace_fingerprint


class LocalBrowserCaseTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.workspace = self.root / 'project'
        self.workspace.mkdir()
        self.page = self.workspace / 'index.html'
        self.page.write_text('<title>Candidate</title>')
        self.git('init', '-q')
        self.git('add', '.')
        self.git('-c', 'user.name=Test', '-c', 'user.email=test@localhost', 'commit', '-qm', '测试输入')
        self.tree = self.git('rev-parse', 'HEAD^{tree}')
        self.data = self.root / 'console'
        self.run = self.data / 'runs' / 'original'
        self.run.mkdir(parents=True)
        self.binding = {'task_id': 'VERIFY', 'round': 1, 'tree': workspace_fingerprint(self.workspace),
                        'checks_digest': 'a' * 64}
        self.handoff = {'binding': self.binding, 'revision': 'b' * 32, 'items': [
            {'id': '1', 'kind': 'browser', 'title': '核对入口', 'owner': 'Chrome', 'evidence_needed': '记录标题'},
            {'id': '2', 'kind': 'browser', 'title': '核对刷新', 'owner': 'Chrome', 'evidence_needed': '记录刷新',
             'depends_on': ['1']},
        ]}
        write_json(self.run / field_handoff.FILE, self.handoff)
        write_json(self.run / 'state.json', {'status': 'action_required', 'cwd': str(self.workspace), 'rounds': [
            {'role': 'worker', 'index': 1, 'watcher_result': {'candidate_checks': {
                'passed': True, 'digest': self.binding['checks_digest'], 'context': {'publication_tree': self.tree}}}},
        ]})
        self.script = self.root / 'approved.mjs'
        self.script.write_text("""import {pathToFileURL} from 'node:url';
for (const id of ['1', '2']) console.log(JSON.stringify({id, result: 'test observation',
  entry: pathToFileURL(process.argv[2] + '/index.html').href,
  session: 'test-session', at: new Date().toISOString()}));
""")

    def git(self, *arguments):
        return subprocess.check_output(['git', '-C', str(self.workspace), *arguments], text=True,
                                       stderr=subprocess.DEVNULL).strip()

    def register(self):
        with (patch.object(field_handoff, 'binding', return_value=self.binding),
              patch.object(local_browser_case.candidate_checks, 'valid', return_value=True)):
            return local_browser_case.register(self.data, self.run, 'local-preview', self.script,
                                               'index.html', ['1', '2'])

    def settings(self, config):
        return Path(config['argv'][-1])

    def request(self, config):
        return {'binding': self.binding, 'revision': self.handoff['revision'], 'id': '1',
                'case_id': 'local-preview', 'url': config['url'], 'expected_version': self.tree,
                'item_ids': ['1', '2']}

    def test_registration_preserves_other_cases_and_rejects_stale_sources(self):
        write_json(self.data / browser_execution.CONFIG, {'cases': [{'workspace': '/other', 'case_id': 'other'}]}, mode=0o600)
        self.page.write_text('changed after approval')
        with self.assertRaisesRegex(ValueError, '工作区已变化'):
            self.register()
        self.page.write_text('<title>Candidate</title>')
        config = self.register()
        catalog = browser_execution.cases(self.data / browser_execution.CONFIG, self.workspace)
        self.assertTrue(browser_execution.executable_case(catalog, self.handoff, self.handoff['items'][0]))
        self.assertEqual(json.loads((self.data / browser_execution.CONFIG).read_text())['cases'][0]['case_id'], 'other')
        self.assertEqual((self.settings(config).parent / 'source/index.html').read_text(), self.page.read_text())
        self.assertNotIn(str(self.workspace), config['url'])
        with self.assertRaisesRegex(ValueError, '已登记'):
            self.register()

    def test_batch_runner_persists_the_original_observations_and_rejects_wrong_binding(self):
        if not shutil.which('node'):
            self.skipTest('Node is unavailable')
        config = self.register()
        request = self.request(config)
        wrong = {**request, 'binding': {**self.binding, 'tree': 'c' * 64}}
        with patch.object(local_browser_case.subprocess, 'run') as execute:
            with self.assertRaisesRegex(ValueError, '候选或交接不一致'):
                local_browser_case.execute(self.settings(config), wrong)
            execute.assert_not_called()
        job = self.root / 'job'
        job.mkdir()
        write_json(job / 'launch.json', {'request': request, 'argv': config['argv']})
        browser_execution.run_case(job)
        result = json.loads((job / 'result.json').read_text())
        self.assertEqual(result['status'], 'ready', result)
        artifact = json.loads((job / 'observations.json').read_text())
        self.assertEqual(set(artifact['observations']), {'1', '2'})
        self.assertEqual(result['submission']['proof']['url'], config['url'])
        self.assertEqual(result['submission']['receipt']['version'], self.tree)

    def test_script_changes_and_partial_reports_cannot_produce_receipts(self):
        if not shutil.which('node'):
            self.skipTest('Node is unavailable')
        config = self.register()
        path = self.settings(config)
        script = path.parent / 'check.mjs'
        script.write_text('console.log("changed");')
        with self.assertRaisesRegex(ValueError, '脚本已变化'):
            local_browser_case.execute(path, self.request(config))
        script.write_text(self.script.read_text().replace("['1', '2']", "['1']"))
        settings = json.loads(path.read_text())
        settings['script_sha256'] = hashlib.sha256(script.read_bytes()).hexdigest()
        write_json(path, settings, mode=0o600)
        with self.assertRaisesRegex(ValueError, '覆盖全部登记待办'):
            local_browser_case.execute(path, self.request(config))


if __name__ == '__main__':
    unittest.main()
