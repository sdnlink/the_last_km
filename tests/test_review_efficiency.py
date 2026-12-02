"""Exercise real loop transitions; a protocol failure is not an implementation gap."""
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.approved_history import ApprovedHistory
from auto_monitor.audit import AuditLedger
from auto_monitor.modules import ModuleLedger
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import ScriptedProvider, _verdict
from tests.support import BRIEF


class ScopedConclusionTests(unittest.TestCase):
    def plan(self):
        return [{'id': 'A', 'title': 'A', 'acceptance': ['A works'], 'files': ['a.py']},
                {'id': 'B', 'title': 'B', 'acceptance': ['B works'], 'files': ['b.py']},
                {'id': 'FINAL', 'title': 'Final', 'acceptance': ['integration works'], 'depends_on': ['A', 'B']}]

    def test_partial_scope_preserves_unaffected_module_and_closed_audit(self):
        modules = ModuleLedger(self.plan())
        for value in modules.items.values():
            value.update(status='accepted', tree='a'*64)
        audit = AuditLedger()
        audit.record(['A broken'], 1, ['A'])
        audit.resolve([{'id': 'AUD-1', 'summary': 'verified fix', 'evidence': ['a.py']}],
                      2, 'a'*64, lambda _: [])
        affected = modules.affected(['b.py'])
        self.assertEqual(affected, {'B', 'FINAL'})
        self.assertEqual(set(modules.invalidate('b'*64, ['b.py'])), {'B', 'FINAL'})
        self.assertEqual(audit.invalidate('b'*64, affected, ['b.py']), [])
        self.assertEqual(audit.items[0]['status'], 'resolved')
        self.assertEqual(modules.items['A']['status'], 'accepted')
        self.assertEqual(AuditLedger.restore(audit.export()).items[0]['tree'], 'b'*64)

    def test_shared_unknown_changes_and_changed_evidence_require_revalidation(self):
        modules = ModuleLedger(self.plan())
        self.assertEqual(modules.affected(['shared.cfg']), {'A', 'B', 'FINAL'})
        self.assertEqual(modules.affected(['a.py']), {'A', 'FINAL'})
        audit = AuditLedger()
        audit.record(['A broken'], 1, ['A'])
        audit.resolve([{'id': 'AUD-1', 'summary': 'verified fix', 'evidence': ['b.py']}],
                      2, 'a'*64, lambda _: [])
        self.assertEqual(audit.invalidate('b'*64, {'B', 'FINAL'}, ['b.py']), ['AUD-1'])

    def test_delta_review_base_survives_history_reload(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(['git', 'init', '-q', str(root)], check=True)
            (root / 'app.py').write_text('baseline\n')
            run = root / '.auto-monitor/run'
            run.mkdir(parents=True)
            history = ApprovedHistory(root, run)
            base = history.begin_round(1)
            (root / 'app.py').write_text('reviewed\n')
            history.prepare_review(1, base)
            reviewed = history.candidate['commit']
            history.remember_review(1)
            (root / 'new.py').write_text('new behavior\n')
            history = ApprovedHistory(root, run)
            base = history.begin_round(2)
            history.prepare_review(2, base)
            context = history.review_context()
            self.assertIn('Previous completed business review tree: ' + reviewed, context)
            delta = context.split('Delta:\n', 1)[1]
            self.assertIn('new.py', delta)
            self.assertNotIn('diff --git a/app.py', delta)
            self.assertIn('cumulative diff remains available', context)


class ResumeBusinessHeadTests(unittest.TestCase):
    def test_web_resume_recognizes_external_commit_before_launch(self):
        from console.recovery import resume_arguments
        from types import SimpleNamespace
        from auto_monitor.providers import resolve_provider
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(['git', 'init', '-q', str(root)], check=True)
            def commit(message):
                subprocess.run(['git', '-C', str(root), '-c', 'user.name=Fixture', '-c',
                                'user.email=fixture@local', 'commit', '--allow-empty', '-qm', message], check=True)
            commit('original')
            identity = {'ref': subprocess.check_output(['git', '-C', str(root), 'symbolic-ref', '-q', 'HEAD'], text=True).strip(),
                        'commit': subprocess.check_output(['git', '-C', str(root), 'rev-parse', 'HEAD'], text=True).strip()}
            run = root / 'run'
            run.mkdir()
            config = RunConfig('', root, resolve_provider('codex'), reviewer=resolve_provider('codex'))
            state = {'cwd': str(root), 'checks': [],
                     'provider_config': Supervisor._provider_config(SimpleNamespace(config=config)),
                     'git_history': {'approval_only': True, 'business_head': identity}}
            argv = ['run', '--cwd', str(root), '--run-dir', str(run), '--provider', 'codex', '--reviewer', 'codex']
            self.assertIn('--resume', resume_arguments({'argv': argv}, run, state))
            commit('external maintenance')
            self.assertIn('--resume', resume_arguments({'argv': argv}, run, state))
