import shutil
import sys
import json
import os
from pathlib import Path
import tempfile
from unittest.mock import patch
import unittest

from auto_monitor import reasoning
from auto_monitor.cli import build_parser
from auto_monitor.providers import CodexProvider, PreparedCommand, resolve_provider
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor
from console.roles import prepare
from console.tasks import TaskStore, TaskError
from tests.support import task, _verdict
from tests.test_protocol_pipeline import ProtocolProvider, message


class ReasoningEffortTests(unittest.TestCase):
    def setUp(self):
        # Isolate role settings / selected checks from code-stage artifact validation.
        for operation in ('validate_plan', 'prepare', 'check'):
         self.enterContext(patch('auto_monitor.development_sequence.' + operation, return_value=None))
        temporary=tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root=Path(temporary.name)
        self.run=self.root/'run'
        (self.root/'app.py').write_text('def parse_input(): return 42\n')
        env=patch.dict(os.environ,{'AUTO_MONITER_STATE_DIR':str(self.root/'state')})
        env.start();self.addCleanup(env.stop)

    def test_native_codex_argument_preserves_model_readonly_and_separate_effort(self):
        schema=self.root/'schema.json';schema.write_text('{}')
        prompt=self.root/'prompt.md';prompt.write_text('读取候选')
        provider=CodexProvider()
        provider.validate_review([])
        for level in reasoning.LEVELS:
            command=provider.start_command(prompt,self.root,schema,model='model-id',read_only=True)
            original=list(command.argv)
            reasoning.apply(command,'codex',level)
            self.assertEqual(command.argv[-1],'-')
            self.assertEqual(command.argv[command.argv.index('--sandbox')+1],'read-only')
            self.assertEqual(command.argv[command.argv.index('-m')+1],'model-id')
            if level:self.assertIn(f'model_reasoning_effort="{level}"',command.argv)
            else:self.assertEqual(command.argv,original)
        with self.assertRaisesRegex(ValueError,'仅原生 Codex'):
            reasoning.apply(PreparedCommand(['claude']), 'claude','high')
        for invalid in ('high; run-command',None,True,{},'ultra'):
            with self.assertRaises(ValueError):reasoning.value(invalid,'codex')

    def test_checkpoint_restores_missing_fields_but_explicit_empty_resets_setting(self):
        original=RunConfig('需求',self.root,resolve_provider('codex'),reviewer=resolve_provider('codex'),
            reasoning_effort='low',reviewer_reasoning_effort='high',referee_reasoning_effort='xhigh')
        saved={'reasoning_efforts':reasoning.snapshot(original)}
        resumed=RunConfig('',self.root,original.provider,reviewer=original.reviewer)
        reasoning.restore(resumed,saved)
        self.assertEqual(reasoning.snapshot(resumed),saved['reasoning_efforts'])
        cleared=RunConfig('',self.root,original.provider,reviewer=original.reviewer,reviewer_reasoning_effort='')
        reasoning.restore(cleared,saved)
        self.assertEqual(cleared.reasoning_effort,'low')
        self.assertEqual(cleared.reviewer_reasoning_effort,'')

    def test_create_role_adjustment_and_resume_parameters_preserve_each_role(self):
        store=TaskStore(self.root/'console',self.root)
        item=store.create({'title':'角色强度','requirement':'实现功能','provider':'codex','reviewer':'codex',
            'reasoning_effort':'low','reviewer_reasoning_effort':'high','referee_reasoning_effort':'xhigh'})
        self.assertEqual(item['reasoning_efforts']['reviewer_reasoning_effort'],'high')
        meta=store._get(item['id'])
        args=store._new_args(meta)
        parsed=build_parser().parse_args(args)
        self.assertEqual(parsed.reasoning_effort,'low')
        self.assertEqual(parsed.referee_reasoning_effort,'xhigh')
        new,values,_=prepare(args,{'reasoning_effort':'medium','reviewer_reasoning_effort':''},self.root)
        parsed=build_parser().parse_args(new)
        self.assertEqual(parsed.reasoning_effort,'medium')
        self.assertEqual(parsed.reviewer_reasoning_effort,'')
        self.assertEqual(parsed.referee_reasoning_effort,'xhigh')
        new,values,_=prepare(args,{'reviewer':'claude'},self.root)
        self.assertEqual(build_parser().parse_args(new).reviewer_reasoning_effort,'')
        self.assertEqual(build_parser().parse_args(new).referee_reasoning_effort,'')
        with self.assertRaises(TaskError):
            store.create({'title':'错误','requirement':'需求','provider':'claude','reasoning_effort':'high'})
        with self.assertRaisesRegex(ValueError,'仅原生 Codex'):
            prepare(args,{'reviewer':'claude','reviewer_reasoning_effort':'high'},self.root)

    def test_worker_reviewer_and_automatic_referee_use_their_own_efforts(self):
        final={**task('FINAL','app.py',scope='requirement'),'criterion_ids':['main:1'],
               'boundaries':['实现约定行为']}
        worker=ProtocolProvider('codex',[message('submit') for _ in range(4)])
        reviewer=ProtocolProvider('codex',[message('dispatch',plan=[final],modules=_verdict('continue')['modules']),
            *[message('revise',requests=['修复同一具体问题']) for _ in range(3)],
            message('retry_worker',requests=['Worker 修复并返回实际证据']),message('accept',module_ids=['main'])])
        monitor=Supervisor(RunConfig('需求',self.root,worker,reviewer=reviewer,workflow='review-first',
            pipeline_mode='protocol',run_dir=self.run,git_history='off',retry_delay_s=0,max_agent_calls=20,
            reasoning_effort='low',reviewer_reasoning_effort='medium',referee_reasoning_effort='high'),log=lambda _:None)
        calls=[]
        # These providers execute local scripts. Inspect the real invocation
        # boundary; native Codex argv is independently covered above.
        def apply(command,provider,effort):
            calls.append((monitor._last_invocation['role'],effort))
            return command
        with patch('auto_monitor.reasoning.apply',side_effect=apply):
            result=monitor.run()
        self.assertEqual(result.status,'done',result.summary)
        self.assertIn(('referee','high'),calls)
        self.assertTrue(all(effort=={'worker':'low','reviewer':'medium','referee':'high'}[role] for role,effort in calls))
        saved=json.loads((self.run/'state.json').read_text())
        self.assertEqual(saved['reasoning_efforts']['reviewer_reasoning_effort'],'medium')

    def test_saved_task_resume_can_override_and_clear_effort_without_changing_model_or_budget(self):
        store=TaskStore(self.root/'console',self.root)
        item=store.create({'title':'恢复','requirement':'需求','provider':'codex','reviewer':'codex',
                           'reasoning_effort':'low','reviewer_reasoning_effort':'high'})
        run=Path(item['run_dir'])
        meta=store._get(item['id'])
        run.mkdir(parents=True,exist_ok=True)
        config=RunConfig('需求',self.root,resolve_provider('codex'),reviewer=resolve_provider('codex'),
            run_dir=run,git_history='off',workflow='review-first',reasoning_effort='low',reviewer_reasoning_effort='high',
            review_isolation=meta['review_isolation'],worker_isolation=meta['worker_isolation'])
        monitor=Supervisor(config,log=lambda _:None)
        monitor.request_stop()
        original_which=shutil.which
        with patch('auto_monitor.preflight.shutil.which',side_effect=lambda name: sys.executable if str(name).endswith('codex') else original_which(name)):
            self.assertEqual(monitor.run().status,'stopped')
        write_json(run/'launch.json',{'argv':store._new_args(meta)})
        captured=[]
        with patch.object(store,'_check_start'),patch.object(store,'_launch',side_effect=lambda meta,resume=False:captured.append(meta)):
            store.action(item['id'],'resume',{'reasoning_effort':'high','reviewer_reasoning_effort':''})
        args=build_parser().parse_args(captured[0]['resume_argv'])
        self.assertEqual(args.reasoning_effort,'high')
        self.assertEqual(args.reviewer_reasoning_effort,'')
        self.assertEqual(args.max_agent_calls,meta['max_agent_calls'])

    def test_real_checkpoint_resume_inherits_worker_effort_and_can_clear_reviewer_override(self):
        final={**task('FINAL','app.py',scope='requirement'),'criterion_ids':['main:1'],
               'boundaries':['实现约定行为']}
        worker=ProtocolProvider('codex',[message('submit')])
        reviewer=ProtocolProvider('codex',[message('dispatch',plan=[final],modules=_verdict('continue')['modules'])])
        options=dict(run_dir=self.run,workflow='review-first',git_history='off',retry_delay_s=0)
        with patch('auto_monitor.reasoning.apply',side_effect=lambda command,*_:command):
            first=Supervisor(RunConfig('需求',self.root,worker,reviewer=reviewer,max_agent_calls=2,
                reasoning_effort='low',reviewer_reasoning_effort='high',**options),log=lambda _:None).run()
        self.assertEqual(first.status,'budget_exceeded',first.summary)
        calls=[]
        def inspect(command,provider,effort):
            calls.append(effort)
            return command
        with patch('auto_monitor.reasoning.apply',side_effect=inspect):
            monitor=Supervisor(RunConfig('',self.root,ProtocolProvider('codex',[]),
                reviewer=ProtocolProvider('codex',[message('accept',module_ids=['main'])]),
                resume=True,max_agent_calls=5,reviewer_reasoning_effort='',**options),log=lambda _:None)
            result=monitor.run()
        self.assertEqual(result.status,'done',result.summary)
        self.assertEqual(monitor.config.reasoning_effort,'low')
        self.assertEqual(calls,[''])
