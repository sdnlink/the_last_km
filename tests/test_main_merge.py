import json
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from auto_monitor import main_merge
from auto_monitor.workspace import workspace_fingerprint
from tests import test_protocol_pipeline as harness

ProtocolProvider=harness.ProtocolProvider
message=harness.message


def git(root,*args):
    return subprocess.check_output(['git','-C',str(root),*args],stderr=subprocess.PIPE,text=True).strip()


class MainMergeTests(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory();self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)/'project';self.root.mkdir()
        self.run=Path(tmp.name)/'run';self.run.mkdir()
        self.artifacts=Path(tmp.name)/'artifacts';self.artifacts.mkdir()
        git(self.root,'init','-q');git(self.root,'config','user.name','Test');git(self.root,'config','user.email','test@local')
        (self.root/'app.py').write_text('initial\n');git(self.root,'add','.')
        git(self.root,'commit','-qm','初始版本');git(self.root,'branch','-M','main')
        self.initial=git(self.root,'rev-parse','HEAD')
        git(self.root,'checkout','-qb','task')
        (self.root/'app.py').write_text('verified task\n');git(self.root,'commit','-qam','任务实现')
        self.source=git(self.root,'rev-parse','HEAD')

    def plan(self):
        return main_merge.prepare(self.root,self.run,self.artifacts,self.source)

    def test_preparation_never_advances_main_and_apply_is_idempotent(self):
        plan=self.plan();self.assertEqual(git(self.root,'rev-parse','main'),self.initial)
        self.assertEqual((Path(plan['source_directory'])/'app.py').read_text(),'verified task\n')
        main_merge.apply(self.root,self.run,plan,boundary=lambda:True)
        self.assertEqual(git(self.root,'rev-parse','main'),plan['commit'])
        self.assertEqual(main_merge.apply(self.root,self.run,plan,boundary=lambda:True)['status'],'merged')
        self.assertEqual(git(self.root,'symbolic-ref','--short','HEAD'),'task')

    def test_missing_main_is_created_only_after_verification(self):
        git(self.root,'branch','-D','main');plan=self.plan()
        self.assertFalse(main_merge.git(self.root,'rev-parse','--verify','main',check=False))
        main_merge.apply(self.root,self.run,plan,boundary=lambda:True)
        self.assertEqual(git(self.root,'rev-parse','main'),self.source)

    def test_recorded_master_target_updates_its_worktree_and_preserves_other_branches(self):
        git(self.root,'branch','master',self.initial)
        target=self.root.parent/'master-worktree'
        git(self.root,'worktree','add',str(target),'master')
        (target/'draft.txt').write_text('user draft\n')
        plan=main_merge.prepare(self.root,self.run,self.artifacts,self.source,target_ref='refs/heads/master')
        self.assertEqual(plan['commit'],self.source)
        self.assertEqual(plan['target_ref'],'refs/heads/master')
        self.assertEqual(git(target,'rev-parse','HEAD'),self.initial)
        main_merge.apply(self.root,self.run,plan,boundary=lambda:True)
        self.assertEqual(git(target,'rev-parse','HEAD'),self.source)
        self.assertEqual((target/'app.py').read_text(),'verified task\n')
        self.assertEqual((target/'draft.txt').read_text(),'user draft\n')
        self.assertEqual(git(self.root,'rev-parse','main'),self.initial)

    def test_main_change_invalidates_the_verified_candidate(self):
        plan=self.plan()
        git(self.root,'commit','--allow-empty','-qm','目标分支的独立更新')
        updated=git(self.root,'rev-parse','HEAD')
        git(self.root,'update-ref','refs/heads/main',updated,self.initial)
        with self.assertRaises(main_merge.MergeInputsChanged):
            main_merge.apply(self.root,self.run,plan,boundary=lambda:True)
        self.assertEqual(git(self.root,'rev-parse','main'),updated)

    def test_stop_before_update_preserves_main_and_verification_candidate(self):
        plan=self.plan()
        with self.assertRaises(main_merge.MergeInputsChanged):
            main_merge.apply(self.root,self.run,plan,boundary=lambda:False)
        self.assertEqual(git(self.root,'rev-parse','main'),self.initial)
        self.assertTrue(Path(plan['source_directory']).is_dir())

    def test_checked_out_main_retains_staged_and_unstaged_changes(self):
        target=Path(self.root.parent)/'main';git(self.root,'worktree','add',str(target),'main')
        plan=self.plan();(target/'app.py').write_text('human draft\n')
        git(target,'add','app.py');(target/'app.py').write_text('more human edits\n')
        with self.assertRaises(main_merge.MainWorkspaceBusy):
            main_merge.apply(self.root,self.run,plan,boundary=lambda:True)
        self.assertEqual(git(target,'show',':app.py'),'human draft')
        self.assertEqual((target/'app.py').read_text(),'more human edits\n')
        self.assertEqual(git(target,'rev-parse','HEAD'),self.initial)
        self.assertFalse(main_merge.ready(self.root,plan))

    def test_conflict_leaves_main_and_original_worktree_unchanged(self):
        git(self.root,'checkout','main');(self.root/'app.py').write_text('main change\n')
        git(self.root,'commit','-qam','主分支变更');head=git(self.root,'rev-parse','HEAD')
        git(self.root,'checkout','task');fingerprint=workspace_fingerprint(self.root)
        with self.assertRaises(main_merge.MergeInputsChanged):self.plan()
        self.assertEqual(git(self.root,'rev-parse','main'),head)
        self.assertEqual(workspace_fingerprint(self.root),fingerprint)

    def test_diverged_main_merge_contains_both_sides_and_clean_main_worktree_updates(self):
        git(self.root,'checkout','main');(self.root/'other.py').write_text('main feature\n')
        git(self.root,'add','.');git(self.root,'commit','-qm','主分支独立功能')
        git(self.root,'checkout','task')
        target=Path(self.root.parent)/'main';git(self.root,'worktree','add',str(target),'main')
        plan=self.plan()
        self.assertEqual((Path(plan['source_directory'])/'other.py').read_text(),'main feature\n')
        self.assertEqual((Path(plan['source_directory'])/'app.py').read_text(),'verified task\n')
        main_merge.apply(self.root,self.run,plan,boundary=lambda:True)
        self.assertEqual(git(target,'rev-parse','HEAD'),plan['commit'])
        self.assertEqual((target/'app.py').read_text(),'verified task\n')

    def test_subproject_verification_uses_the_matching_subdirectory_of_merged_worktree(self):
        sub=self.root/'service';sub.mkdir();(sub/'app.py').write_text('subproject\n')
        git(self.root,'add','.');git(self.root,'commit','-qm','子项目实现')
        commit=git(self.root,'rev-parse','HEAD')
        plan=main_merge.prepare(sub,self.run,self.artifacts,commit)
        self.assertEqual(Path(plan['source_directory']).name,'service')
        self.assertEqual((Path(plan['source_directory'])/'app.py').read_text(),'subproject\n')
        main_merge.apply(sub,self.run,plan,boundary=lambda:True)
        self.assertEqual(git(self.root,'show','main:service/app.py'),'subproject')


class MainMergePipelineTests(unittest.TestCase):
    setUp=harness.ProtocolPipelineTests.setUp
    monitor=harness.ProtocolPipelineTests.monitor
    planned=harness.ProtocolPipelineTests.planned

    def init_task(self):
        (self.root/'.gitignore').write_text('run/\n__pycache__/\n')
        git(self.root,'init','-q');git(self.root,'add','.')
        git(self.root,'-c','user.name=Test','-c','user.email=test@local','commit','-qm','初始版本')
        git(self.root,'branch','-M','main');before=git(self.root,'rev-parse','main')
        git(self.root,'checkout','-qb','task')
        return before

    def init_parallel_task(self):
        from auto_monitor import project_workspace
        self.init_task()
        git(self.root,'checkout','main')
        git(self.root,'branch','-m','main','master')
        original=self.root
        temporary=tempfile.TemporaryDirectory();self.addCleanup(temporary.cleanup)
        with patch.object(project_workspace,'state_root',return_value=Path(temporary.name)):
            manifest=project_workspace.create(original,self.run,'a'*32,'原分支合并',[],[],[])
        self.root=Path(manifest['cwd'])
        self.source=self.root/'app.py'
        return original

    def test_parallel_task_merges_back_into_recorded_master(self):
        original=self.init_parallel_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),message('accept')])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(original,'rev-parse','master'),git(self.root,'rev-parse','HEAD'))
        self.assertEqual((original/'app.py').read_text(),'def parse_input(): return 99\n')
        self.assertFalse(main_merge.git(original,'rev-parse','--verify','main',check=False))

    def test_resume_old_main_candidate_rebinds_master_and_exposes_existing_results(self):
        original=self.init_parallel_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        with patch('auto_monitor.main_merge_flow.target_ref',return_value='refs/heads/main'):
            report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,max_agent_calls=4).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        old=json.loads((self.run/'protocol-pipeline.json').read_text())['main_merge']
        def reused(context):
            self.assertEqual(context['stage'],'merge_execute')
            self.assertEqual(context['main_merge']['target_ref'],'refs/heads/master')
            self.assertEqual(context['main_merge']['commit'],old['commit'])
            self.assertEqual(context['main_merge']['previous_verification']['worker_report'],old['worker_report'])
            self.assertEqual(context['pending_publication']['source_commit'],old['source_commit'])
        worker=ProtocolProvider('worker',[{**message('submit',execution_results=[self.result()]),'inspect':reused}])
        reviewer=ProtocolProvider('reviewer',[message('accept')])
        report=self.monitor(worker,reviewer,resume=True,git_history='required',auto_merge_main=None,max_agent_calls=8).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(original,'rev-parse','master'),old['source_commit'])
        self.assertFalse(main_merge.git(original,'rev-parse','--verify','main',check=False))
        self.assertEqual(len(worker.calls),1)

    def result(self,status='passed'):
        return {'check_id':'merged-check','command':'verify exact merged commit','status':status,
                'exit_code':0 if status=='passed' else 1,'stdout':'','stderr':'','artifacts':[]}

    def implement(self,value):
        return {**message('submit'),'execute':lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return {value}\\n")'}

    def test_readonly_merge_worker_can_request_implementation_repair_and_remerge(self):
        before=self.init_task()
        def replanning(context):
            self.assertEqual(context['stage'],'plan')
            self.assertTrue(context['pending_publication']['repair_required'])
            self.assertEqual(context['merge_repair_proposal']['action'],'replan')
            self.assertEqual(git(self.root,'rev-parse','main'),before)
        worker=ProtocolProvider('worker',[self.implement(99),
            message('replan',summary='合并检查需要源码修复',requests=['Worker 修复 app.py 的失败场景'],
                    evidence=['精确候选检查实际失败'],execution_results=[self.result('failed')]),
            self.implement(100),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),
            message('replan',requests=['Reviewer 为实际合并失败安排源码修复']),
            {**self.planned(),'inspect':replanning},message('accept',module_ids=['main']),message('accept')])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,referee=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 100')
        self.assertEqual(len(worker.calls),4)

    def test_merge_replan_without_referee_waits_across_restart_before_saved_ruling(self):
        before = self.init_task()
        monitor = None
        def amend(context):
            monitor.directions.append('保留已有提交，核对合并候选的失败后继续')
        worker = ProtocolProvider('worker', [self.implement(99),
            {**message('replan', requests=['需要有写权限的实现修复'], evidence=['合并候选检查失败'],
                    execution_results=[self.result('failed')]), 'inspect': amend}])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', module_ids=['main'])])
        monitor = self.monitor(worker, reviewer, git_history='required', auto_merge_main=True, referee=False)
        report = monitor.run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(len(reviewer.calls), 2)
        state_path = self.run/'protocol-pipeline.json'
        state = json.loads(state_path.read_text())
        self.assertEqual(state['resume_phase'], 'recover')
        self.assertEqual(state['failed_stage'], 'merge_execute')
        self.assertNotIn('merge_repair_proposal', state)
        self.assertEqual(git(self.root, 'rev-parse', 'main'), before)
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(worker, reviewer, resume=True, git_history='required',
                              auto_merge_main=None, referee=False).run()
        self.assertEqual(report.status, 'action_required')
        self.assertFalse(worker.calls)
        self.assertFalse(reviewer.calls)
        def arbitrate(context):
            self.assertEqual(context['stage'], 'recover')
            self.assertEqual(context['main_merge']['worker_report']['action'], 'replan')
            self.assertEqual(git(self.root, 'rev-parse', 'main'), before)
        # retry_reviewer cannot consume the older implementation submit while
        # the actual merge Worker has declared that candidate blocked.
        reviewer = ProtocolProvider('reviewer', [
            {**message('retry_reviewer', requests=['直接复审']), 'inspect': arbitrate},
            message('wait', wait_condition='等待人工确定源码修复范围')])
        report = self.monitor(worker, reviewer, resume=True, git_history='required',
                              auto_merge_main=None, referee=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(reviewer.calls), 2)
        self.assertFalse(worker.calls)
        self.assertIn('当前没有对应 Worker 报告', reviewer.calls[-1]['prompt'])
        self.assertEqual(git(self.root, 'rev-parse', 'main'), before)
        def retry_merge(context):
            self.assertEqual(context['stage'], 'merge_execute')
            self.assertEqual(context['main_merge']['candidate_id'], state['main_merge']['candidate_id'])
        worker = ProtocolProvider('worker', [{**message('submit', execution_results=[self.result()]),
                                              'inspect': retry_merge}])
        reviewer = ProtocolProvider('reviewer', [message('retry_worker', requests=['在原合并候选补齐检查']),
            message('accept'), message('wait', wait_condition='等待新增要求的规划确认'),
            message('wait', wait_condition='等待新增要求的规划确认')])
        report = self.monitor(worker, reviewer, resume=True, git_history='required',
                              auto_merge_main=None, referee=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(len(reviewer.calls), 4)
        self.assertEqual(len(json.loads(state_path.read_text())['routing']['function_tasks']['accepted']), 1)
        self.assertEqual(git(self.root, 'show', 'main:app.py'), 'def parse_input(): return 99')

    def test_merge_worker_wait_does_not_start_review_or_advance_target(self):
        before = self.init_task()
        worker = ProtocolProvider('worker', [self.implement(99),
            message('wait', wait_condition='等待可用的测试环境')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', module_ids=['main'])])
        report = self.monitor(worker, reviewer, git_history='required', auto_merge_main=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        state = json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['resume_phase'], 'merge_execute')
        self.assertEqual(state['main_merge']['worker_report']['action'], 'wait')
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(len(reviewer.calls), 2)
        self.assertEqual(git(self.root, 'rev-parse', 'main'), before)

    def _assert_merge_format_stop_and_recovery(self, phase):
        before = self.init_task()
        bad = [message('invalid') for _ in range(3)]
        worker = ProtocolProvider('worker', [self.implement(99), *(bad if phase == 'merge_execute' else [
            message('submit', execution_results=[self.result()])])])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', module_ids=['main']),
            *([] if phase == 'merge_execute' else bad)])
        report = self.monitor(worker, reviewer, git_history='required', auto_merge_main=True, referee=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(worker.calls), 4 if phase == 'merge_execute' else 2)
        self.assertEqual(len(reviewer.calls), 2 if phase == 'merge_execute' else 5)
        state_path = self.run/'protocol-pipeline.json'
        state = json.loads(state_path.read_text())
        self.assertEqual(state['main_merge']['format_attempts'], 3)
        self.assertEqual(state['main_merge']['format_stage'], phase)
        self.assertEqual(git(self.root, 'rev-parse', 'main'), before)
        from auto_monitor.storage import write_json
        # Legacy checkpoints retain resume_phase but lack format_stage.
        state['main_merge'].pop('format_stage')
        write_json(state_path, state, durable=True)
        for _ in range(2):
            replay_worker = ProtocolProvider('worker', [])
            replay_reviewer = ProtocolProvider('reviewer', [])
            report = self.monitor(replay_worker, replay_reviewer, git_history='required',
                                  auto_merge_main=None, resume=True, referee=True).run()
            self.assertEqual(report.status, 'action_required', report.summary)
            self.assertFalse(replay_worker.calls)
            self.assertFalse(replay_reviewer.calls)
            self.assertEqual(json.loads(state_path.read_text())['main_merge']['format_attempts'], 3)
        # An old checkpoint that lost the role stage must stop for manual
        # repair instead of treating a Referee report as format correction.
        unknown = json.loads(json.dumps(state))
        unknown.update(phase='recover', resume_phase='recover')
        unknown['captured_turn'] = {'stage': 'recover', 'round': state['round'], 'turn': {'text': '{}'}}
        write_json(state_path, unknown, durable=True)
        replay_worker = ProtocolProvider('worker', [])
        replay_reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(replay_worker, replay_reviewer, git_history='required',
                              auto_merge_main=None, resume=True, referee=True).run()
        self.assertEqual(report.status, 'action_required')
        self.assertFalse(replay_worker.calls)
        self.assertFalse(replay_reviewer.calls)
        corrected = message('submit' if phase == 'merge_execute' else 'accept',
                            execution_results=[self.result()])['verdict']
        corrected.update(task_id=self.final['id'], candidate_id=state['main_merge']['candidate_id'],
                         input_revision=state['input_revision'])
        output = self.run/'manual-merge-result.json'
        output.write_text(json.dumps(corrected))
        state['captured_turn'] = {'stage': phase, 'round': state['round'], 'turn': {
            'text': json.dumps(corrected), 'session_id': 'saved-merge-result', 'exit_code': 0,
            'timed_out': False, 'elapsed_s': 0.01, 'output_path': str(output),
            'command': [], 'structured': True, 'stderr': '', 'interruption': ''}}
        invalid = json.loads(json.dumps(state))
        invalid['captured_turn']['turn']['text'] = '{}'
        write_json(state_path, invalid, durable=True)
        replay_worker = ProtocolProvider('worker', [])
        replay_reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(replay_worker, replay_reviewer, git_history='required',
                              auto_merge_main=None, resume=True, referee=True).run()
        self.assertEqual(report.status, 'action_required')
        self.assertFalse(replay_worker.calls)
        self.assertFalse(replay_reviewer.calls)
        state['main_merge']['format_attempts'] = json.loads(state_path.read_text())['main_merge']['format_attempts']
        self.assertEqual(state['main_merge']['format_attempts'], 4)
        write_json(state_path, state, durable=True)
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [message('accept')] if phase == 'merge_execute' else [])
        report = self.monitor(worker, reviewer, git_history='required', auto_merge_main=None,
                              resume=True, referee=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertFalse(worker.calls)
        self.assertEqual(len(reviewer.calls), 1 if phase == 'merge_execute' else 0)
        self.assertEqual(git(self.root, 'show', 'main:app.py'), 'def parse_input(): return 99')

    def test_merge_worker_format_exhaustion_persists_until_saved_valid_report(self):
        self._assert_merge_format_stop_and_recovery('merge_execute')

    def test_merge_reviewer_format_exhaustion_persists_until_saved_valid_report(self):
        self._assert_merge_format_stop_and_recovery('merge_review')
    def test_each_accepted_commit_is_verified_before_merging_into_main(self):
        (self.root/'.gitignore').write_text('run/\n__pycache__/\n')
        git(self.root,'init','-q');git(self.root,'add','.')
        git(self.root,'-c','user.name=Test','-c','user.email=test@local','commit','-qm','初始版本')
        git(self.root,'branch','-M','main');before=git(self.root,'rev-parse','main')
        git(self.root,'checkout','-qb','task')
        def verify(context):
            plan=context['main_merge'];self.assertEqual(git(self.root,'rev-parse','main'),before)
            self.assertNotEqual(git(self.root,'rev-parse','HEAD'),before)
            self.assertEqual((Path(plan['source_directory'])/'app.py').read_text(),'def parse_input(): return 99\n')
            return f'assert Path.cwd() == Path({plan["source_directory"]!r})\nPath({str(Path(context["execution_root"])/"stdout.txt")!r}).write_text("verified merged commit")'
        passed={'check_id':'merged-check','command':'verify merged commit','status':'passed','exit_code':0,
                'stdout':'stdout.txt','stderr':'','artifacts':[]}
        worker=ProtocolProvider('worker',[
            {**message('submit'),'execute':lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return 99\\n")'},
            {**message('submit',execution_results=[passed]),'execute':verify}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),message('accept')])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 99')
        self.assertEqual(len(worker.calls),2)
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['main_merge']['status'],'merged')

    def test_failed_merge_check_goes_back_to_worker_and_main_moves_only_after_revalidation(self):
        before=self.init_task()
        def remains_old(context):self.assertEqual(git(self.root,'rev-parse','main'),before)
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result('failed')]),
            {**self.implement(100),'inspect':remains_old},message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept'),
            message('dispatch',plan=[self.final],requests=['修复 main 合并验证失败']),
            self.planned(),message('accept',module_ids=['main']),message('accept')])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 100')
        self.assertEqual(len(worker.calls),4)

    def test_merge_evidence_revision_preserves_candidate_results_and_source_approval(self):
        before=self.init_task()
        original={}
        def remember(context):
            original.update(context['main_merge'])
        def check_revision(context):
            self.assertEqual(context['stage'],'merge_execute')
            self.assertEqual(context['main_merge']['commit'],original['commit'])
            self.assertEqual(context['execution_root'],original['execution_root'])
            self.assertEqual(context['worker_report']['execution_results'],[self.result()])
            self.assertEqual(context['reviewer_report']['action'],'revise')
            self.assertEqual(context['merge_requests'],['补充已有输出的行号'])
            self.assertEqual(context['pending_publication']['source_commit'],original['source_commit'])
            self.assertEqual(context['pending_publication']['reviewer_report']['action'],'accept')
            self.assertEqual(git(self.root,'rev-parse','main'),before)
        worker=ProtocolProvider('worker',[self.implement(99),
            {**message('submit',execution_results=[self.result()]),'inspect':remember},
            {**message('submit',execution_results=[self.result()]),'inspect':check_revision}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),
            message('revise',requests=['补充已有输出的行号']),message('accept')])
        from auto_monitor import protocol_pipeline
        with patch.object(protocol_pipeline,'_publish',wraps=protocol_pipeline._publish) as publish:
            report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(publish.call_count,1)
        self.assertEqual(report.status,'done',report.summary)
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['main_merge']['commit'],original['commit'])
        self.assertEqual(len(state['routing']['function_tasks']['accepted']),1)
        self.assertEqual(sum(record.role=='worker' for record in report.records),1)
        self.assertNotIn('pending_publication',state)

    def test_amendment_during_merge_review_preserves_explicit_source_repair(self):
        self.init_task()
        monitor=None
        def amend(context):
            self.assertEqual(context['stage'],'merge_review')
            monitor.directions.append('修复合并检查的问题后继续完成需求')
        def replan(context):
            self.assertEqual(context['stage'],'plan')
            self.assertEqual(context['merge_repair_proposal']['action'],'dispatch')
            self.assertEqual(context['main_merge']['requests'],['修复实际检查发现的问题'])
            self.assertNotEqual(context['merge_repair_proposal']['input_revision'],context['input_revision'])
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result('failed')]),
            self.implement(100),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept'),
            {**message('dispatch',plan=[self.final],requests=['修复实际检查发现的问题']),'inspect':amend},
            {**self.planned(),'inspect':replan},message('accept',module_ids=['main']),message('accept')])
        monitor=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True)
        report=monitor.run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),4)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 100')

    def test_repeated_merge_reviews_arbitrate_and_return_to_same_merge_candidate(self):
        before=self.init_task()
        saved={}
        def check_arbitration(context):
            self.assertEqual(context['stage'],'recover')
            self.assertEqual(context['review_arbitration']['stage'],'merge_review')
            self.assertEqual(context['review_arbitration']['identical'],3)
            self.assertEqual(git(self.root,'rev-parse','main'),before)
            saved.update(context['main_merge'])
        def check_resume(context):
            self.assertEqual(context['stage'],'merge_review')
            self.assertEqual(context['main_merge']['commit'],saved['commit'])
            self.assertEqual(context['worker_report']['execution_results'],[self.result()])
        worker=ProtocolProvider('worker',[self.implement(99),
            *[message('submit',execution_results=[self.result()]) for _ in range(3)]])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),
            *[message('revise',requests=['核对同一合并日志行号']) for _ in range(3)],
            {**message('retry_reviewer',requests=['Reviewer 核对现有日志行号，保留实际执行结果，无需重跑']),'inspect':check_arbitration},
            {**message('accept'),'inspect':check_resume}])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,referee=False).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),4)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 99')
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['main_merge']['commit'],saved['commit'])

    def test_first_main_creation_is_explicit_in_merge_review(self):
        self.init_task()
        git(self.root,'branch','-D','main')
        def review(context):
            self.assertEqual(context['merge_operation'],'create_branch')
            plan=context['main_merge']
            self.assertEqual(plan['target_before'],'')
            self.assertEqual(plan['commit'],plan['source_commit'])
            self.assertFalse(main_merge.git(self.root,'rev-parse','--verify','main',check=False))
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),
            {**message('accept'),'inspect':review}])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 99')
        self.assertIn('accept 后程序才更新 ref',reviewer.calls[-1]['prompt'])

    def test_merge_review_resumes_saved_worker_result_without_rerunning_checks(self):
        before=self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,max_agent_calls=4).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        self.assertEqual(git(self.root,'rev-parse','main'),before)
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[message('accept')])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=None,
                            resume=True,max_agent_calls=6).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),0)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 99')

    def test_merge_transport_retry_receives_original_attempt_log_and_artifacts(self):
        self.init_task()
        def ran(context):
            return f'Path({str(Path(context["execution_root"])/"already-ran.txt")!r}).write_text("actual check completed")'
        def resumed(context):
            self.assertEqual(context['stage'],'merge_execute')
            self.assertIn('503', context['report_error'])
            self.assertEqual((Path(context['execution_root'])/'already-ran.txt').read_text(),'actual check completed')
            log=Path(context['previous_attempt_log'])
            self.assertTrue(log.is_file())
            self.assertIn('503',log.read_text())
            self.assertIsNone(context['worker_report'])
        failed={'verdict':{},'exit_code':1,'stderr':'HTTP 503 Service Unavailable','execute':ran}
        worker=ProtocolProvider('worker',[self.implement(99),failed,
            {**message('submit',execution_results=[self.result()]),'inspect':resumed}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),message('accept')])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),3)

    def test_old_merge_transport_checkpoint_backfills_last_attempt_log(self):
        self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),
            {'verdict':{},'exit_code':1,'stderr':'HTTP 503 Service Unavailable'}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,max_agent_calls=4).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        path=self.run/'protocol-pipeline.json'
        state=json.loads(path.read_text());state['main_merge'].pop('execute_attempt_log')
        path.write_text(json.dumps(state))
        def resumed(context):
            self.assertIn('503',Path(context['previous_attempt_log']).read_text())
        worker=ProtocolProvider('worker',[{**message('submit',execution_results=[self.result()]),'inspect':resumed}])
        reviewer=ProtocolProvider('reviewer',[message('accept')])
        report=self.monitor(worker,reviewer,resume=True,git_history='required',auto_merge_main=None,max_agent_calls=6).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),1)

    def test_amendment_during_merge_keeps_delivery_identity_then_runs_new_work(self):
        self.init_task()
        first={**self.final,'id':'IMPLEMENT','delivery_scope':'function'}
        followup={**self.final,'id':'NEW_REQUIREMENT','depends_on':[first['id']]}
        saved={}
        monitor=None
        def amend(context):
            self.assertEqual(context['stage'],'merge_execute')
            saved.update(context['main_merge'])
            monitor.directions.append('追加新要求，保留已提交的实现')
        def resumed(context):
            self.assertEqual(context['stage'],'merge_execute')
            self.assertEqual(context['task_id'],first['id'])
            journal=json.loads((self.run/'protocol-pipeline.json').read_text())
            self.assertEqual(journal['phase'],'merge_execute')
            self.assertEqual(journal['routing']['function_tasks']['current']['id'],first['id'])
            self.assertIn(followup['id'],[task['id'] for task in journal['routing']['function_plan']['tasks']])
            self.assertEqual(context['main_merge']['commit'],saved['commit'])
            self.assertEqual(context['worker_report']['execution_results'],[self.result()])
            self.assertNotEqual(context['worker_report']['input_revision'],context['input_revision'])
        def next_work(context):
            self.assertEqual(context['stage'],'execute')
            self.assertEqual(context['task_id'],followup['id'])
            self.assertEqual(git(self.root,'rev-parse','main'),saved['commit'])
            self.assertEqual([row['task']['id'] for row in context['accepted']],[first['id']])
        worker=ProtocolProvider('worker',[self.implement(99),
            {**message('submit',execution_results=[self.result()]),'inspect':amend},
            {**message('submit',execution_results=[self.result()]),'inspect':resumed},
            {**self.implement(100),'inspect':next_work},
            message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(first),message('accept'),
            self.planned(followup),message('accept'),message('accept',module_ids=['main']),message('accept')])
        monitor=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True)
        report=monitor.run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),5)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 100')

    def test_saved_delivery_recovers_from_stale_assignment_and_pruned_records(self):
        for legacy,phase in ((False,'execute'),(True,'review'),(False,'merge_execute'),(True,'merge_review'),(False,'merge_publish')):
            with self.subTest(legacy=legacy,phase=phase):
                # A separate repository for each checkpoint format.
                self.setUp()
                self.init_task()
                first={**self.final,'id':'IMPLEMENT','delivery_scope':'function'}
                next_task={**self.final,'id':'NEXT'}
                worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
                reviewer=ProtocolProvider('reviewer',[self.planned(first),message('accept')])
                report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,max_agent_calls=4).run()
                self.assertEqual(report.status,'budget_exceeded',report.summary)
                path=self.run/'protocol-pipeline.json'
                state=json.loads(path.read_text())
                commit=state['pending_publication']['source_commit']
                state.update(phase=phase,round=2)
                state['routing']['next_round']=3
                state['routing']['function_tasks']['current']=next_task
                state['routing']['function_plan']['tasks']=[next_task,first]
                if legacy:
                    state['pending_publication'].pop('task')
                    state['pending_publication'].pop('records')
                else:
                    state['routing']['records']=[]
                path.write_text(json.dumps(state))
                def verify_next(context):
                    self.assertEqual(context['stage'],'execute')
                    self.assertEqual(context['task_id'],next_task['id'])
                    self.assertEqual(git(self.root,'rev-parse','main'),commit)
                    self.assertEqual(context['accepted'][0]['round'],1)
                worker=ProtocolProvider('worker',[{**self.implement(100),'inspect':verify_next},
                    message('submit',execution_results=[self.result()])])
                reviewer=ProtocolProvider('reviewer',[message('accept'),message('accept',module_ids=['main']),message('accept')])
                report=self.monitor(worker,reviewer,resume=True,git_history='required',auto_merge_main=None,max_agent_calls=9).run()
                self.assertEqual(report.status,'done',report.summary)
                state=json.loads(path.read_text())
                self.assertEqual([row['round'] for row in state['routing']['function_tasks']['accepted']],[1,3])
                self.assertEqual(len(worker.calls),2)

    def test_final_delivery_with_new_input_requires_new_final_acceptance(self):
        self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,max_agent_calls=4).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        from auto_monitor.directions import Directions
        Directions(self.run).append('最终交付还需要增加新要求的验收')
        final={**self.final,'id':'LATEST_FINAL','depends_on':[self.final['id']]}
        worker=ProtocolProvider('worker',[self.implement(100),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[message('accept'),self.planned(final),
            message('accept',module_ids=['main']),message('accept')])
        report=self.monitor(worker,reviewer,resume=True,git_history='required',auto_merge_main=None,max_agent_calls=10).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),2)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 100')

    def test_unapproved_workspace_change_preserves_checkpoint_and_does_not_merge(self):
        before=self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,max_agent_calls=4).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        path=self.run/'protocol-pipeline.json'
        state=json.loads(path.read_text());state['phase']='execute'
        path.write_text(json.dumps(state))
        self.source.write_text('unreviewed user changes\n')
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[])
        report=self.monitor(worker,reviewer,resume=True,git_history='required',auto_merge_main=None,max_agent_calls=8).run()
        self.assertEqual(report.status,'action_required',report.summary)
        self.assertIn('工作区出现新的修改',report.summary)
        self.assertEqual(git(self.root,'rev-parse','main'),before)
        self.assertEqual(self.source.read_text(),'unreviewed user changes\n')
        self.assertFalse(worker.calls or reviewer.calls)

    def test_replanning_cannot_rewrite_or_retire_an_unfinished_delivery(self):
        from auto_monitor.protocol_pipeline import _plan
        from auto_monitor.function_tasks import validate
        monitor=self.monitor(ProtocolProvider('worker',[]),ProtocolProvider('reviewer',[]))
        task=validate(self.final)
        monitor.function_tasks.current=task
        state={'input_revision':'requirements-v1',
               'pending_publication':{'task_id':task['id'],'task':task}}
        changed={**task,'objective':'未经批准的新合同'}
        with self.assertRaisesRegex(ValueError,'合同不能改写'):
            _plan(monitor,message('dispatch',plan=[changed])['verdict'],state)
        with self.assertRaisesRegex(ValueError,'不能撤销'):
            _plan(monitor,message('dispatch',plan=[{**task,'id':'OTHER'}],retired_task_ids=[task['id']])['verdict'],state)
        state['plan_draft']={'input_revision':None,'plan':[changed]}
        _,tasks=_plan(monitor,message('dispatch',plan=[{'id':task['id']}])['verdict'],state)
        self.assertEqual(tasks,[task])
        state['merge_repair_proposal']={'action':'dispatch','requests':['修复合并检查发现的实现问题']}
        _,tasks=_plan(monitor,message('dispatch',plan=[changed])['verdict'],state)
        self.assertEqual(tasks[0]['objective'],changed['objective'])

    def test_history_retention_protects_original_delivery_records(self):
        from copy import deepcopy
        self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        monitor=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,max_agent_calls=4,keep_rounds=1)
        report=monitor.run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        records=list(report.records)
        later=deepcopy(records[-1]);later.index=20
        records.append(later)
        monitor._prune_history(records)
        self.assertEqual([(row.index,row.role) for row in records],[(1,'worker'),(1,'reviewer'),(20,'reviewer')])
        self.assertTrue((self.run/'001-worker-execution.json').is_file())

    def assert_merge_requires_passing_results(self,results):
        before=self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=results)])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept'),
            message('accept'),message('accept'),message('accept')])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'action_required',report.summary)
        self.assertEqual(git(self.root,'rev-parse','main'),before)

    def test_reviewer_cannot_merge_missing_worker_checks(self):
        self.assert_merge_requires_passing_results([])

    def test_reviewer_cannot_merge_failed_worker_checks(self):
        self.assert_merge_requires_passing_results([self.result('failed')])

    def test_merge_reviewer_foreign_fields_and_unknown_ids_cannot_publish_or_reuse(self):
        before = self.init_task()
        unknown_issue = [{'id': 'AUD-999', 'summary': '未经登记的关闭', 'evidence': ['app.py:1']}]
        worker = ProtocolProvider('worker', [self.implement(99), message('submit', execution_results=[self.result()])])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', module_ids=['main']),
            message('accept', module_ids=['UNKNOWN']), message('accept', issue_resolutions=unknown_issue),
            message('accept', plan=[self.final])])
        report = self.monitor(worker, reviewer, git_history='required', auto_merge_main=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(len(reviewer.calls), 5)
        self.assertEqual(git(self.root, 'rev-parse', 'main'), before)
        state_path = self.run/'protocol-pipeline.json'
        state = json.loads(state_path.read_text())
        self.assertFalse(state['routing']['function_tasks']['accepted'])
        self.assertEqual(state['main_merge']['format_attempts'], 3)
        bindings = {'task_id': self.final['id'], 'candidate_id': state['main_merge']['candidate_id'],
                    'input_revision': state['input_revision']}
        state['main_merge']['reviewer_report'] = message('accept', issue_resolutions=unknown_issue, **bindings)['verdict']
        output = self.run/'saved-merge-report.json'
        output.write_text('{}')
        state['captured_turn'] = {'stage': 'merge_review', 'round': state['round'], 'turn': {
            'text': '{}', 'session_id': 'saved-merge-result', 'exit_code': 0,
            'timed_out': False, 'elapsed_s': 0.01, 'output_path': str(output),
            'command': [], 'structured': True, 'stderr': '', 'interruption': ''}}
        from auto_monitor.storage import write_json
        write_json(state_path, state, durable=True)
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(worker, reviewer, git_history='required', auto_merge_main=None, resume=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertFalse(worker.calls or reviewer.calls)
        self.assertEqual(git(self.root, 'rev-parse', 'main'), before)
        state = json.loads(state_path.read_text())
        state['captured_turn'] = {'stage': 'merge_review', 'round': state['round'], 'turn': {
            'text': json.dumps(message('accept', **bindings)['verdict']), 'session_id': 'manual-correction',
            'exit_code': 0, 'timed_out': False, 'elapsed_s': 0.01, 'output_path': str(output),
            'command': [], 'structured': True, 'stderr': '', 'interruption': ''}}
        write_json(state_path, state, durable=True)
        report = self.monitor(worker, reviewer, git_history='required', auto_merge_main=None, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertFalse(worker.calls or reviewer.calls)
        self.assertEqual(git(self.root, 'show', 'main:app.py'), 'def parse_input(): return 99')

    def test_reviewer_selects_successful_retry_and_keeps_original_failure(self):
        self.init_task()
        failed=self.result('failed');passed=self.result()
        passed['artifacts']=['retry.stdout.txt']
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[failed,passed])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),
            message('accept',execution_results=[{**passed,'stdout':'已核对成功重试输出'}],
                    evidence=['缓存路径已修正，重试通过，原失败保留'])])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'done',report.summary)
        merge=json.loads((self.run/'protocol-pipeline.json').read_text())['main_merge']
        self.assertEqual(merge['worker_report']['execution_results'],[failed,passed])
        self.assertEqual(merge['accepted_execution_results'],[passed])
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 99')

    def test_resume_reuses_saved_merge_acceptance_after_report_validation_interruption(self):
        self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),message('accept')])
        with patch('auto_monitor.main_merge_flow._accepted_results',side_effect=ValueError('报告验证中断')):
            report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True,max_agent_calls=5).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[])
        report=self.monitor(worker,reviewer,resume=True,git_history='required',auto_merge_main=None,max_agent_calls=8).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls)+len(reviewer.calls),0)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 99')

    def test_reviewer_cannot_invent_passed_results_to_replace_failed_worker_record(self):
        before=self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result('failed')])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),
            *[message('accept',execution_results=[self.result()]) for _ in range(3)]])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'action_required',report.summary)
        self.assertEqual(git(self.root,'rev-parse','main'),before)

    def test_crash_after_main_update_resumes_without_new_roles_or_duplicate_merge(self):
        before=self.init_task()
        worker=ProtocolProvider('worker',[self.implement(99),message('submit',execution_results=[self.result()])])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main']),message('accept')])
        monitor=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True)
        event=monitor._event
        def crash(kind,**details):
            if kind=='main_merge_completed':raise SystemExit('crash after main update')
            return event(kind,**details)
        with patch.object(monitor,'_event',side_effect=crash),self.assertRaises(SystemExit):monitor.run()
        after=git(self.root,'rev-parse','main')
        self.assertNotEqual(after,before)
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[])
        report=self.monitor(worker,reviewer,git_history='required',resume=True,auto_merge_main=None).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(self.root,'rev-parse','main'),after)
        self.assertEqual(len(worker.calls)+len(reviewer.calls),0)

