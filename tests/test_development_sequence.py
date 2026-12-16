"""Real stage artifacts and independent role turns for mandatory code preparation."""
from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

from auto_monitor import development_sequence as sequence, function_tasks
from tests.support import task, _verdict
from tests import test_protocol_pipeline as pipeline_tests
from tests import test_main_merge as merge_tests
from tests.test_protocol_pipeline import ProtocolProvider, message

COMMENT = '输入无参数；输出整数；前置条件为配置有效；后置条件为返回99；失败保留异常；满足main:1'
SKELETON = 'def parse_input():\n    raise NotImplementedError\n'
CONTRACT_SOURCE = f'# AM-CONTRACT parse_input: {COMMENT}\n' + SKELETON
IMPLEMENTED = f'# AM-CONTRACT parse_input: {COMMENT}\ndef parse_input():\n    return 99\n'


def assignment(stage, previous=None):
    value = {**task(stage.upper(), 'app.py'), 'criterion_ids': ['main:1'],
             'development_stage': stage, 'development_artifact': '',
             'edit_files': [], 'test_files': [], 'depends_on': [previous] if previous else []}
    if stage in sequence.PREPARATION:
        value.update(file=f'docs/development/{stage}.json', development_artifact=f'docs/development/{stage}.json',
                     symbol=stage, objective=f'审核{stage}阶段产物', verification=[f'核对{stage}产物及需求映射'])
        if stage in ('scaffold', 'function_contracts'):
            value['edit_files'] = ['app.py']
    if stage == 'verification':
        value.update(kind='verification', delivery_scope='requirement', objective='最终独立验收')
    return value


def plan():
    tasks = []
    previous = None
    for stage in sequence.STAGES:
        row = assignment(stage, previous)
        tasks.append(row)
        if stage in sequence.PREPARATION:
            previous = row['id']
    tasks[-1]['depends_on'].append('IMPLEMENTATION')
    return tasks


def document(stage):
    functions = [] if stage == 'design_document' else [{
        'id': 'parse_input', 'file': 'app.py', 'symbol': 'parse_input', 'signature': 'def parse_input():',
        'criterion_ids': ['main:1'], 'steps': [] if stage == 'scaffold' else ['校验配置', '合法时返回99', '失败向上传递异常'],
        'comment': COMMENT if stage == 'function_contracts' else ''}]
    return {'version': 1, 'stage': stage, 'criterion_ids': ['main:1'],
            'content': '明确目标、边界、接口、数据流、兼容性及失败恢复；只使用现有依赖', 'functions': functions}


class DevelopmentSequenceTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        (self.root / 'app.py').write_text(SKELETON)
        self.tasks = plan()
        self.revision = 'requirements-v1'
        self.accepted = set()
        self.approvals = []

    def write(self, stage, change=None):
        doc = document(stage)
        if change:
            change(doc)
        name = f'docs/development/{stage}.json'
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(doc, ensure_ascii=False))
        return name

    def approve(self, index):
        current = self.tasks[index]
        baseline = sequence.before(self.root, current, self.accepted, self.approvals, self.revision)
        path = self.write(current['development_stage'])
        changed = [path]
        if index == 3:
            (self.root / 'app.py').write_text(CONTRACT_SOURCE)
            changed.append('app.py')
        report = {'action': 'accept', 'task_id': current['id'], 'candidate_id': 'candidate-1',
                  'input_revision': self.revision}
        self.approvals = sequence.accept(self.root, current, self.accepted, self.approvals, self.revision,
                                         baseline, changed, report)
        self.accepted.add(current['id'])

    def test_complete_plan_and_each_stage_are_independently_validated(self):
        sequence.validate_plan(self.tasks, set(), [], self.revision)
        for index in range(4):
            self.approve(index)
            sequence.validate_plan(self.tasks[index + 1:], self.accepted, self.approvals, self.revision)
        self.assertEqual([row['stage'] for row in self.approvals], sequence.PREPARATION)
        sequence.before(self.root, self.tasks[4], self.accepted, self.approvals, self.revision)
        self.assertIsNone(sequence.submission(self.root, self.tasks[4], self.accepted, self.approvals, self.revision, {}, ['app.py']))

    def test_missing_reordered_repeated_and_unbound_stages_reject(self):
        for name, modify in [
            ('missing', lambda rows: rows.pop(0)),
            ('reorder', lambda rows: rows.reverse()),
            ('no dependency', lambda rows: rows[2].update(depends_on=[])),
            ('duplicate artifact', lambda rows: rows[1].update(development_artifact=rows[0]['file'], file=rows[0]['file'])),
            ('no final', lambda rows: rows.pop()),
            ('untagged legacy', lambda rows: rows[0].pop('development_stage')),
            ('early verification', lambda rows: rows.pop(4)),
        ]:
            with self.subTest(name=name):
                rows = deepcopy(self.tasks)
                modify(rows)
                with self.assertRaises(ValueError):
                    sequence.validate_plan(rows, set(), [], self.revision)

    def test_every_preparation_stage_is_blocked_until_prior_review_is_accepted(self):
        for index in range(1, 5):
            with self.subTest(index=index), self.assertRaisesRegex(ValueError, '前置阶段'):
                sequence.before(self.root, self.tasks[index], set(), [], self.revision)

    def test_unreviewed_artifact_and_revision_cannot_replace_approval(self):
        self.write('design_document')
        with self.assertRaises(ValueError):
            sequence.before(self.root, self.tasks[1], {'DESIGN_DOCUMENT'}, [], self.revision)
        self.approve(0)
        with self.assertRaises(ValueError):
            sequence.before(self.root, self.tasks[1], self.accepted, self.approvals, 'requirements-v2')
        self.write('design_document', lambda doc: doc.update(content='审核后篡改'))
        with self.assertRaisesRegex(ValueError, '已审核产物发生变化'):
            sequence.before(self.root, self.tasks[1], self.accepted, self.approvals, self.revision)

    def test_pseudocode_must_cover_exact_framework_functions_and_known_requirements(self):
        self.approve(0)
        self.approve(1)
        current = self.tasks[2]
        for modify in [lambda doc: doc['functions'][0].update(steps=[]),
                       lambda doc: doc['functions'][0].update(id='unapproved'),
                       lambda doc: doc['functions'][0].update(criterion_ids=['AC-unknown']),
                       lambda doc: doc['functions'].append(deepcopy(doc['functions'][0])),
                       lambda doc: doc.update(criterion_ids=['unknown']),
                       lambda doc: doc.update(unexpected='not schema')]:
            with self.subTest(modify=modify):
                name = self.write('pseudocode', modify)
                with self.assertRaises(ValueError):
                    sequence.submission(self.root, current, self.accepted, self.approvals, self.revision, {}, [name])

    def test_preparation_cannot_modify_unapproved_files(self):
        name = self.write('design_document')
        with self.assertRaisesRegex(ValueError, '修改了不允许的文件'):
            sequence.submission(self.root, self.tasks[0], set(), [], self.revision, {}, [name, 'app.py'])

    def test_real_scaffold_and_contract_comment_are_required_and_contract_cannot_implement(self):
        self.approve(0)
        name = self.write('scaffold')
        (self.root / 'app.py').write_text('other code')
        with self.assertRaisesRegex(ValueError, '真实代码骨架'):
            sequence.submission(self.root, self.tasks[1], self.accepted, self.approvals, self.revision, {}, [name])
        (self.root / 'app.py').write_text(SKELETON)
        self.approve(1)
        self.approve(2)
        current = self.tasks[3]
        baseline = sequence.before(self.root, current, self.accepted, self.approvals, self.revision)
        name = self.write('function_contracts')
        with self.assertRaisesRegex(ValueError, '契约注释'):
            sequence.submission(self.root, current, self.accepted, self.approvals, self.revision, baseline, [name])
        (self.root / 'app.py').write_text(IMPLEMENTED)
        with self.assertRaisesRegex(ValueError, '不能提前实施'):
            sequence.submission(self.root, current, self.accepted, self.approvals, self.revision, baseline, [name, 'app.py'])
        (self.root / 'app.py').write_text(CONTRACT_SOURCE)
        self.write('function_contracts', lambda doc: doc['functions'][0].update(steps=['偷改伪代码']))
        with self.assertRaisesRegex(ValueError, '不得改写已审核伪代码'):
            sequence.submission(self.root, current, self.accepted, self.approvals, self.revision, baseline, [name])

    def test_implementation_targets_must_be_in_the_reviewed_inventory(self):
        for index in range(4):
            self.approve(index)
        current = deepcopy(self.tasks[4])
        current['symbol'] = 'new_unreviewed_function'
        with self.assertRaisesRegex(ValueError, '不在已审核'):
            sequence.before(self.root, current, self.accepted, self.approvals, self.revision)
        (self.root / 'app.py').write_text(SKELETON)
        with self.assertRaisesRegex(ValueError, '不能删除已审核'):
            sequence.submission(self.root, self.tasks[4], self.accepted, self.approvals, self.revision, {}, ['app.py'])

    def test_path_escape_symlink_and_large_artifact_are_rejected(self):
        for path in ['../outside.json', '/tmp/outside.json', 'a/../b.json', '.git/state.json', 'bad\\path.json']:
            with self.subTest(path=path), self.assertRaises(ValueError):
                sequence.fields({**self.tasks[0], 'file': path, 'development_artifact': path})
        path = self.write('design_document')
        original = self.root / path
        content = original.read_text()
        original.unlink()
        (self.root / 'outside.json').write_text(content)
        original.symlink_to(self.root / 'outside.json')
        with self.assertRaisesRegex(ValueError, '符号链接'):
            sequence.submission(self.root, self.tasks[0], set(), [], self.revision, {}, [path])
        original.unlink()
        original.write_bytes(b' ' * (sequence.MAX_BYTES + 1))
        with self.assertRaisesRegex(ValueError, '2 MiB'):
            sequence.submission(self.root, self.tasks[0], set(), [], self.revision, {}, [path])

    def test_accept_requires_current_reviewer_and_is_idempotent(self):
        path = self.write('design_document')
        report = {'action': 'accept', 'task_id': 'DESIGN_DOCUMENT', 'candidate_id': 'candidate', 'input_revision': self.revision}
        for key, value in [('action', 'submit'), ('task_id', 'foreign'), ('input_revision', 'old'), ('candidate_id', '')]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                sequence.accept(self.root, self.tasks[0], set(), [], self.revision, {}, [path], {**report, key: value})
        first = sequence.accept(self.root, self.tasks[0], set(), [], self.revision, {}, [path], report)
        self.assertEqual(sequence.accept(self.root, self.tasks[0], set(), first, self.revision, {}, [path], report), first)

    def test_task_metadata_and_empty_fields_reject_but_noncode_null_template_is_compatible(self):
        for field, value in [('development_stage', 'unknown'), ('development_artifact', None),
                             ('development_artifact', ''), ('file', 'wrong.json'), ('test_files', ['test_x.py']),
                             ('delivery_scope', 'module')]:
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                sequence.fields({**self.tasks[0], field: value})
        for current in [{**self.tasks[4], 'development_artifact': 'docs/extra.json'},
                        {**self.tasks[5], 'kind': None}]:
            with self.assertRaises(ValueError):
                sequence.fields(current)
        value = {**task('DOC', 'guide.md', scope='requirement'), 'development_stage': None, 'development_artifact': None}
        self.assertNotIn('development_stage', function_tasks.validate(value))

    def test_accepted_list_and_approval_order_cannot_be_forged(self):
        self.approve(0)
        with self.assertRaises(ValueError):
            sequence.before(self.root, self.tasks[1], set(), self.approvals, self.revision)
        with self.assertRaises(ValueError):
            sequence.validate_plan(self.tasks[1:], set(), self.approvals, self.revision)
        with self.assertRaises(ValueError):
            sequence.validate_plan(self.tasks[1:], self.accepted,
                                   [{**self.approvals[0], 'stage': 'scaffold'}], self.revision)
        report = {**self.approvals[0]['review'], 'candidate_id': 'different'}
        with self.assertRaises(ValueError):
            sequence.accept(self.root, self.tasks[0], set(), self.approvals, self.revision, {},
                            [self.tasks[0]['file']], report)


class DevelopmentSequencePipelineTests(unittest.TestCase):
    development_stages = True
    setUp = pipeline_tests.ProtocolPipelineTests.setUp
    monitor = pipeline_tests.ProtocolPipelineTests.monitor

    def scripts(self):
        tasks = plan()
        scripts = []
        for stage in sequence.STAGES:
            code = ''
            if stage in sequence.PREPARATION:
                code = ('Path("docs/development").mkdir(parents=True, exist_ok=True)\n'
                        f'Path("docs/development/{stage}.json").write_text({json.dumps(document(stage), ensure_ascii=False)!r})')
                if stage == 'scaffold':
                    code += f'\nPath("app.py").write_text({SKELETON!r})'
                if stage == 'function_contracts':
                    code += f'\nPath("app.py").write_text({CONTRACT_SOURCE!r})'
            elif stage == 'implementation':
                code = f'Path("app.py").write_text({IMPLEMENTED!r})'
            scripts.append({**message('submit'), 'execute': lambda _, code=code: code})
        worker = ProtocolProvider('worker', scripts)
        reviewer = ProtocolProvider('reviewer', [message('dispatch', plan=tasks, modules=_verdict('continue')['modules']),
            message('accept'), *[message('accept', evidence=['逐阶段核对真实产物和需求']) for _ in sequence.STAGES]])
        return worker, reviewer

    def test_real_roles_follow_all_four_reviews_before_implementation(self):
        worker, reviewer = self.scripts()
        monitor = self.monitor(worker, reviewer, max_rounds=8, checks=['true'])
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        state = json.loads((self.run / 'protocol-pipeline.json').read_text())
        self.assertEqual([row['stage'] for row in state['development_approvals']], sequence.PREPARATION)
        self.assertEqual(len(worker.calls), 6)
        self.assertEqual(len(reviewer.calls), 8)
        self.assertEqual(self.source.read_text(), IMPLEMENTED)
        self.assertEqual([row['task']['development_stage'] for row in monitor.function_tasks.accepted], sequence.STAGES)

    def test_missing_stage_plan_never_starts_worker_and_stops_after_format_budget(self):
        legacy = {**task('LEGACY', 'app.py', scope='requirement'), 'criterion_ids': ['main:1']}
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [message('dispatch', plan=[legacy], modules=_verdict('continue')['modules']) for _ in range(3)])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertFalse(worker.calls)
        self.assertIn('development_stage', report.summary)
        self.assertEqual(self.source.read_text(), 'def parse_input(): return 42\n')

    def test_invalid_stage_artifact_reworks_with_write_permission_instead_of_report_repair(self):
        worker, reviewer = self.scripts()
        invalid = {**message('submit'), 'execute': lambda _: 'Path("docs/development").mkdir(parents=True,exist_ok=True)\nPath("docs/development/design_document.json").write_text("{}")'}
        worker.scripts.insert(0, invalid)
        report = self.monitor(worker, reviewer, max_rounds=9).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 7)
        self.assertIn('开发阶段门禁', worker.calls[1]['prompt'])
        self.assertFalse(worker.calls[1]['read_only'])
        state = json.loads((self.run / 'protocol-pipeline.json').read_text())
        self.assertEqual(state['development_rework']['DESIGN_DOCUMENT'], 1)
        self.assertEqual(len(state['development_approvals']), 4)

    def test_saved_stage_approvals_resume_without_repeating_accepted_preparation(self):
        worker, reviewer = self.scripts()
        report = self.monitor(worker, reviewer, max_rounds=8, max_agent_calls=6).run()
        self.assertEqual(report.status, 'budget_exceeded', report.summary)
        state = json.loads((self.run / 'protocol-pipeline.json').read_text())
        self.assertEqual([row['stage'] for row in state['development_approvals']], sequence.PREPARATION[:2])
        resumed_worker, resumed_reviewer = self.scripts()
        resumed_worker.scripts = resumed_worker.scripts[2:]
        resumed_reviewer.scripts = resumed_reviewer.scripts[4:]
        report = self.monitor(resumed_worker, resumed_reviewer, max_rounds=8, max_agent_calls=14, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(resumed_worker.calls), 4)
        self.assertEqual(json.loads((self.run / 'protocol-pipeline.json').read_text())['development_approvals'][:2], state['development_approvals'])

    def test_legacy_active_code_checkpoint_waits_without_new_worker_calls(self):
        worker, reviewer = self.scripts()
        report = self.monitor(worker, reviewer, max_rounds=8, max_agent_calls=2).run()
        self.assertEqual(report.status, 'budget_exceeded', report.summary)
        state = json.loads((self.run / 'protocol-pipeline.json').read_text())
        state['routing']['function_tasks']['current'].pop('development_stage')
        state['routing']['function_tasks']['current'].pop('development_artifact')
        (self.run / 'protocol-pipeline.json').write_text(json.dumps(state))
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(worker, reviewer, resume=True, max_agent_calls=8).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('重新规划', report.summary)
        self.assertFalse(worker.calls or reviewer.calls)

    def test_preparation_stays_on_task_branch_until_reviewed_implementation_is_merged(self):
        merge_tests.MainMergePipelineTests.init_task(self)
        worker, reviewer = self.scripts()
        before = merge_tests.git(self.root, 'rev-parse', 'main')
        def inspect(context):
            self.assertEqual(merge_tests.git(self.root, 'rev-parse', 'main'), before)
        for script in worker.scripts[:4]:
            script['inspect'] = inspect
        worker.scripts.insert(5, message('submit', execution_results=[{
            'check_id': 'syntax', 'command': 'true', 'status': 'passed', 'exit_code': 0,
            'stdout': '', 'stderr': '', 'artifacts': []}]))
        reviewer.scripts.insert(7, message('accept'))
        report = self.monitor(worker, reviewer, max_rounds=8, git_history='required', auto_merge_main=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertIn('return 99', merge_tests.git(self.root, 'show', 'main:app.py'))
        self.assertNotEqual(merge_tests.git(self.root, 'rev-parse', 'main'), before)

    def test_three_invalid_artifacts_stop_current_stage_without_reviewer_or_next_phase(self):
        worker, reviewer = self.scripts()
        worker.scripts = [{**message('submit'), 'execute': lambda _: 'Path("docs/development").mkdir(parents=True,exist_ok=True)\nPath("docs/development/design_document.json").write_text("{}")'} for _ in range(3)]
        reviewer.scripts = reviewer.scripts[:2]
        report = self.monitor(worker, reviewer, max_rounds=8).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertIn('连续三次', report.summary)
        self.assertEqual(len(reviewer.calls), 2)
        state = json.loads((self.run / 'protocol-pipeline.json').read_text())
        self.assertNotIn('development_approvals', state)

    def test_rework_cannot_hide_source_changes_forbidden_in_the_document_stage(self):
        worker, reviewer = self.scripts()
        reviewer.scripts[0]['verdict']['plan'][0]['edit_files'] = ['app.py']
        document_turn = worker.scripts[0]
        original = document_turn['execute']
        worker.scripts = [
            {**document_turn, 'execute': lambda context: original(context) +
             '\nPath("app.py").write_text("premature implementation\\n")'},
            document_turn, document_turn,
        ]
        reviewer.scripts = reviewer.scripts[:2]
        report = self.monitor(worker, reviewer, max_rounds=8).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        state = json.loads((self.run / 'protocol-pipeline.json').read_text())
        self.assertEqual(state['development_rework']['DESIGN_DOCUMENT'], 3)
        self.assertFalse(state.get('development_approvals'))
        self.assertEqual(len(reviewer.calls), 2)

    def test_document_task_keeps_existing_direct_review_flow(self):
        worker = ProtocolProvider('worker', [{**message('submit'), 'execute': lambda _: 'Path("guide.md").write_text("指南")'}])
        reviewer = ProtocolProvider('reviewer', [message('dispatch', plan=[task('DOC', 'guide.md', scope='requirement')], modules=_verdict('continue')['modules']), message('accept')])
        report = self.monitor(worker, reviewer, task_type='documentation', function_dispatch=False, full_function_plan=False).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 1)


class DevelopmentSequenceFixTests(unittest.TestCase):
    setUp = DevelopmentSequenceTests.setUp
    write = DevelopmentSequenceTests.write
    approve = DevelopmentSequenceTests.approve
    def test_last_verification_is_required_after_every_later_change(self):
        rows = deepcopy(self.tasks)
        rows[-1]['delivery_scope'] = 'module'
        rows.append({**rows[4], 'id': 'LATE', 'delivery_scope': 'requirement',
                     'depends_on': [rows[3]['id'], rows[-1]['id']]})
        with self.assertRaisesRegex(ValueError, '最后一项'):
            sequence.validate_plan(rows, set(), [], self.revision)

    def test_current_version_receipt_is_required_for_verification_only_replan(self):
        for i in range(4): self.approve(i)
        final = deepcopy(self.tasks[-1])
        final['depends_on'] = [self.tasks[3]['id'], 'OLD']
        accepted = self.accepted | {'OLD'}
        with self.assertRaises(ValueError): sequence.validate_plan([final], accepted, self.approvals, self.revision)
        review = {'action': 'accept', 'task_id': 'OLD', 'input_revision': self.revision, 'candidate_id': 'candidate'}
        receipt = sequence.implementation_receipt({**self.tasks[4], 'id': 'OLD'}, self.revision, review)
        sequence.validate_plan([final], accepted, self.approvals, self.revision, [receipt])
        for mutate in [('input_revision', 'old'), ('spec_version', 'old'), ('repository', 'other'),
                       ('task_id', 'unaccepted'), ('candidate_id', '')]:
            with self.subTest(mutate=mutate), self.assertRaises(ValueError):
                sequence.validate_plan([final], accepted, self.approvals, self.revision, [{**receipt, mutate[0]: mutate[1]}])
        for key, value in [('action', 'submit'), ('task_id', 'foreign'), ('input_revision', 'old'), ('candidate_id', '')]:
            with self.assertRaises(ValueError): sequence.implementation_receipt(self.tasks[4], self.revision, {**review, key:value})

    def test_contracts_reject_literal_changes_and_fake_comments_in_strings(self):
        before = 'def parse_input():\n    return """\n# original\n"""\n'
        (self.root / 'app.py').write_text(before)
        for i in range(3): self.approve(i)
        current = self.tasks[3]
        baseline = sequence.before(self.root, current, self.accepted, self.approvals, self.revision)
        name = self.write('function_contracts')
        marker = '# AM-CONTRACT parse_input: ' + COMMENT
        for changed in [marker + '\n' + before.replace('# original', '# changed'),
                        before.replace('# original', marker)]:
            (self.root / 'app.py').write_text(changed)
            with self.assertRaises(ValueError):
                sequence.submission(self.root,current,self.accepted,self.approvals,self.revision,baseline,[name,'app.py'])
        (self.root / 'app.py').write_text(marker + '\n' + before)
        sequence.submission(self.root,current,self.accepted,self.approvals,self.revision,baseline,[name,'app.py'])

    def test_saved_verification_cannot_publish_without_current_implementation_record(self):
        from types import SimpleNamespace
        for i in range(4): self.approve(i)
        host=SimpleNamespace(config=SimpleNamespace(task_type='code',cwd=self.root),run_dir=self.root/'run',
            function_tasks=SimpleNamespace(current=self.tasks[-1],accepted=[{'task':t} for t in self.tasks[:5]]))
        state={'input_revision':self.revision,'development_approvals':self.approvals,
               'development_baseline':{'task_id':self.tasks[-1]['id'],'input_revision':self.revision,'source':{}}}
        saved=deepcopy(state)
        with self.assertRaises(ValueError): sequence.prepare(host,state)
        with self.assertRaises(ValueError): sequence.check(host,state)
        with self.assertRaises(ValueError): sequence.check(host,state,{'action':'accept'})
        self.assertEqual(state,saved)
        implementation_review={'action':'accept','task_id':self.tasks[4]['id'],'input_revision':self.revision,'candidate_id':'current'}
        state['development_implementations']=[sequence.implementation_receipt(self.tasks[4],self.revision,implementation_review)]
        sequence.prepare(host,state)
        self.assertIsNone(sequence.check(host,state))

    def test_reviewed_legacy_contracts_remain_usable(self):
        for i in range(4): self.approve(i)
        self.approvals[3].pop('source_policy')
        sequence.before(self.root,self.tasks[4],self.accepted,self.approvals,self.revision)
        self.assertIsNone(sequence.submission(self.root,self.tasks[4],self.accepted,self.approvals,self.revision,{},[]))

    def test_old_in_progress_contract_baseline_is_not_resampled(self):
        from types import SimpleNamespace
        for i in range(3): self.approve(i)
        host = SimpleNamespace(config=SimpleNamespace(task_type='code',cwd=self.root),run_dir=self.root/'run',
            function_tasks=SimpleNamespace(current=self.tasks[3],accepted=[{'task':t} for t in self.tasks[:3]]))
        state={'input_revision':self.revision,'development_approvals':self.approvals,
               'development_baseline':{'task_id':self.tasks[3]['id'],'input_revision':self.revision,'source':{'old':'digest'}}}
        saved=deepcopy(state)
        with self.assertRaisesRegex(ValueError,'不能自动重采'): sequence.prepare(host,state)
        self.assertEqual(state,saved)


class DevelopmentSequenceFixPipelineTests(unittest.TestCase):
    development_stages = True
    setUp = pipeline_tests.ProtocolPipelineTests.setUp
    monitor = pipeline_tests.ProtocolPipelineTests.monitor
    scripts = DevelopmentSequencePipelineTests.scripts

    def test_late_implementation_is_rejected_before_any_worker_starts(self):
        worker, reviewer = self.scripts()
        rows=reviewer.scripts[0]['verdict']['plan']
        rows[-1]['delivery_scope']='module'
        rows.append({**rows[4],'id':'LATE','delivery_scope':'requirement','depends_on':[rows[3]['id'],rows[-1]['id']]})
        reviewer.scripts=[deepcopy(reviewer.scripts[0]) for _ in range(3)]
        worker.scripts=[]
        result=self.monitor(worker,reviewer,max_rounds=10).run()
        self.assertEqual(result.status,'action_required',result.summary)
        self.assertIn('最后一项',result.summary)
        self.assertFalse(worker.calls)

    def test_implementation_receipt_survives_final_verification_resume(self):
        worker, reviewer=self.scripts()
        result=self.monitor(worker,reviewer,max_rounds=8,max_agent_calls=12).run()
        self.assertEqual(result.status,'budget_exceeded',result.summary)
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        records=state['development_implementations']
        self.assertEqual(len(records),1)
        self.assertEqual(records[0]['input_revision'],state['input_revision'])
        worker2,reviewer2=self.scripts()
        worker2.scripts=worker2.scripts[-1:];reviewer2.scripts=reviewer2.scripts[-1:]
        result=self.monitor(worker2,reviewer2,max_rounds=8,max_agent_calls=14,resume=True).run()
        self.assertEqual(result.status,'done',result.summary)
        saved=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(saved['development_implementations'],records)
        self.assertEqual(len(worker2.calls),1)
