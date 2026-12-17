"""Console tasks automatically branch from a validated committed checkout."""
import os
import shlex
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.project_workspace import git, task_status
from console.acceptance import scan
from console.tasks import TaskError, TaskStore
from tests import test_project_workspace as fixtures


class ParallelCreationTests(unittest.TestCase):
    def setUp(self):
        # This suite isolates branch creation and publication from stage validation.
        for operation in ("validate_plan", "prepare", "check"):
            self.enterContext(patch("auto_monitor.development_sequence." + operation, return_value=None))
        fixtures.ProjectWorkspaceTests.setUp(self)
        binary = self.root/'bin'
        binary.mkdir()
        codex = binary/'codex'
        codex.write_text(f'#!{sys.executable}\nraise SystemExit("fixture only")\n')
        codex.chmod(0o700)
        env = patch.dict(os.environ,{'PATH':str(binary)+os.pathsep+os.environ['PATH']})
        env.start()
        self.addCleanup(env.stop)
        self.store = TaskStore(self.root/'data',self.source)

    def create(self,**kwargs):
        return self.store.create({'title':'parallel fixture','requirement':'Implement task behavior',
            'provider':'codex','reviewer':'codex','review_isolation':'provider','parallel_project':True,
            'function_dispatch':False,'verification_mode':'review_only',**kwargs})

    def test_create_tasks_without_file_scope_automatically_creates_independent_branches(self):
        a = self.create()
        b = self.create(task_scope=[])
        self.assertTrue(a['parallel_project'])
        self.assertEqual(a['project_cwd'],str(self.source))
        self.assertEqual(a['task_scope'],[])
        self.assertEqual(b['task_scope'],[])
        self.assertNotEqual(a['cwd'],b['cwd'])
        self.assertNotEqual(a['task_branch'],b['task_branch'])
        for task in (a,b):
            self.assertEqual(task['task_branch'],'refs/heads/auto-moniter-task/'+task['id'])
            self.assertEqual(git(task['cwd'],'symbolic-ref','HEAD'),task['task_branch'])
            self.assertEqual(git(task['cwd'],'rev-parse','HEAD'),self.baseline)
        self.assertTrue((Path(a['run_dir'])/'project-workspace.json').is_file())
        self.assertEqual(task_status(a['run_dir']),'queued')
        self.assertEqual(git(self.source,'rev-parse','HEAD'),self.baseline)
        self.assertEqual(len(self.store.task_summaries()['tasks']),2)

    def empty_project(self):
        root=self.root/'empty';root.mkdir()
        git(root,'init','-q')
        return root

    def test_empty_repository_creates_a_stable_baseline_and_parallel_tasks_without_identity(self):
        root=self.empty_project()
        git(root,'config','user.name','');git(root,'config','user.email','')
        git(root,'config','commit.gpgSign','true')
        source_ref=git(root,'symbolic-ref','HEAD')
        a=self.create(cwd=str(root),parallel_project=False,auto_merge_main=True)
        initial=git(root,'rev-parse','HEAD')
        b=self.create(cwd=str(root),auto_merge_main=True)
        self.assertEqual(git(root,'rev-parse','HEAD'),initial)
        self.assertEqual(git(root,'symbolic-ref','HEAD'),source_ref)
        self.assertEqual(git(root,'ls-tree','-r','HEAD'),'')
        self.assertEqual(git(root,'status','--porcelain'),'')
        self.assertFalse((root/'.git/index').exists())
        self.assertEqual(git(root,'log','-1','--format=%s'),'初始化空项目以创建并行任务')
        for item in (a,b):
            self.assertTrue(item['parallel_project'])
            self.assertTrue(item['auto_merge_main'])
            self.assertEqual(git(item['cwd'],'rev-parse','HEAD'),initial)
            self.assertEqual(git(item['cwd'],'symbolic-ref','HEAD'),item['task_branch'])
        self.assertNotEqual(a['cwd'],b['cwd'])

    def test_uncommitted_project_files_receive_actionable_error_and_preserve_index_and_drafts(self):
        for staged in (False,True):
            with self.subTest(staged=staged):
                root=self.root/('uncommitted-'+str(staged));root.mkdir();git(root,'init','-q')
                path=root/'app.py';path.write_text('staged version\n')
                if staged:git(root,'add','app.py')
                path.write_text('current draft\n')
                index=root/'.git/index';before=index.read_bytes() if index.exists() else None
                with self.assertRaisesRegex(TaskError,'首次 Git 提交'):
                    self.create(cwd=str(root),auto_merge_main=True)
                self.assertEqual(path.read_text(),'current draft\n')
                self.assertEqual(index.read_bytes() if index.exists() else None,before)
                self.assertEqual(git(root,'for-each-ref','--format=%(refname)'),'')

    def test_invalid_dependency_does_not_initialize_an_empty_repository(self):
        root=self.empty_project()
        with self.assertRaisesRegex(TaskError,'依赖只能引用'):
            self.create(cwd=str(root),task_dependencies=['f'*32])
        self.assertEqual(git(root,'rev-parse','--verify','HEAD',check=False),'')

    def test_detached_source_reports_how_to_continue(self):
        git(self.source,'checkout','--detach','-q',self.baseline)
        with self.assertRaisesRegex(TaskError,'切换到业务分支'):
            self.create(auto_merge_main=True)
        self.assertEqual(git(self.source,'rev-parse','HEAD'),self.baseline)

    def test_stale_acceptance_assets_roll_back_new_worktree_and_registry(self):
        (self.source/'test_new.py').write_text('def test_new(): pass\n')
        plan = {**scan(self.source),'criteria':'Review scoped implementation','selected_ids':[]}
        with self.assertRaisesRegex(TaskError,'重新扫描'):
            self.create(acceptance_plan=plan)
        self.assertEqual(git(self.source,'for-each-ref','--format=%(refname)','refs/heads/auto-moniter-task/'),'')
        self.assertEqual(list((self.source/'.git/auto-moniter-projects').glob('*.json')),[])
        self.assertEqual((self.source/'test_new.py').read_text(),'def test_new(): pass\n')
        self.create()

    def test_failed_auto_start_validation_leaves_no_scope_reservation(self):
        with patch.object(self.store,'_check_start',side_effect=TaskError('provider unavailable',409)):
            with self.assertRaisesRegex(TaskError,'provider unavailable'):
                self.create(auto_start=True)
        self.assertEqual(git(self.source,'for-each-ref','--format=%(refname)','refs/heads/auto-moniter-task/'),'')
        self.create()

    def test_overlap_requires_dependency_and_cancel_releases_scope(self):
        a=self.create(task_scope=['app.py'])
        with self.assertRaisesRegex(TaskError,'重叠'):
            self.create(task_scope=['app.py'])
        b=self.create(task_scope=['app.py'],task_dependencies=[a['id']])
        self.assertEqual(b['task_dependencies'],[a['id']])
        self.store.action(a['id'],'cancel')
        self.store.action(b['id'],'cancel')
        self.assertEqual(task_status(a['run_dir']),'cancelled')
        self.create(task_scope=['app.py'])

    def test_existing_same_worktree_lock_policy_is_not_disabled(self):
        a=self.create()
        with self.assertRaises(TaskError):
            self.create(task_scope=['.'])
        command='python3 '+str(self.source/'app.py')
        absolute=self.create(task_scope=['other.py'],verification_mode='executable',checks=[command])
        self.assertEqual(absolute['checks'],[command])
        self.assertTrue(Path(a['cwd']).exists())

    def test_absolute_tool_and_similarly_named_external_paths_are_not_rejected(self):
        commands=[str(self.source/'.venv/bin/python')+' -m unittest discover -s tests -q',
                  'python3 '+str(self.source)+'-tools/check.py --project .']
        created=self.create(verification_mode='executable',checks=commands,
            modules=[{'id':'main','title':'实现','files':['app.py'],'acceptance':['通过'],
                      'checks':[commands[1]],'depends_on':[]}])
        self.assertEqual(created['checks'],commands)
        self.assertEqual(self.store._get(created['id'])['modules'][0]['checks'],[commands[1]])

    def test_selected_scan_check_with_project_interpreter_needs_no_handwritten_command(self):
        tests=self.source/'tests';tests.mkdir()
        (tests/'test_app.py').write_text('import unittest\nclass TestApp(unittest.TestCase):\n def test_ok(self): self.assertTrue(True)\n')
        git(self.source,'add','tests');git(self.source,'commit','-qm','准备已有项目测试')
        binary=self.source/'.venv/bin';binary.mkdir(parents=True)
        (binary/'python').symlink_to(sys.executable)
        found=scan(self.source)
        selected={**found,'criteria':'已有项目测试通过','selected_ids':['python-unittest']}
        created=self.create(verification_mode='executable',checks=[],acceptance_plan=selected)
        self.assertEqual(len(created['checks']),1)
        self.assertEqual(shlex.split(created['checks'][0])[0],str(binary/'python'))
        self.assertIn('-m unittest discover',created['checks'][0])
        self.assertFalse((Path(created['cwd'])/'.venv/bin/python').exists())

    def test_function_dispatch_can_create_parallel_task_with_no_commands(self):
        created=self.create(verification_mode='executable',function_dispatch=True,
                            auto_merge_main=True,checks=[])
        self.assertEqual(created['checks'],[])
        self.assertTrue(created['parallel_project'])
        self.assertTrue(created['function_dispatch'])

    def test_worker_can_check_the_candidate_with_original_absolute_command_preserved(self):
        from auto_monitor.supervisor import RunConfig, Supervisor
        from tests.test_protocol_pipeline import ProtocolProvider, message
        from tests.support import task, _verdict

        (self.source/'app.py').write_text('from pathlib import Path\nimport sys\nprint(Path(sys.argv[1]).read_text().strip())\n')
        git(self.source,'add','app.py');git(self.source,'commit','-qm','准备绝对路径验收脚本')
        command=shlex.join([sys.executable,str(self.source/'app.py'),str(self.source/'other.py')])
        created=self.create(verification_mode='executable',checks=[command])
        candidate=Path(created['cwd']);run=Path(created['run_dir'])
        (candidate/'other.py').write_text('task candidate\n')
        (self.source/'other.py').write_text('original workspace draft\n')
        final=task('FINAL','app.py',scope='requirement')
        actual=shlex.join([sys.executable,str(candidate/'app.py'),str(candidate/'other.py')])
        observed=[]
        def execute(context):
            self.assertEqual(context['approved_check_commands'],[command])
            self.assertEqual(context['project']['source_cwd'],str(self.source))
            self.assertEqual(context['project']['source_root'],str(self.source))
            source=Path(context['execution_source'])
            argv=shlex.split(command)
            # Simulated Worker resolves only project arguments; the external
            # interpreter remains unchanged. The router does not run the check.
            argv=[argv[0],*[str(source/Path(value).relative_to(self.source)) for value in argv[1:]]]
            observed.append(shlex.join(argv))
            return (f'import subprocess\np=subprocess.run({argv!r},capture_output=True,text=True,check=True)\n'
                    'assert p.stdout.strip()=="task candidate", p.stdout\n'
                    f'Path({str(run/"actual-check.txt")!r}).write_text(p.stdout)')
        def review(context):
            self.assertEqual((run/'actual-check.txt').read_text(),'task candidate\n')
            self.assertEqual(context['worker_report']['execution_results'][0]['command'],observed[0])
        result=message('submit',execution_results=[{'check_id':'check:1','command':actual,
            'status':'passed','exit_code':0,'stdout':str(run/'actual-check.txt'),'stderr':'','artifacts':[]}])
        worker=ProtocolProvider('worker',[{**result,'execute':execute}])
        reviewer=ProtocolProvider('reviewer',[message('dispatch',plan=[final],modules=_verdict('continue')['modules']),
            {**message('accept',module_ids=['main']),'inspect':review}])
        monitor=Supervisor(RunConfig('验证任务候选',candidate,worker,reviewer=reviewer,
            workflow='review-first',pipeline_mode='protocol',function_dispatch=True,full_function_plan=True,
            git_history='required',run_dir=run,checks=[command],max_rounds=4,retry_delay_s=0),log=lambda _:None)
        report=monitor.run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual((self.source/'other.py').read_text(),'original workspace draft\n')
        self.assertEqual(self.store._get(created['id'])['checks'],[command])

    def test_migration_reference_and_delivery_repositories_can_differ_and_publish_new_files_after_review(self):
        from auto_monitor.supervisor import RunConfig, Supervisor
        from tests.test_protocol_pipeline import ProtocolProvider, message
        from tests.support import task, _verdict

        reference=self.root/'reference';reference.mkdir();git(reference,'init','-q')
        (reference/'behavior.txt').write_text('reference behavior\n')
        git(reference,'add','.')
        git(reference,'-c','user.name=Fixture','-c','user.email=fixture@local','commit','-qm','迁移参考源')
        source_head=git(reference,'rev-parse','HEAD')
        created=self.create(verification_mode='executable',function_dispatch=True,checks=[])
        destination=Path(created['cwd']);run=Path(created['run_dir'])
        final={**task('MIGRATE','docs/migration.md',scope='requirement'),
               'edit_files':['docs/migration.md']}
        def execute(context):
            self.assertEqual(context['project']['repository_role'],'task_delivery')
            self.assertEqual(context['project']['source_cwd'],str(self.source))
            self.assertEqual(context['project']['task_checkout'],str(destination))
            self.assertIn(str(reference),context['original_requirement'])
            self.assertEqual(context['assignment_contracts'],[])
            return ('Path("docs").mkdir(exist_ok=True)\n'
                    f'Path("docs/migration.md").write_text(Path({str(reference/"behavior.txt")!r}).read_text())')
        def review(context):
            # Review the untracked file from the captured candidate before
            # acceptance creates its business commit.
            self.assertEqual(git(destination,'ls-files','docs/migration.md'),'')
            self.assertEqual(git(destination,'show',context['publication_tree']+':docs/migration.md'),'reference behavior')
            self.assertEqual(git(destination,'rev-parse','HEAD'),self.baseline)
        worker=ProtocolProvider('worker',[{**message('submit',evidence=['docs/migration.md']),'execute':execute}])
        reviewer=ProtocolProvider('reviewer',[message('dispatch',plan=[final],modules=_verdict('continue')['modules']),
            {**message('accept',evidence=['docs/migration.md'],module_ids=['main']),'inspect':review}])
        report=Supervisor(RunConfig('将 '+str(reference)+' 的行为迁移到当前项目',destination,worker,
            reviewer=reviewer,workflow='review-first',pipeline_mode='protocol',function_dispatch=True,
            full_function_plan=True,git_history='required',run_dir=run,checks=[],max_rounds=4,
            retry_delay_s=0),log=lambda _:None).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git(destination,'show','HEAD:docs/migration.md'),'reference behavior')
        self.assertEqual(git(reference,'rev-parse','HEAD'),source_head)
        self.assertEqual(git(reference,'for-each-ref','--format=%(refname)','refs/heads/auto-moniter-task/'),'')
        self.assertIn('两者可以不同',worker.calls[0]['prompt'])
        self.assertIn('publication_tree',reviewer.calls[-1]['prompt'])

    def test_delete_queued_parallel_task_releases_scope_and_preserves_checkout(self):
        a=self.create(task_scope=['app.py'])
        result=self.store.action(a['id'],'delete',{'confirm':a['id']})
        self.assertTrue(result['deleted'])
        self.assertEqual(task_status(a['run_dir']),'cancelled')
        self.assertTrue((Path(a['cwd'])/'app.py').exists())
        self.create(task_scope=['app.py'])
