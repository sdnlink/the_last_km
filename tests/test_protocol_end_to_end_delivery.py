"""Real local processes and Git through planning, receipt reuse, resume and merge.

Role responses are controlled test inputs; no remote model or business approval
is fabricated. Framework routing, commands, logs, checkpoints and Git are real.
"""
import hashlib
import json
from pathlib import Path
import shlex
import sys
import unittest

from tests import test_protocol_pipeline as protocol_tests
from tests import test_main_merge as merge_tests
from tests.test_protocol_pipeline import ProtocolProvider, message
from console.business_progress import project


class ProtocolEndToEndDeliveryTests(unittest.TestCase):
    setUp = protocol_tests.ProtocolPipelineTests.setUp
    monitor = protocol_tests.ProtocolPipelineTests.monitor
    init_task = merge_tests.MainMergePipelineTests.init_task

    def operation(self, context, *, implement=False):
        source=Path(context['source_directory'])
        output=Path(context['execution_root'])/'operation.stdout'
        error=output.with_suffix('.stderr')
        command=[sys.executable,'-c','from app import parse_input; assert parse_input()==99; print("lifecycle verified")']
        result={'check_id':'integration','command':shlex.join(command),'status':'passed','exit_code':0,
                'stdout':str(output),'stderr':str(error),'artifacts':[str(output),str(error)],
                'fingerprints':{'source':hashlib.sha256(b'def parse_input(): return 99\n').hexdigest(),
                    'configuration':'local-project','toolchain':sys.version,'environment':'local-process','dependencies':'stdlib-only'}}
        code=('import subprocess\n'
              +(f'Path({str(source/"app.py")!r}).write_text("def parse_input(): return 99\\n")\n' if implement else '')
              +f'outcome=subprocess.run({command!r},cwd={str(source)!r},capture_output=True,text=True)\n'
              +f'Path({str(output)!r}).write_text(outcome.stdout)\n'
              +f'Path({str(error)!r}).write_text(outcome.stderr)\n'
              +'assert outcome.returncode==0,outcome.stderr\n'
              +(f'counter=Path({str(self.run/"actual-operations")!r})\n'
                +'counter.write_text(str(int(counter.read_text())+1 if counter.exists() else 1))\n' if implement else ''))
        return result,code

    def test_public_supervisor_reuses_evidence_resumes_budget_and_merges_exact_candidate(self):
        before=self.init_task()
        assignment={**self.final,'check_ids':['integration'],
                    'verification':['Run the public parse_input entry and observe 99 and lifecycle verified']}
        capture={}
        def implementing(context):
            result,code=self.operation(context,implement=True)
            capture.update(result=result,code=code)
            worker.scripts[0]['verdict']['execution_results']=[result]
        def reused(context):
            selection=context['reusable_execution_results']
            self.assertEqual(len(selection),1)
            self.assertEqual(selection[0]['check_id'],'integration')
            self.assertEqual(Path(selection[0]['stdout']).read_text(),'lifecycle verified\n')
            self.assertEqual((self.run/'actual-operations').read_text(),'1')
            worker.scripts[0]['verdict']['execution_results']=[capture['result']]
        worker=ProtocolProvider('worker',[
            {**message('submit',evidence=['app.py']),'inspect':implementing,'execute':lambda _:capture['code']},
            {**message('submit',evidence=['app.py']),'inspect':reused}])
        reviewer=ProtocolProvider('reviewer',[
            message('dispatch',plan=[assignment],modules=protocol_tests._verdict('continue')['modules']),
            message('revise',requests=['Retain valid execution evidence and return its bound report'],
                    progress={'issue_key':'receipt-binding','kind':'evidence','evidence':['Actual subprocess output is readable']})])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,checks=[],max_agent_calls=4).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        self.assertEqual(merge_tests.git(self.root,'rev-parse','main'),before)
        saved=json.loads((self.run/'state.json').read_text())
        self.assertEqual(saved['usage']['agent_calls'],4)
        self.assertEqual((self.run/'actual-operations').read_text(),'1')
        (self.run/'control.json').write_text(json.dumps({'action':'stop'}))
        stopped_worker=ProtocolProvider('worker',[])
        stopped_reviewer=ProtocolProvider('reviewer',[])
        stopped=self.monitor(stopped_worker,stopped_reviewer,resume=True,git_history='required',
                             auto_merge_main=None,checks=[],max_agent_calls=12).run()
        self.assertEqual(stopped.status,'stopped',stopped.summary)
        self.assertFalse(stopped_worker.calls or stopped_reviewer.calls)
        self.assertEqual(json.loads((self.run/'state.json').read_text())['usage']['agent_calls'],4)
        self.assertEqual(merge_tests.git(self.root,'rev-parse','main'),before)
        # Simulate an explicit operator resume; a restart alone cannot revoke stop.
        (self.run/'control.json').unlink()
        def merging(context):
            self.assertEqual(context['stage'],'merge_execute')
            self.assertEqual(merge_tests.git(Path(context['source_directory']),'rev-parse','HEAD'),context['main_merge']['commit'])
            result,code=self.operation(context)
            capture['merge_code']=code
            capture['merge_result']=result
            merge_worker.scripts[0]['verdict']['execution_results']=[result]
        merge_worker=ProtocolProvider('worker',[{**message('submit'),'inspect':merging,'execute':lambda _:capture['merge_code']}])
        reviewer=ProtocolProvider('reviewer',[message('accept',evidence=['Actual lifecycle command passed'],module_ids=['main']),message('accept')])
        report=self.monitor(merge_worker,reviewer,resume=True,git_history='required',auto_merge_main=None,checks=[],max_agent_calls=12).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(merge_worker.calls),1)
        self.assertEqual((self.run/'actual-operations').read_text(),'1')
        self.assertEqual(Path(capture['merge_result']['stdout']).read_text(),'lifecycle verified\n')
        self.assertEqual(merge_tests.git(self.root,'show','main:app.py'),'def parse_input(): return 99')
        final=json.loads((self.run/'state.json').read_text())
        self.assertEqual(final['usage']['agent_calls'],7)
        self.assertEqual(final['function_tasks']['accepted'][0]['task']['id'],assignment['id'])
        delivery=project(final)[0]
        self.assertEqual(delivery['status'],'available')
        self.assertIn(merge_tests.git(self.root,'rev-parse','main'),delivery['commits'])
        events=[json.loads(line)['event'] for line in (self.run/'events.jsonl').read_text().splitlines()]
        for event in ('agent_start','worker_execution_reported','approved_local_commit','main_merge_completed','protocol_assignment_accepted'):
            self.assertIn(event,events)
