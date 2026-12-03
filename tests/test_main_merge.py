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

    def test_main_change_invalidates_the_verified_candidate(self):
        plan=self.plan();git(self.root,'update-ref','refs/heads/main',self.source,self.initial)
        with self.assertRaises(main_merge.MergeInputsChanged):
            main_merge.apply(self.root,self.run,plan,boundary=lambda:True)
        self.assertEqual(git(self.root,'rev-parse','main'),self.source)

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

    def result(self,status='passed'):
        return {'check_id':'merged-check','command':'verify exact merged commit','status':status,
                'exit_code':0 if status=='passed' else 1,'stdout':'','stderr':'','artifacts':[]}

    def implement(self,value):
        return {**message('submit'),'execute':lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return {value}\\n")'}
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
            message('revise',requests=['修复 main 合并验证失败']),message('accept',module_ids=['main']),message('accept')])
        report=self.monitor(worker,reviewer,git_history='required',auto_merge_main=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(self.root,'show','main:app.py'),'def parse_input(): return 100')
        self.assertEqual(len(worker.calls),4)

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

