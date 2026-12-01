"""Audit references retain candidate validation when a report adds explanation."""
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from auto_monitor import candidate_checks, field_handoff
from auto_monitor.storage import write_json
from auto_monitor.supervisor_audit import ReviewAudit


class AuditCitationTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.run = Path(self.temp.name)
        self.task = {'id': 'VERIFY', 'kind': 'verification'}
        self.tree = 'a' * 64
        self.context = {'task': self.task, 'round': 51, 'tree': self.tree, 'commands': ['fixed-check']}
        (self.run / '051-check-01.log').write_text('fixed check passed')
        self.receipt = candidate_checks.create(self.run, self.context, {'checks': [
            {'command': 'fixed-check', 'status': 'passed', 'log': '051-check-01.log'}]}, True)
        self.revision = 'b' * 32
        self.handoff = {'revision': self.revision, 'binding': {
            'task_sha256': candidate_checks.digest(self.task), 'round': 51, 'tree': self.tree,
            'checks_digest': self.receipt['digest'], 'directions': []},
            'items': [{'id': '1', 'kind': 'observation', 'receipt': {'result': 'actual SQL output'}}]}
        write_json(self.run / field_handoff.FILE, self.handoff)
        self.record = SimpleNamespace(index=51, tree=self.tree, watcher_result={
            'candidate_checks': self.receipt, 'field_handoff_revision': self.revision})
        self.audit = ReviewAudit()
        self.audit.config = SimpleNamespace(workflow='review-first', cwd=self.run)
        self.audit.run_dir = self.run
        self.audit.function_tasks = SimpleNamespace(current=self.task)
        self.audit._dispatch_directions = []
        self.audit._candidate_check_context = lambda record: self.context

    def guard(self, evidence):
        return self.audit._audit_evidence_guard(self.record, self.tree)(evidence)

    def test_explanations_and_inline_citations_resolve_to_saved_evidence(self):
        for evidence in [
            [f'handoff:{self.revision}:1'],
            [f'handoff:{self.revision}:1 记录删除后重开的实际结果。'],
            [f'实际观察见 `handoff:{self.revision}:1`，返回 NotFound。'],
            ['check:051-check-01.log 全量检查通过。'],
            ['检查通过，见 check:051-check-01.log。'],
            [f'handoff:{self.revision}:1 记录实际观察。', 'check:051-check-01.log 全量检查通过。'],
        ]:
            with self.subTest(evidence=evidence):
                self.assertEqual(self.guard(evidence), [])

    def test_unknown_or_unsubmitted_handoff_is_rejected_even_with_a_valid_check(self):
        for citation in [f'handoff:{self.revision}:2', 'handoff:' + 'c' * 32 + ':1',
                         f'handoff:{self.revision}:1-extra']:
            with self.subTest(citation=citation):
                self.assertTrue(self.guard([citation + ' 说明', 'check:051-check-01.log 检查通过']))
        self.handoff['items'][0].pop('receipt')
        write_json(self.run / field_handoff.FILE, self.handoff)
        self.assertTrue(self.guard([f'handoff:{self.revision}:1 实际观察']))

    def test_reference_explanations_do_not_weaken_binding_or_log_integrity(self):
        reference = [f'handoff:{self.revision}:1 实际观察']
        for key, wrong in [('task_sha256', 'wrong'), ('round', 52), ('tree', 'c' * 64),
                           ('checks_digest', 'wrong'), ('directions', ['new'])]:
            with self.subTest(key=key):
                changed = {**self.handoff, 'binding': {**self.handoff['binding'], key: wrong}}
                write_json(self.run / field_handoff.FILE, changed)
                self.assertTrue(self.guard(reference))
        write_json(self.run / field_handoff.FILE, self.handoff)
        self.record.watcher_result['field_handoff_revision'] = 'old'
        self.assertTrue(self.guard(reference))
        self.assertTrue(self.guard(['check:050-check-01.log 检查通过']))
        self.assertTrue(self.guard(['check:051-check-01.log.extra 检查通过']))
        (self.run / '051-check-01.log').write_text('changed output')
        self.assertTrue(self.guard(['check:051-check-01.log 检查通过']))

    def test_check_path_scope_uses_the_same_citation_tokens(self):
        self.task.update(module_id='main', test_files=['tests/verify.py'], edit_files=['app.py'],
                         file='app.py', symbol='parse_input')
        self.audit._function_gate = True
        self.audit.modules = SimpleNamespace(impact_files=lambda key: ['app.py'])
        self.receipt['context']['task'] = self.task
        with patch('auto_monitor.local_tests.command', return_value='fixed-check'):
            self.assertEqual(self.audit._audit_check_paths(self.record, {'module_ids': ['main']},
                ['check:051-check-01.log 具名检查通过。']), ['app.py', 'tests/verify.py'])


if __name__ == '__main__':
    unittest.main()
