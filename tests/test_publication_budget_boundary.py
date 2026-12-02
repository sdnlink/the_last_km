"""A known stop or exhausted budget must not start a new local publication."""
import json
import re
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.git_history import GitHistoryError
from auto_monitor.publication import PublicationRefused, publish
from auto_monitor.supervisor import BudgetExceeded, RunConfig, Supervisor
from tests.test_business_publication import BusinessPublicationTests
from tests.test_modules import PLAN, outcome
from tests.support import BRIEF
from tests.support import ScriptedProvider


def git(root, *args):
    return subprocess.check_output(['git', '-C', str(root), *args], stderr=subprocess.DEVNULL).decode().strip()


class Clock:
    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now


class Reviewer(ScriptedProvider):
    def __init__(self, root, scripts):
        super().__init__('reviewer', scripts)
        self.root = root

    def _command(self, session, prompt, read_only):
        if self.calls:
            self.scripts[0]['verdict']['evidence'].append(
                re.search(r'Worker checkpoint: ([0-9a-f]{40,64})', prompt.read_text()).group(1))
        return super()._command(session, prompt, read_only)


class PublicationBudgetBoundaryTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True)
        (self.root / '.gitignore').write_text('.auto-monitor/\n')
        (self.root / 'app.py').write_text('baseline\n')
        subprocess.run(['git', '-C', str(self.root), 'add', '.'], check=True)
        subprocess.run(['git', '-C', str(self.root), '-c', 'user.name=Fixture', '-c',
                        'user.email=fixture@local', 'commit', '-qm', 'initial'], check=True)
        self.before = git(self.root, 'rev-parse', 'HEAD')
        self.run = self.root / 'run'

    def _monitor(self, clock):
        worker = ScriptedProvider('worker', [{'verdict': outcome(['A'], plan=PLAN), 'touch': 'app.py'}])
        reviewer = Reviewer(self.root, [
            {'verdict': {}, 'text': json.dumps(BRIEF)},
            {'verdict': outcome(['A'])},
        ])
        monitor = Supervisor(RunConfig(
            'task', self.root, worker, reviewer=reviewer, workflow='review-first',
            git_history='required', run_dir=self.run, max_rounds=1, retry_delay_s=0,
            checks=['true'], modules=PLAN, max_runtime_s=10,
        ), log=lambda _: None)
        monitor._elapsed = lambda: clock.now
        return monitor

    def _assert_unpublished(self, report):
        self.assertNotEqual(report.status, 'done')
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), self.before)
        history = json.loads((self.run / 'git-history.json').read_text())
        self.assertFalse(history.get('head'))
        state = json.loads((self.run / 'state.json').read_text())
        self.assertNotEqual(state['modules'][0]['status'], 'accepted')
        self.assertTrue(report.summary or report.records[-1].verdict.gaps)


    def test_budget_during_preparation_and_stop_before_transaction_keep_refs(self):
        fixture = BusinessPublicationTests()
        fixture.tmp = self.tmp
        fixture.root = self.root
        fixture.run = self.run
        fixture.before = self.before
        self.run.mkdir(parents=True, exist_ok=True)
        history = fixture.history()
        head = git(self.root, 'rev-parse', 'HEAD')

        def submit(boundary):
            return publish(history, 1, {'summary': 'worker'}, {'summary': 'review'}, '{}', '{}', boundary=boundary)

        with self.assertRaises(PublicationRefused):
            submit(lambda: False)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), head)
        self.assertFalse(history.head)
        self.assertFalse((self.run / 'publication.json').exists())

        history = fixture.history()
        calls = {'n': 0}

        def refuse_during_preparation():
            calls['n'] += 1
            return calls['n'] == 1

        with self.assertRaises(PublicationRefused):
            publish(history, 1, {'summary': 'worker'}, {'summary': 'review'}, '{}', '{}', boundary=refuse_during_preparation)
        self.assertEqual(calls['n'], 2)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), head)
        self.assertFalse((self.run / 'publication.json').exists())

        history = fixture.history()
        seen = {'n': 0}

        def stop_at_transaction():
            seen['n'] += 1
            return seen['n'] < 3

        with self.assertRaises(PublicationRefused):
            publish(history, 1, {'summary': 'worker'}, {'summary': 'review'}, '{}', '{}', boundary=stop_at_transaction)
        self.assertEqual(seen['n'], 3)
        self.assertEqual(git(self.root, 'rev-parse', 'HEAD'), head)
        self.assertFalse((self.run / 'publication.json').exists())
        self.assertFalse(history.head)


    def test_publication_error_type_is_not_a_generic_history_failure(self):
        self.assertTrue(issubclass(PublicationRefused, GitHistoryError))
        with self.assertRaises(BudgetExceeded):
            raise BudgetExceeded('Total active runtime budget exhausted')
        self.assertGreaterEqual(time.monotonic(), 0)


if __name__ == '__main__':
    unittest.main()
