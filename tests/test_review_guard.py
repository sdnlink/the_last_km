import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest

from auto_monitor import review_guard
from auto_monitor.pipeline_protocol import empty
from auto_monitor.storage import write_json
from auto_monitor.supervisor import RunConfig, Supervisor
from console.protocol_view import presentation
from tests.support import task, _verdict
from tests.test_protocol_pipeline import ProtocolProvider, message


class ReviewGuardTests(unittest.TestCase):
    def test_reviewer_progress_distinguishes_evidence_from_unrelated_code_changes(self):
        host=SimpleNamespace(requirement_cycles=[],function_tasks=SimpleNamespace(current={'id':'A'}),_event=lambda *a,**k:None)
        state={'phase':'review','round':1,'candidate_id':'same'}
        for index in range(4):
            review_guard.observe(host,state,'review',empty('revise','补充剩余操作',requests=['继续'],
                progress={'issue_key':'lifecycle','kind':'evidence','evidence':[f'有效新操作{index}']}))
            self.assertNotIn('review_arbitration_pending',state)
        for index in range(3):
            state['candidate_id']=f'unrelated-code-change-{index}'
            review_guard.observe(host,state,'review',empty('revise','同一缺口仍未修复',requests=['修复原问题'],
                progress={'issue_key':'lifecycle','kind':'none','evidence':[]}))
        self.assertTrue(review_guard.activate(host,state))
        self.assertEqual(state['review_arbitration']['issue_no_progress'],3)
        self.assertEqual(state['review_arbitration']['total'],7)

    def test_progress_reports_require_explicit_evidence_and_compatible_old_reports(self):
        from auto_monitor.pipeline_protocol import parse
        parsed=parse(json.dumps(empty('revise','继续',requests=['修复'])),'review')
        self.assertIsNone(parsed['progress'])
        for progress in ({'issue_key':'same','kind':'code','evidence':[]},
                         {'issue_key':' ','kind':'none','evidence':[]},
                         {'issue_key':'same','kind':'unknown','evidence':[]}):
            with self.assertRaisesRegex(ValueError,'progress'):
                parse(json.dumps(empty('revise','继续',requests=['修复'],progress=progress)),'review')

    def test_same_recovery_path_without_progress_cannot_be_repeated(self):
        host=SimpleNamespace(requirement_cycles=[],function_tasks=SimpleNamespace(current={'id':'A'}),_event=lambda *a,**k:None)
        state={'phase':'review','round':1,'candidate_id':'same'}
        for cycle in range(2):
            for index in range(3):
                review_guard.observe(host,state,'review',empty('revise','同一问题',requests=['继续修复']))
            self.assertTrue(review_guard.activate(host,state))
            if cycle==0:
                review_guard.resolve(state,empty('retry_worker','最小修复',requests=['Worker 实施修复']))
            else:
                with self.assertRaisesRegex(ValueError,'相同裁判路径'):
                    review_guard.resolve(state,empty('retry_worker','换个说法',requests=['再试一次']))
                review_guard.resolve(state,empty('replan','修订权限',requests=['Reviewer 修订派单']))

    def test_issue_progress_count_survives_real_budget_resume(self):
        feedback=lambda n:message('revise',requests=[f'同一缺口的新表述{n}'],
            progress={'issue_key':'stable-lifecycle-gap','kind':'none','evidence':[]})
        worker=ProtocolProvider('worker',[message('submit'),message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned(),feedback(1)])
        report=self.monitor(worker,reviewer,max_agent_calls=4).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        saved=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(next(iter(saved['review_guard']['entries'].values()))['issue_no_progress'],1)
        def inspect(context):
            self.assertEqual(context['review_arbitration']['issue_key'],'stable-lifecycle-gap')
            self.assertEqual(context['review_arbitration']['issue_no_progress'],3)
        worker=ProtocolProvider('worker',[message('submit'),message('submit')])
        reviewer=ProtocolProvider('reviewer',[feedback(2),feedback(3),
            {**message('retry_worker',requests=['Worker 最小修复并提供新结果']),'inspect':inspect},
            message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True,max_agent_calls=20).run()
        self.assertEqual(report.status,'done',report.summary)
        final=json.loads((self.run/'state.json').read_text())
        self.assertEqual(final['usage']['agent_calls'],10)
    def test_thresholds_are_configurable_and_persist_across_restart(self):
        from auto_monitor.quality import policy
        configured=policy({'review_limits':{'same_candidate':2,'planning':2,'total':5}})
        host=SimpleNamespace(requirement_cycles=[],function_tasks=SimpleNamespace(current={'id':'A'}),
                             config=SimpleNamespace(quality_policy=configured),_event=lambda *a,**k:None)
        state={'phase':'review','round':1,'candidate_id':'same'}
        review_guard.observe(host,state,'review',empty('revise','反馈',requests=['一次']))
        restored=json.loads(json.dumps(state))
        host.config.quality_policy={}
        review_guard.observe(host,restored,'review',empty('revise','不同反馈',requests=['两次']))
        self.assertTrue(review_guard.activate(host,restored))
        self.assertEqual(restored['review_arbitration']['same_candidate'],2)
        self.assertEqual(restored['review_arbitration']['limits']['same_candidate'],2)
        with self.assertRaises(ValueError):policy({'review_limits':{'planning':0}})
    def setUp(self):
        # These tests isolate promotion/recovery or review arbitration; code-stage
        # artifacts and end-to-end approval are exercised by test_development_sequence.
        from unittest.mock import patch
        for operation in ('validate_plan', 'prepare', 'check'):
            self.enterContext(patch('auto_monitor.development_sequence.' + operation, return_value=None))
        temporary=tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root=Path(temporary.name)
        self.run=self.root/'run'
        (self.root/'app.py').write_text('def parse_input(): return 42\n')
        self.final={**task('FINAL','app.py',scope='requirement'),
                    'criterion_ids':['main:1'],'boundaries':['实现约定行为']}

    def monitor(self,worker,reviewer,**extra):
        options=dict(workflow='review-first',pipeline_mode='protocol',function_dispatch=True,
            full_function_plan=True,run_dir=self.run,git_history='off',retry_delay_s=0,
            max_rounds=30,max_agent_calls=100,referee=False)
        options.update(extra)
        return Supervisor(RunConfig('实现需求',self.root,worker,reviewer=reviewer,**options),log=lambda _:None)

    def planned(self):
        return message('dispatch',plan=[self.final],modules=_verdict('continue')['modules'])

    def test_eleven_rejections_trigger_independent_referee_even_when_optional_referee_disabled(self):
        worker=ProtocolProvider('worker',[
            {**message('submit'), 'execute': lambda _, i=i: f'Path({str(self.root/"app.py")!r}).write_text("def parse_input(): return {i}\\n")'}
            for i in range(12)])
        observed=[]
        def inspect(context):
            arbitration=context['review_arbitration']
            self.assertEqual(arbitration['since_arbitration'],11)
            self.assertEqual(len(arbitration['history']),11)
            self.assertEqual(arbitration['task_id'],'FINAL')
            observed.append(context['stage'])
        reviewer=ProtocolProvider('reviewer',[self.planned(),
            *[message('revise',requests=[f'修复具体问题{i}']) for i in range(11)],
            {**message('retry_worker',requests=['Worker 修复具体错误，保留历史结果，返回实际测试日志']),'inspect':inspect},
            message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(observed,['recover'])
        self.assertEqual(len(worker.calls),12)
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['review_arbitration']['status'],'decided')
        self.assertEqual(state['review_arbitration']['since_arbitration'],11)
        self.assertFalse(state['review_guard']['entries'])

    def test_identical_candidate_and_feedback_arbitrate_on_third_rejection(self):
        worker=ProtocolProvider('worker',[message('submit') for _ in range(4)])
        reviewer=ProtocolProvider('reviewer',[self.planned(),
            *[message('revise',requests=['补齐同一份实际退出码']) for _ in range(3)],
            message('retry_worker',requests=['Worker 沿原日志补齐退出码，不重新采集已通过项目']),
            message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['review_arbitration']['identical'],3)
        self.assertIn('相同问题',state['review_arbitration']['reason'])

    def test_counts_survive_budget_stop_and_resume_without_repeating_accepted_work(self):
        worker=ProtocolProvider('worker',[
            {**message('submit'), 'execute': lambda _, i=i: f'Path({str(self.root/"app.py")!r}).write_text("def parse_input(): return {i}\\n")'}
            for i in range(10)])
        reviewer=ProtocolProvider('reviewer',[self.planned(),
            *[message('revise',requests=[f'具体修复{i}']) for i in range(10)]])
        report=self.monitor(worker,reviewer,max_agent_calls=21).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        saved=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(next(iter(saved['review_guard']['entries'].values()))['since_arbitration'],10)
        worker=ProtocolProvider('worker',[message('submit'),message('submit')])
        reviewer=ProtocolProvider('reviewer',[message('revise',requests=['最后的具体问题']),
            message('retry_worker',requests=['Worker 最小修复并返回同候选检查']),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True,max_agent_calls=30).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),2)

    def test_planning_and_coverage_ping_pong_arbitrates_before_any_worker_dispatch(self):
        entries=[{**self.final,'id':f'T{i}','delivery_scope':'function' if i<3 else 'requirement'} for i in range(1,4)]
        proposal=message('dispatch',plan=entries,modules=_verdict('continue')['modules'])
        scripts=[]
        for i in range(3):
            scripts.extend([proposal.copy(),message('revise',requests=[f'补齐范围{i}'])])
        def inspect(context):
            self.assertFalse(worker.calls)
            self.assertEqual(context['review_arbitration']['since_arbitration'],3)
        scripts.extend([{**message('replan',requests=['Reviewer 只补缺失边界，保留已满足草案']),'inspect':inspect},
                        proposal.copy(),message('accept'),*[message('accept',module_ids=['main']) for _ in entries]])
        worker=ProtocolProvider('worker',[message('submit') for _ in entries])
        reviewer=ProtocolProvider('reviewer',scripts)
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),3)

    def test_counters_do_not_reset_for_candidate_or_input_changes_and_merge_has_own_scope(self):
        host=SimpleNamespace(requirement_cycles=[],function_tasks=SimpleNamespace(current={'id':'A'}),_event=lambda *a,**k:None)
        state={'phase':'merge_execute','round':1,'candidate_id':'one','input_revision':'old','main_merge':{'candidate_id':'merge'}}
        for i in range(10):
            state.update(candidate_id=str(i),input_revision=str(i))
            review_guard.observe(host,state,'review',empty('revise','反馈',requests=[str(i)]))
        self.assertNotIn('review_arbitration_pending',state)
        review_guard.observe(host,state,'merge_review',empty('revise','反馈',requests=['合并问题']))
        self.assertEqual(len(state['review_guard']['entries']),2)
        review_guard.observe(host,state,'review',empty('revise','反馈',requests=['第11次']))
        self.assertTrue(review_guard.activate(host,state))
        self.assertEqual(state['phase'],'recover')
        self.assertEqual(state['review_arbitration']['since_arbitration'],11)
        with self.assertRaisesRegex(ValueError,'具体责任角色'):
            review_guard.resolve(state,empty('retry_worker','继续'))
        review_guard.resolve(state,empty('retry_worker','沿原范围修复',requests=['Worker 修复错误并返回日志']))
        self.assertEqual(state['review_arbitration']['status'],'decided')
        row=state['review_guard']['entries'][state['review_arbitration']['key']]
        self.assertEqual(row['arbitrations'],1)
        self.assertEqual(row['total'],11)
        self.assertEqual(row['since_arbitration'],0)
        self.run.mkdir()
        write_json(self.run/'protocol-pipeline.json',state)
        view=presentation(self.run,{'pipeline_mode':'protocol'})
        self.assertEqual(view['review_arbitration']['status'],'decided')
        self.assertEqual(len(view['review_guard']),2)

    def test_format_errors_accumulate_across_existing_retry_boundaries(self):
        host=SimpleNamespace(requirement_cycles=[],function_tasks=SimpleNamespace(current=None),_event=lambda *a,**k:None)
        state={'phase':'plan','round':1,'format_error':'旧格式错误','format_attempts':2}
        for i in range(10):
            review_guard.observe(host,state,'plan',error='依赖错误',log=f'{i}-plan.md')
            self.assertFalse(review_guard.activate(host,state))
        review_guard.observe(host,state,'plan',error='依赖错误',log='11-plan.md')
        self.assertTrue(review_guard.activate(host,state))
        self.assertEqual(state['phase'],'recover')
        self.assertNotIn('format_error',state)
        self.assertEqual(state['review_arbitration']['total'],11)

    def test_same_candidate_with_differently_worded_feedback_still_arbitrates(self):
        worker=ProtocolProvider('worker',[message('submit') for _ in range(4)])
        def inspect(context):
            self.assertEqual(context['review_arbitration']['same_candidate'],3)
            self.assertEqual(context['review_arbitration']['identical'],1)
            saved=json.loads((self.run/'state.json').read_text())
            self.assertEqual(saved['no_progress_turns'],2)
        reviewer=ProtocolProvider('reviewer',[self.planned(),
            *[message('revise',requests=[f'核对不同说明{i}']) for i in range(3)],
            {**message('retry_worker',requests=['Worker 修复已定位入口，不再重复原检查']),'inspect':inspect},
            message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)

    def test_repeated_merge_arbitration_cannot_return_to_same_readonly_loop(self):
        host=SimpleNamespace(requirement_cycles=[],function_tasks=SimpleNamespace(current={'id':'A'}),_event=lambda *a,**k:None)
        state={'phase':'merge_review','round':1,'main_merge':{'candidate_id':'exact-merge'}}
        for cycle in range(2):
            for index in range(3):
                review_guard.observe(host,state,'merge_review',empty('revise','源码需修复',requests=[f'修复缺陷{index}']))
            self.assertTrue(review_guard.activate(host,state))
            retry=empty('retry_worker','继续验证',requests=['Worker 修复源码'])
            if cycle == 0:
                review_guard.resolve(state,retry)
            else:
                with self.assertRaisesRegex(ValueError,'只读验证循环'):
                    review_guard.resolve(state,retry)
                review_guard.resolve(state,empty('replan','安排实现修复',requests=['Reviewer 派发源码修复']))
