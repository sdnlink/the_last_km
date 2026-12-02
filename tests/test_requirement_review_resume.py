"""Resumption continues recorded analysis without dispatching unapproved work."""
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor import requirement_context
from auto_monitor.directions import Directions
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.verdict import Verdict
from auto_monitor.workspace import file_snapshot
from tests.support import CHECK, FunctionWorker, plan, result, task
from tests.support import BRIEF
from tests.support import ScriptedProvider, _verdict


class RequirementReviewResumeTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.run = self.root/'run'
        (self.root/'app.py').write_text('def parse_input():\n    return 0\n')
        self.original = 'Implement the original feature with all acceptance criteria.'

    def monitor(self, worker, reviewer, *, resume=False, function_dispatch=True, **kwargs):
        return Supervisor(RunConfig('' if resume else self.original,self.root,worker,
            reviewer=reviewer,workflow='review-first',function_dispatch=function_dispatch,
            git_history='off',run_dir=self.run,retry_delay_s=0,max_rounds=3,
            checks=[CHECK],resume=resume,**kwargs),log=lambda _:None)

    def final_task(self,ident='F1'):
        value=task(ident,'app.py',scope='requirement')
        value['criterion_ids']=['main:1','req:1:1','req:1:2']
        return value

    def worker(self):
        return FunctionWorker('worker',[{**result('F1','done',status='done'),'touch':'app.py',
            'source':'def parse_input():\n    return 42\n'}])

    def reject_plan(self):
        worker=ScriptedProvider('worker',[])
        reviewer=ScriptedProvider('reviewer',[plan(self.final_task('task:1')),plan(self.final_task('task:1'))])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'action_required',report.summary)
        self.assertEqual(worker.calls,[])
        return reviewer

    def resume_delivery(self):
        worker=self.worker()
        reviewer=ScriptedProvider('reviewer',[plan(self.final_task()),result('F1','accepted',status='done')])
        report=self.monitor(worker,reviewer,resume=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),1)
        return reviewer.calls[0]['prompt']

    def context(self,prompt):
        marker='Saved requirement analysis and input changes (context, not approval):\n'
        return json.JSONDecoder().raw_decode(prompt.split(marker,1)[1])[0]


    def resume_delivery_with_budget(self):
        reviewer=ScriptedProvider('reviewer',[plan(self.final_task()),result('F1','accepted',status='done')])
        report=self.monitor(self.worker(),reviewer,resume=True,max_agent_calls=10).run()
        self.assertEqual(report.status,'done',report.summary)
        return reviewer.calls[0]['prompt']


    def test_draft_references_require_matching_sources_and_checks(self):
        self.run.mkdir()
        final = self.final_task()
        draft = {**BRIEF, 'next_task': final, 'function_plan': [final], 'modules': []}
        snapshot = file_snapshot(self.root, ignore_dir=self.run)
        requirement_context.save(self.run, self.root, self.original, 1, draft, snapshot, [CHECK], [])
        context = requirement_context.load(self.run, self.root, self.original, 1, snapshot, [CHECK], [])
        self.assertEqual(context['matching_draft'], [final])
        direction = Directions(self.run).append('Update the verification environment.')
        context = requirement_context.load(self.run, self.root, self.original, 1, snapshot, [CHECK], [direction])
        self.assertNotIn('matching_draft', context)
        context = requirement_context.load(self.run, self.root, self.original, 1, snapshot, [], [])
        self.assertNotIn('matching_draft', context)
        (self.root / 'app.py').write_text('def parse_input():\n    return 42\n')
        changed = file_snapshot(self.root, ignore_dir=self.run)
        context = requirement_context.load(self.run, self.root, self.original, 1, changed, [CHECK], [])
        self.assertNotIn('matching_draft', context)
