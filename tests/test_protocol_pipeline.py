"""Protocol routing and coordinator checks use actual child processes."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor import pipeline_protocol
from auto_monitor.supervisor import RunConfig, Supervisor
from tests.support import task
from tests.support import ScriptedProvider, _verdict


def message(action, summary='本轮结果', **changes):
    return {'verdict': pipeline_protocol.empty(action, summary, **changes)}


class ProtocolProvider(ScriptedProvider):
    def _command(self, session_id, prompt_file, read_only):
        context = json.JSONDecoder().raw_decode(prompt_file.read_text().split('本轮结构化输入：\n', 1)[1])[0]
        expected_role = {'execute':'Worker','merge_execute':'Worker','recover':'Referee'}.get(context['stage'],'Reviewer')
        assert context['handoff']['recipient']['role'] == expected_role
        assert context['handoff']['binding']['candidate_id'] == context['candidate_id']
        value = self.scripts[0]
        if value.get('bind', True):
            value['verdict'].update(task_id=context['task_id'], candidate_id=context['candidate_id'],
                                    input_revision=context['input_revision'])
        if value.get('inspect'):
            value['inspect'](context)
        command = super()._command(session_id, prompt_file, read_only)
        if value.get('execute'):
            code = value['execute'](context)
            script = Path(command.argv[-1])
            script.write_text(script.read_text().replace('print(json.dumps(', code + '\nprint(json.dumps(', 1))
        return command


class ProtocolPipelineTests(unittest.TestCase):
    # These tests exercise routing, recovery and command receipts independently
    # of plan preparation. The development-stage integration suite opts into
    # the real gate and supplies separately reviewed artifacts for every stage.
    development_stages = False

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        # Test projects must not inherit an enclosing candidate's Git root
        # when TMPDIR is an execution directory inside that checkout.
        self.enterContext(patch.dict(__import__('os').environ, {'GIT_CEILING_DIRECTORIES':str(self.root.parent)}))
        self.source = self.root/'app.py'
        self.source.write_text('def parse_input(): return 42\n')
        self.run = self.root/'run'
        self.final = {**task('FINAL', 'app.py', scope='requirement'),
                      'criterion_ids': ['main:1'], 'boundaries': ['实现约定的行为。']}
        if not getattr(self, 'development_stages', False):
            for operation in ('validate_plan', 'prepare', 'check'):
                self.enterContext(patch('auto_monitor.development_sequence.' + operation, return_value=None))

    def monitor(self, worker, reviewer, **changes):
        options = dict(workflow='review-first', pipeline_mode='protocol', function_dispatch=True,
            full_function_plan=True, run_dir=self.run, git_history='off', checks=['true'],
            retry_delay_s=0, max_rounds=4)
        options.update(changes)
        return Supervisor(RunConfig('实现并验证当前需求', self.root, worker, reviewer=reviewer, **options), log=lambda _: None)

    def planned(self, task=None):
        return message('dispatch', plan=[task or self.final], modules=_verdict('continue')['modules'])

    def test_worker_evidence_is_forwarded_and_controller_independently_checks(self):
        output = self.root/'worker-output'
        worker = ProtocolProvider('worker', [{**message('submit', evidence=[str(output)], execution_results=[{
            'check_id': 'check:1', 'command': 'worker writes output', 'status': 'passed', 'exit_code': 0,
            'stdout': str(output), 'stderr': '', 'artifacts': []}]),
            'execute': lambda _: f'Path({str(output)!r}).write_text("actually executed")'}])
        reviewer = ProtocolProvider('reviewer', [self.planned(), {**message('accept', evidence=[str(output)], module_ids=['main']),
            'inspect': lambda context: self.assertEqual(Path(context['worker_report']['execution_results'][0]['stdout']).read_text(), 'actually executed')}])
        monitor = self.monitor(worker, reviewer)
        self.assertFalse(hasattr(monitor, '_delivery_checks'))
        self.assertFalse(hasattr(monitor, '_prepare_candidate_checks'))
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 1)
        from auto_monitor.skills import guidance
        engineering = guidance('software-engineering')
        for call in [*worker.calls, *reviewer.calls]:
            self.assertIn(engineering, call['prompt'])
        self.assertTrue(report.records[-1].watcher_result['protocol']['action'] == 'accept')
        state = json.loads((self.run/'state.json').read_text())
        self.assertEqual(state['pipeline_mode'], 'protocol')
        self.assertTrue(json.loads((self.run/'protocol-pipeline.json').read_text())['controller_checks']['implementation']['passed'])
        accepted=state['function_tasks']['accepted'][0]
        self.assertTrue(accepted['accepted_at'])
        events=[json.loads(line) for line in (self.run/'milestones.jsonl').read_text().splitlines()]
        event=next(row for row in events if row['event']=='protocol_assignment_accepted')
        self.assertEqual(accepted['accepted_at'],event['accepted_at'])
        self.assertNotIn('candidate_checks', report.records[0].watcher_result)

    def test_dynamic_observation_does_not_require_legacy_check_registration(self):
        assignment={**self.final,'delivery_scope':'function','check_ids':['metric:bucket-depth']}
        final={**self.final,'id':'FINAL2','depends_on':[assignment['id']]}
        worker=ProtocolProvider('worker',[message('submit'),message('submit')])
        reviewer=ProtocolProvider('reviewer',[message('dispatch',plan=[assignment,final],modules=_verdict('continue')['modules']),
            message('accept'),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertIn('metric:bucket-depth',worker.calls[0]['prompt'])

    def test_new_rust_package_assignment_reaches_worker_before_manifest_exists(self):
        assignment={**self.final,'file':'crates/core/Cargo.toml','symbol':'new_package',
            'edit_files':['crates/core/Cargo.toml','crates/core/Cargo.lock','crates/core/src/lib.rs'],
            'test_files':['crates/core/tests/shared_models.rs']}
        def create_package(context):
            self.assertEqual(context['task']['test_files'],assignment['test_files'])
            self.assertFalse((self.root/'crates/core/Cargo.toml').exists())
            return ('Path("crates/core/src").mkdir(parents=True)\n'
                    'Path("crates/core/tests").mkdir()\n'
                    'Path("crates/core/Cargo.toml").write_text(\'[package]\\nname="core-model"\\nversion="0.1.0"\\nedition="2021"\\n\')\n'
                    'Path("crates/core/src/lib.rs").write_text("pub fn id() -> u8 { 1 }\\n")\n'
                    'Path("crates/core/tests/shared_models.rs").write_text("#[test] fn id_is_preserved() { assert_eq!(core_model::id(), 1); }\\n")\n'
                    'import subprocess\n'
                    'subprocess.run(["cargo", "generate-lockfile", "--offline", "--manifest-path", "crates/core/Cargo.toml"], check=True)')
        def review(context):
            self.assertTrue(any('--manifest crates/core/Cargo.toml' in command
                                for command in context['approved_check_commands']))
        worker=ProtocolProvider('worker',[{**message('submit'),'execute':create_package}])
        reviewer=ProtocolProvider('reviewer',[self.planned(assignment),
            {**message('accept',module_ids=['main']),'inspect':review}])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),1)

    def test_native_worker_uses_project_compilation_cache_by_default(self):
        output = self.root/'.worker-execution/run/1/cache-path.txt'
        expected = self.root/'.auto-monitor/worker-cache'
        worker = ProtocolProvider('worker', [{**message('submit'),
            'inspect':lambda context:self.assertEqual(context['execution_cache'], str(expected)),
            'execute':lambda _:f'import os\nPath({str(output)!r}).write_text(os.environ["CARGO_TARGET_DIR"])'}])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept')])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        from auto_monitor.worker_cache import cargo_target
        self.assertEqual(output.read_text(), str(cargo_target(self.root, self.run)))
        self.assertFalse((self.run/'worker-cache').exists())

    def test_gateway_outage_with_referee_waits_for_original_review_without_new_diagnosis(self):
        failed = {'verdict':{}, 'exit_code':1, 'stderr':'HTTP status 503 Service Unavailable'}
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), *[dict(failed) for _ in range(3)]])
        report = self.monitor(worker, reviewer, referee=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        state = json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['resume_phase'], 'review')
        self.assertEqual(json.loads((self.run/'state.json').read_text())['last_invocation']['stage'], 'review')
        self.assertEqual(json.loads((self.run/'recovery-wait.json').read_text())['condition'], 'model_transport')
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [message('accept')])
        report = self.monitor(worker, reviewer, referee=True, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 0)
        self.assertEqual(len(reviewer.calls), 1)

    def test_final_cleanup_retry_preserves_delivery_summary_without_repeating_work(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', '原需求验收通过')])
        monitor = self.monitor(worker, reviewer)
        with patch.object(monitor, '_close_delivered_sessions', side_effect=[[], ['temporary cleanup failure']]):
            report = monitor.run()
        self.assertEqual(report.status, 'recovery_failed', report.summary)
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [])
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(report.summary, '原需求验收通过')
        self.assertFalse(worker.calls or reviewer.calls)

    def test_native_role_schema_binds_exact_input_identifiers(self):
        observed = []
        parent = self
        class InspectProvider(ProtocolProvider):
            def start_command(self, prompt_file, cwd, schema_file, **kwargs):
                context = json.JSONDecoder().raw_decode(prompt_file.read_text().split('本轮结构化输入：\n', 1)[1])[0]
                properties = json.loads(schema_file.read_text())['properties']
                for key in ('task_id', 'candidate_id', 'input_revision'):
                    parent.assertEqual(properties[key]['enum'], [context[key]])
                accepted = {row['task']['id'] for row in context['accepted']}
                expected = {row['id'] for row in context['plan']} - accepted
                if context['task']:
                    expected.add(context['task']['id'])
                references = [row for row in properties['plan']['items']['anyOf'] if row['required'] == ['id']]
                parent.assertEqual(len(references), int(bool(expected)))
                if expected:
                    parent.assertEqual(references[0]['properties']['id']['enum'], sorted(expected))
                observed.append(context['stage'])
                parent.assertIn('quality_policy', context)
                parent.assertIn('check_source_aliases', context)
                return super().start_command(prompt_file, cwd, schema_file, **kwargs)
        worker = InspectProvider('worker', [message('submit')])
        reviewer = InspectProvider('reviewer', [self.planned(), message('accept', module_ids=['main'])])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(observed, ['plan', 'execute', 'review'])

    def test_duplicate_plan_feedback_identifies_both_positions_before_retry(self):
        first = {**self.final, 'id':'FIRST', 'delivery_scope':'function'}
        final = {**self.final, 'depends_on':['FIRST']}
        worker = ProtocolProvider('worker', [message('submit'), message('submit')])
        reviewer = ProtocolProvider('reviewer', [
            message('dispatch', plan=[first, first], modules=_verdict('continue')['modules']),
            message('dispatch', plan=[first, final], modules=_verdict('continue')['modules']),
            message('accept'), message('accept', module_ids=['main'])])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        correction = reviewer.calls[1]['prompt']
        self.assertIn('plan[1].id=FIRST 与 plan[0].id 重复', correction)
        self.assertNotIn('重复或已接受', correction)
        self.assertEqual(len(worker.calls), 2)

    def test_accepted_ids_and_unknown_references_have_distinct_feedback(self):
        from auto_monitor.protocol_pipeline import _plan
        monitor = self.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []))
        monitor.function_tasks.accepted = [{'task':self.final}]
        for plan, expected in [([{'id':self.final['id']}], '已在 accepted 中'),
                               ([{'id':'MISSING'}], '不是已有待办')]:
            with self.subTest(plan=plan), self.assertRaisesRegex(ValueError, expected):
                _plan(monitor, message('dispatch', plan=plan)['verdict'], {})

    def test_new_modules_can_be_referenced_during_planning_and_coverage(self):
        first = {**self.final, 'id':'FIRST', 'delivery_scope':'function'}
        second = {**first, 'id':'SECOND', 'depends_on':['FIRST']}
        final = {**self.final, 'depends_on':['SECOND']}
        worker = ProtocolProvider('worker', [message('submit') for _ in range(3)])
        reviewer = ProtocolProvider('reviewer', [
            message('dispatch', plan=[first, second, final], modules=_verdict('continue')['modules'], module_ids=['main']),
            message('accept', module_ids=['main']),
            *[message('accept', module_ids=['main']) for _ in range(3)]])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 3)

    def test_cross_repository_inputs_reach_roles_without_legacy_receipt_gates(self):
        workspace = f'app.py={self.root}'
        delivery = f'EXTERNAL={self.root / "external-run"}'
        contract = {**self.final, 'id':'EXTERNAL', 'delivery_scope':'function'}
        def inspect(context):
            self.assertEqual(context['assignment_workspaces'], [workspace])
            self.assertEqual(context['assignment_deliveries'], [delivery])
            self.assertEqual(context['assignment_contracts'], [contract])
        worker = ProtocolProvider('worker', [{**message('submit'), 'inspect':inspect}])
        reviewer = ProtocolProvider('reviewer', [{**self.planned(), 'inspect':inspect}, message('accept')])
        report = self.monitor(worker, reviewer, assignment_workspaces=[workspace],
            assignment_deliveries=[delivery], assignment_contracts={'EXTERNAL':contract}).run()
        self.assertEqual(report.status, 'done', report.summary)

    def test_paseo_reads_completed_transcript_and_preserves_session_before_waiting(self):
        from auto_monitor.providers import TurnResult
        worker=ProtocolProvider('paseo',[{**message('submit'),'session_id':'11111111-1111-1111-1111-111111111111',
            'execute':lambda _:'Path("app.py").write_text("isolated copy")'}])
        reviewer=ProtocolProvider('paseo',[
            {**self.planned({**self.final,'kind':'verification'}),'session_id':'22222222-2222-2222-2222-222222222222'},
            {**message('accept',module_ids=['main']),'session_id':'33333333-3333-3333-3333-333333333333'}])
        monitor=self.monitor(worker,reviewer)
        latest={}
        def wait(provider,session,launch,started,role,index):
            state=json.loads((self.run/'state.json').read_text())
            self.assertEqual(state['session_id' if role=='worker' else 'active_reviewer_session_id'],session)
            latest['text']=json.loads(launch.stdout)['result']
            return TurnResult(text='',stdout='{"status":"idle"}',exit_code=0)
        with (patch.object(monitor,'_wait_for_paseo',side_effect=wait),
              patch('auto_monitor.providers.paseo_transcript',side_effect=lambda *args:latest['text']),
              patch('auto_monitor.command_runner._paseo_stop',return_value=True) as previous_stop,
              patch('auto_monitor.command_runner._paseo_archive',return_value=True),
              patch('auto_monitor.supervisor._paseo_stop',return_value=True) as final_stop,
              patch('auto_monitor.supervisor._paseo_archive',return_value=True)):
            report=monitor.run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(previous_stop.call_count+final_stop.call_count,3)
        self.assertEqual(self.source.read_text(),'def parse_input(): return 42\n')
        self.assertEqual((self.root/'.worker-execution/run/1/source/app.py').read_text(),'isolated copy')

    def test_provider_extracts_direct_and_native_structured_protocol_messages(self):
        from auto_monitor.providers import extract_text
        value=pipeline_protocol.empty('submit','实际结果')
        for event in (value,{'type':'result','structured_output':value},
                      {'type':'end','structuredOutput':value}):
            text,structured=extract_text(json.dumps(event))
            self.assertTrue(structured)
            self.assertEqual(json.loads(text),value)

    def test_paseo_format_retry_uses_fresh_source_without_overwriting_previous_evidence(self):
        from auto_monitor.providers import TurnResult
        first_source = self.root/'.worker-execution/run/1/source'
        artifact = first_source/'evidence.txt'
        def verify_copy(context):
            return ('assert not Path("stale.py").exists()\n'
                    f'assert Path.cwd() == Path({context["execution_source"]!r})\n'
                    f'assert Path({str(artifact)!r}).read_text() == "first evidence"')
        worker = ProtocolProvider('paseo', [
            {'verdict':{}, 'execute':lambda _:'Path("stale.py").write_text("old")\nPath("evidence.txt").write_text("first evidence")'},
            {**message('submit', execution_results=[{'check_id':'copy', 'command':'verify fresh source',
                'status':'passed', 'exit_code':0, 'stdout':'', 'stderr':'', 'artifacts':[str(artifact)]}]),
             'execute':verify_copy}])
        reviewer = ProtocolProvider('paseo', [self.planned({**self.final, 'kind':'verification'}), message('accept')])
        for prefix, provider in [('11111111', worker), ('22222222', reviewer)]:
            for index, script in enumerate(provider.scripts):
                script['session_id'] = f'{prefix}-1111-1111-1111-{index+1:012d}'
        monitor = self.monitor(worker, reviewer)
        latest = {}
        def wait(provider, session, launch, started, role, index):
            latest['text'] = json.loads(launch.stdout)['result']
            return TurnResult(text='', stdout='{"status":"idle"}', exit_code=0)
        with (patch.object(monitor, '_wait_for_paseo', side_effect=wait),
              patch('auto_monitor.providers.paseo_transcript', side_effect=lambda *args:latest['text']),
              patch('auto_monitor.command_runner._paseo_stop', return_value=True),
              patch('auto_monitor.command_runner._paseo_archive', return_value=True),
              patch('auto_monitor.supervisor._paseo_stop', return_value=True),
              patch('auto_monitor.supervisor._paseo_archive', return_value=True)):
            report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        state = json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertNotEqual(Path(state['execution_source']), first_source)
        self.assertEqual(artifact.read_text(), 'first evidence')
        self.assertEqual(self.source.read_text(), 'def parse_input(): return 42\n')

    def test_previously_captured_v1_report_does_not_need_new_retirement_field(self):
        value=pipeline_protocol.empty('submit','历史已捕获结果')
        value.pop('retired_task_ids')
        parsed=pipeline_protocol.parse(json.dumps(value),'execute')
        self.assertEqual(parsed['retired_task_ids'],[])

    def test_gateway_failure_retries_same_reviewer_with_saved_worker_result(self):
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned(),
            {**message('accept'),'exit_code':1,'stderr':'HTTP status 503 Service Unavailable'},
            message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),1)
        self.assertEqual(len(reviewer.calls),3)
        self.assertIn('HTTP status 503',reviewer.calls[-1]['prompt'])

    def test_worker_transport_retry_reuses_execution_root_and_partial_outputs(self):
        roots=[]
        def first(context):
            root=Path(context['execution_root']);roots.append(root)
            return f'Path({str(root/"completed.txt")!r}).write_text("completed before disconnect")'
        def resume(context):
            self.assertEqual(Path(context['execution_root']),roots[0])
            self.assertEqual((roots[0]/'completed.txt').read_text(),'completed before disconnect')
            self.assertTrue(Path(context['previous_attempt_log']).exists())
        worker=ProtocolProvider('worker',[
            {**message('submit'),'exit_code':1,'stderr':'stream disconnected before completion','execute':first},
            {**message('submit'),'inspect':resume}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(report.rounds,1)

    def test_pause_at_role_boundary_preserves_worker_result_until_continue(self):
        import threading,time
        from auto_monitor.storage import write_json
        worker=ProtocolProvider('worker',[{**message('submit'),
            'inspect':lambda _:write_json(self.run/'control.json',{'action':'pause'})}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        observed=[]
        def release():
            deadline=time.monotonic()+4
            while time.monotonic()<deadline:
                heartbeat=self.run/'heartbeat'
                if heartbeat.exists() and 'paused at a turn boundary' in heartbeat.read_text():
                    observed.append(len(reviewer.calls))
                    write_json(self.run/'control.json',{'action':'continue'})
                    return
                time.sleep(.02)
            write_json(self.run/'control.json',{'action':'continue'})
        thread=threading.Thread(target=release,daemon=True);thread.start()
        report=self.monitor(worker,reviewer).run();thread.join(timeout=5)
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(observed,[1])
        self.assertEqual(len(worker.calls),1)

    def test_reviewer_evidence_request_is_executed_by_same_worker_without_registration(self):
        readonly = {**self.final, 'kind': 'verification'}
        observed = []
        def execute(context):
            self.assertIn('补采真实基准', context['requests'])
            root = Path(context['execution_root'])
            observed.append(root)
            return f'Path({str(root/"raw.txt")!r}).write_text("rows=256 mode=bloom")'
        worker = ProtocolProvider('worker', [message('submit'), {**message('submit'), 'execute': execute}])
        reviewer = ProtocolProvider('reviewer', [self.planned(readonly),
            message('revise', requests=['补采真实基准']),
            {**message('accept', evidence=['raw.txt'], module_ids=['main']),
             'inspect': lambda _: self.assertEqual((observed[-1]/'raw.txt').read_text(), 'rows=256 mode=bloom')}])
        monitor = self.monitor(worker, reviewer)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(self.source.read_text(), 'def parse_input(): return 42\n')
        self.assertFalse((self.run/'field-handoff.json').exists())

    def test_invalid_reviewer_format_retries_reviewer_without_repeating_worker(self):
        worker = ProtocolProvider('worker', [message('submit')])
        bad = message('accept'); bad['verdict']['candidate_id'] = 'wrong'; bad['bind'] = False
        reviewer = ProtocolProvider('reviewer', [self.planned(), bad, message('accept', module_ids=['main'])])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(len(reviewer.calls), 3)
        self.assertIn('原角色定向格式修正', reviewer.calls[-1]['prompt'])

    def test_worker_cannot_smuggle_a_plan_in_submit_and_correction_keeps_source(self):
        def correct(context):
            self.assertTrue(context['handoff']['repair_only'])
            self.assertEqual(self.source.read_text(), 'def parse_input(): return 43\n')
            self.assertEqual(context['task']['id'], self.final['id'])
        worker = ProtocolProvider('worker', [
            {**message('submit', plan=[{**self.final, 'id': 'UNAUTHORIZED'}]),
             'execute': lambda _: f'Path({str(self.source)!r}).write_text("def parse_input(): return 43\\n")'},
            {**message('submit'), 'inspect': correct}])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', module_ids=['main'])])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertEqual(len(reviewer.calls), 2)
        state = json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual([row['task']['id'] for row in state['routing']['function_tasks']['accepted']], [self.final['id']])
        self.assertIn('plan 不属于当前阶段', worker.calls[-1]['prompt'])

    def test_reviewer_accept_cannot_replace_plan_before_acceptance(self):
        monitor = None
        def correct(context):
            self.assertTrue(context['handoff']['repair_only'])
            self.assertFalse(monitor.function_tasks.accepted)
            self.assertEqual(monitor.function_tasks.current['id'], self.final['id'])
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned(),
            message('accept', plan=[{**self.final, 'id': 'UNAUTHORIZED'}]),
            {**message('accept', module_ids=['main']), 'inspect': correct}])
        monitor = self.monitor(worker, reviewer)
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(len(reviewer.calls), 3)

    def test_invalid_dependency_plan_stops_after_three_format_corrections(self):
        invalid={**self.final,'depends_on':['UNDEFINED']}
        worker=ProtocolProvider('worker',[])
        reviewer=ProtocolProvider('reviewer',[self.planned(invalid) for _ in range(3)])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'action_required',report.summary)
        self.assertIn('depends_on',report.summary)
        self.assertEqual(len(reviewer.calls),3);self.assertFalse(worker.calls)

    def test_format_exhaustion_with_referee_survives_restart_and_saved_report_recovery(self):
        invalid = {**self.final, 'depends_on': ['UNDEFINED']}
        worker = ProtocolProvider('worker', [])
        reviewer = ProtocolProvider('reviewer', [self.planned(invalid) for _ in range(3)])
        report = self.monitor(worker, reviewer, referee=True).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(reviewer.calls), 3)
        self.assertFalse(worker.calls)
        state_path = self.run/'protocol-pipeline.json'
        state = json.loads(state_path.read_text())
        self.assertEqual(state['phase'], 'wait')
        self.assertEqual(state['format_attempts'], 3)
        self.assertEqual(state['failed_stage'], 'plan')
        for _ in range(2):
            replay_worker = ProtocolProvider('worker', [])
            replay_reviewer = ProtocolProvider('reviewer', [])
            resumed = self.monitor(replay_worker, replay_reviewer, referee=True, resume=True).run()
            self.assertEqual(resumed.status, 'action_required', resumed.summary)
            self.assertFalse(replay_worker.calls)
            self.assertFalse(replay_reviewer.calls)
            self.assertEqual(json.loads(state_path.read_text())['format_attempts'], 3)
        # A saved report from another role cannot reopen the exhausted phase.
        state['captured_turn'] = {'stage': 'recover', 'turn': {'text': '{}'}}
        from auto_monitor.storage import write_json
        write_json(state_path, state, durable=True)
        replay_worker = ProtocolProvider('worker', [])
        replay_reviewer = ProtocolProvider('reviewer', [])
        resumed = self.monitor(replay_worker, replay_reviewer, referee=True, resume=True).run()
        self.assertEqual(resumed.status, 'action_required')
        self.assertFalse(replay_worker.calls)
        self.assertFalse(replay_reviewer.calls)
        # Use the existing captured-result recovery path; normal binding and
        # schema validation must still run before accepting the correction.
        corrected = self.planned()['verdict']
        corrected.update(task_id='', candidate_id='', input_revision=state['input_revision'])
        output = self.run/'manual-plan.json'
        output.write_text(json.dumps(corrected))
        state['captured_turn'] = {'stage': 'plan', 'round': state['round'], 'turn': {
            'text': json.dumps(corrected), 'session_id': 'saved-plan', 'exit_code': 0,
            'timed_out': False, 'elapsed_s': 0.01, 'output_path': str(output),
            'command': [], 'structured': True, 'stderr': '', 'interruption': ''}}
        invalid_saved = json.loads(json.dumps(state))
        invalid_saved['captured_turn']['turn']['text'] = '{}'
        write_json(state_path, invalid_saved, durable=True)
        replay_worker = ProtocolProvider('worker', [])
        replay_reviewer = ProtocolProvider('reviewer', [])
        rejected = self.monitor(replay_worker, replay_reviewer, referee=True, resume=True).run()
        self.assertEqual(rejected.status, 'action_required')
        self.assertFalse(replay_worker.calls)
        self.assertFalse(replay_reviewer.calls)
        state['format_attempts'] = json.loads(state_path.read_text())['format_attempts']
        self.assertEqual(state['format_attempts'], 4)
        wrong_round = json.loads(json.dumps(state))
        wrong_round['captured_turn']['round'] = state['round'] + 1
        write_json(state_path, wrong_round, durable=True)
        replay_worker = ProtocolProvider('worker', [])
        replay_reviewer = ProtocolProvider('reviewer', [])
        rejected = self.monitor(replay_worker, replay_reviewer, referee=True, resume=True).run()
        self.assertEqual(rejected.status, 'action_required')
        self.assertFalse(replay_reviewer.calls)
        self.assertFalse(replay_worker.calls)
        write_json(state_path, state, durable=True)
        replay_worker = ProtocolProvider('worker', [])
        replay_reviewer = ProtocolProvider('reviewer', [])
        with patch('auto_monitor.protocol_pipeline._input_revision', return_value='changed-input'):
            rejected = self.monitor(replay_worker, replay_reviewer, referee=True, resume=True).run()
        self.assertEqual(rejected.status, 'action_required')
        self.assertFalse(replay_reviewer.calls)
        self.assertFalse(replay_worker.calls)
        write_json(state_path, state, durable=True)
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [message('accept', module_ids=['main'])])
        resumed = self.monitor(worker, reviewer, referee=True, resume=True).run()
        self.assertEqual(resumed.status, 'done', resumed.summary)
        self.assertEqual(len(worker.calls), 1)
        self.assertEqual(len(reviewer.calls), 1)

    def test_format_exhaustion_stops_worker_reviewer_and_referee_without_new_calls(self):
        for stage in ('execute', 'review', 'recover'):
            with self.subTest(stage=stage):
                run_dir = self.root/('run-' + stage)
                bad = [message('invalid') for _ in range(3)]
                worker = ProtocolProvider('worker', bad if stage == 'execute' else [
                    message('replan', requests=['裁决当前范围'], evidence=['当前任务需要裁决'])
                    if stage == 'recover' else message('submit')])
                reviewer = ProtocolProvider('reviewer', [self.planned(), *([] if stage == 'execute' else bad)])
                report = self.monitor(worker, reviewer, referee=True, run_dir=run_dir).run()
                self.assertEqual(report.status, 'action_required', report.summary)
                self.assertEqual(len(worker.calls), 3 if stage == 'execute' else 1)
                self.assertEqual(len(reviewer.calls), 1 if stage == 'execute' else 4)
                state = json.loads((run_dir/'protocol-pipeline.json').read_text())
                self.assertEqual(state['failed_stage'], stage)
                self.assertEqual(state['format_attempts'], 3)
                replay_worker = ProtocolProvider('worker', [])
                replay_reviewer = ProtocolProvider('reviewer', [])
                resumed = self.monitor(replay_worker, replay_reviewer, referee=True,
                                       run_dir=run_dir, resume=True).run()
                self.assertEqual(resumed.status, 'action_required')
                self.assertFalse(replay_worker.calls)
                self.assertFalse(replay_reviewer.calls)

    def test_inserted_repair_preserves_omitted_pending_assignments(self):
        first={**self.final,'id':'ORIGINAL','delivery_scope':'function'}
        final={**self.final,'id':'COMPLETE','depends_on':['ORIGINAL']}
        repair={**self.final,'id':'REPAIR','delivery_scope':'function'}
        worker=ProtocolProvider('worker',[message('submit') for _ in range(4)])
        reviewer=ProtocolProvider('reviewer',[
            message('dispatch',plan=[first,final],modules=_verdict('continue')['modules']),
            message('dispatch',plan=[repair]),message('accept'),
            message('accept'),message('accept'),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,max_rounds=5).run()
        self.assertEqual(report.status,'done',report.summary)
        accepted=json.loads((self.run/'state.json').read_text())['function_tasks']['accepted']
        self.assertEqual([row['task']['id'] for row in accepted],['REPAIR','ORIGINAL','COMPLETE'])
        self.assertEqual(len(worker.calls),4)

    def test_reviewer_can_explicitly_retire_pending_assignment_with_replacement(self):
        first={**self.final,'id':'ORIGINAL','delivery_scope':'function'}
        final={**self.final,'id':'COMPLETE','depends_on':['ORIGINAL']}
        replacement={**self.final,'id':'REPLACEMENT','delivery_scope':'function'}
        updated={**final,'depends_on':['REPLACEMENT']}
        worker=ProtocolProvider('worker',[message('submit') for _ in range(3)])
        reviewer=ProtocolProvider('reviewer',[
            message('dispatch',plan=[first,final],modules=_verdict('continue')['modules']),
            message('dispatch','用明确的新派单替代未验收的旧实现',plan=[replacement,updated],retired_task_ids=['ORIGINAL']),
            message('accept'),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['retired_tasks'][0]['id'],'ORIGINAL')
        self.assertEqual([row['task']['id'] for row in state['routing']['function_tasks']['accepted']],['REPLACEMENT','COMPLETE'])

    def test_resume_removes_obsolete_terminal_report_before_new_role_starts(self):
        worker=ProtocolProvider('worker',[message('submit')]);reviewer=ProtocolProvider('reviewer',[self.planned()])
        report=self.monitor(worker,reviewer,max_agent_calls=2).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        self.assertTrue((self.run/'report.json').exists())
        worker=ProtocolProvider('worker',[])
        reviewer=ProtocolProvider('reviewer',[{**message('accept',module_ids=['main']),
            'inspect':lambda _:self.assertFalse((self.run/'report.json').exists())}])
        report=self.monitor(worker,reviewer,resume=True,max_agent_calls=4).run()
        self.assertEqual(report.status,'done',report.summary)

    def test_following_planning_stage_does_not_require_previous_candidate_report(self):
        first={**self.final,'id':'FIRST','delivery_scope':'function'}
        final={**self.final,'id':'LAST','depends_on':['FIRST']}
        def inspect(context):
            self.assertIsNone(context['worker_report']);self.assertIsNone(context['reviewer_report'])
            self.assertEqual((context['task_id'],context['candidate_id']),('',''))
        worker=ProtocolProvider('worker',[message('submit'),message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned(first),message('accept'),
            {**message('dispatch',plan=[final]),'inspect':inspect},message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)

    def test_referee_routes_missing_assignment_to_planner_instead_of_unbound_review(self):
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[
            message('wait',wait_condition='误以为规划前需要 Worker 报告'),
            message('retry_reviewer'),message('replan',requests=['按原需求继续规划']),
            self.planned(),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,referee=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),1)

    def test_planning_failure_cannot_retry_worker_even_with_previous_worker_report(self):
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned()])
        report=self.monitor(worker,reviewer,max_agent_calls=2).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        path=self.run/'protocol-pipeline.json'
        state=json.loads(path.read_text())
        state.update(phase='recover',failed_stage='plan',error='重复派单编号')
        path.write_text(json.dumps(state))
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[
            message('retry_worker',requests=['修正计划']),message('retry_reviewer'),
            message('replan',requests=['修正计划']),self.planned(),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True,referee=True,max_agent_calls=12).run()
        self.assertEqual(report.status,'done',report.summary)
        stages=[json.JSONDecoder().raw_decode(call['prompt'].split('本轮结构化输入：\n',1)[1])[0]['stage']
                for call in reviewer.calls]
        self.assertEqual(stages,['recover','recover','recover','plan','review'])
        self.assertEqual(len(worker.calls),1)

    def test_protocol_storage_stop_registers_condition_without_changing_granted_limit(self):
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[])
        report=self.monitor(worker,reviewer,max_run_bytes=1).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        wait=json.loads((self.run/'recovery-wait.json').read_text())
        self.assertEqual(wait['condition'],'run_storage');self.assertEqual(wait['phase'],'pending')
        self.assertEqual(json.loads((self.run/'state.json').read_text())['usage']['max_run_bytes'],1)

    def test_network_wait_resumes_reviewer_and_does_not_repeat_completed_worker(self):
        unavailable={**message('accept'),'exit_code':1,'stderr':'HTTP status 503 Service Unavailable'}
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned(),*[unavailable.copy() for _ in range(3)]])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'action_required',report.summary)
        wait=json.loads((self.run/'recovery-wait.json').read_text())
        self.assertEqual(wait['condition'],'model_transport')
        worker=ProtocolProvider('worker',[])
        reviewer=ProtocolProvider('reviewer',[message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True).run()
        self.assertEqual(report.status,'done',report.summary);self.assertFalse(worker.calls)

    def test_pruned_history_resume_does_not_duplicate_round_counts_or_lose_artifacts(self):
        from console.protocol_view import read_artifact
        first={**self.final,'id':'FIRST','delivery_scope':'function'}
        final={**self.final,'id':'LAST','depends_on':['FIRST']}
        def output(context):
            path=Path(context['execution_root'])/'raw.txt'
            worker.scripts[0]['verdict']['execution_results']=[{
                'check_id':'observation','command':'observe','status':'passed','exit_code':0,
                'stdout':str(path),'stderr':'','artifacts':[]}]
        # Bind the file reference before the provider serializes its response.
        worker=ProtocolProvider('worker',[{**message('submit'),'inspect':output,
            'execute':lambda c:f'Path({str(Path(c["execution_root"])/"raw.txt")!r}).write_text("evidence")'},message('submit')])
        reviewer=ProtocolProvider('reviewer',[
            message('dispatch',plan=[first,final],modules=_verdict('continue')['modules']),message('accept')])
        report=self.monitor(worker,reviewer,keep_rounds=1,max_agent_calls=4).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        state=json.loads((self.run/'state.json').read_text())
        self.assertEqual(state['history']['pruned_worker_rounds'],1)
        self.assertEqual(read_artifact(self.run,state,'1/raw.txt'),b'evidence')
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,keep_rounds=1,resume=True,max_agent_calls=6).run()
        self.assertEqual(report.status,'done',report.summary);self.assertEqual(report.rounds,2)
        self.assertEqual(json.loads((self.run/'state.json').read_text())['history']['pruned_worker_rounds'],1)

    def test_router_preserves_failed_results_and_follows_independent_acceptance(self):
        failed = {'check_id': 'check:1', 'command': 'exit 7', 'status': 'failed', 'exit_code': 7,
                  'stdout': '', 'stderr': 'actual-error.log', 'artifacts': []}
        worker = ProtocolProvider('worker', [message('submit', execution_results=[failed])])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', 'Reviewer 已核实该失败属于另一范围', module_ids=['main'])])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(report.records[0].watcher_result['protocol']['execution_results'], [failed])

    def test_wait_resume_preserves_budget_and_accepted_protocol_records(self):
        worker = ProtocolProvider('worker', [message('wait', wait_condition='测试服务暂不可用')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        checkpoint = json.loads((self.run/'state.json').read_text())
        before = checkpoint['usage']['agent_calls']
        retired = {'planning_rejection': {'reason': []}, 'function_issue_ids':'retired',
                   'deferred_replan':'retired', 'module_cleanup_pending':True, 'dispatch_binding':'retired'}
        (self.run/'state.json').write_text(json.dumps({**checkpoint, **retired}))
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [message('accept', module_ids=['main'])])
        report = self.monitor(worker, reviewer, resume=True).run()
        self.assertEqual(report.status, 'done', report.summary)
        state = json.loads((self.run/'state.json').read_text())
        self.assertEqual(state['usage']['agent_calls'], before+2)
        self.assertFalse(set(retired) & state.keys())
        from auto_monitor.function_tasks import FunctionTasks
        self.assertEqual(len(FunctionTasks(state['function_tasks']).accepted), 1)

    def test_worker_wait_does_not_invoke_accepting_reviewer(self):
        worker = ProtocolProvider('worker', [message('wait', wait_condition='等待不可替代的外部服务')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', module_ids=['main'])])
        report = self.monitor(worker, reviewer).run()
        self.assertEqual(report.status, 'action_required', report.summary)
        self.assertEqual(len(reviewer.calls), 1)
        self.assertEqual(len(worker.calls), 1)
        state = json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertFalse(state['routing']['function_tasks']['accepted'])
        self.assertEqual(state['resume_phase'], 'execute')

    def test_accept_entry_rejects_legacy_wait_replan_or_missing_submit_before_publication(self):
        from types import SimpleNamespace
        from auto_monitor.function_tasks import validate
        from auto_monitor.protocol_pipeline import _accept
        monitor = self.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []))
        monitor.function_tasks.current = validate(self.final)
        for action in ('wait', 'replan', None):
            with self.subTest(action=action):
                worker = SimpleNamespace(role='worker', index=1,
                    watcher_result={'protocol': {} if action is None else {'action': action}})
                with patch('auto_monitor.protocol_pipeline._publish') as publish:
                    with self.assertRaisesRegex(ValueError, 'submit'):
                        _accept(monitor, {'action': 'accept'}, {'round': 1}, [worker])
                publish.assert_not_called()
                self.assertFalse(monitor.function_tasks.accepted)

    def test_native_worker_verification_keeps_source_readonly_and_artifacts_writable(self):
        from auto_monitor.isolation import EvidenceIsolation
        from auto_monitor.providers import PreparedCommand
        root = self.root/'artifacts'; root.mkdir()
        probe = ('from pathlib import Path\n'
                 f'source=Path({str(self.source)!r})\n'
                 'try: source.write_text("unexpected")\n'
                 'except OSError: pass\n'
                 'else: raise SystemExit("source became writable")\n'
                 f'Path({str(root/"result")!r}).write_text("ok")\n')
        command = EvidenceIsolation(self.root, self.run, root).wrap(PreparedCommand([sys.executable, '-c', probe]), 'codex')
        completed = subprocess.run(command.argv, capture_output=True, text=True)
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual((root/'result').read_text(), 'ok')

    def test_approved_candidate_is_published_once_and_staging_is_preserved(self):
        def git(*args):
            return subprocess.check_output(['git', '-C', str(self.root), *args], text=True).strip()
        (self.root/'.gitignore').write_text('run/\n__pycache__/\n')
        git('init', '-q'); git('add', '.')
        git('-c', 'user.name=Test', '-c', 'user.email=test@local', 'commit', '-qm', '初始版本')
        before = git('rev-parse', 'HEAD')
        (self.root/'unrelated.txt').write_text('保留用户暂存内容')
        git('add', 'unrelated.txt')
        worker = ProtocolProvider('worker', [{**message('submit', '修改返回结果', evidence=['app.py']),
            'execute': lambda _: f'Path({str(self.source)!r}).write_text("def parse_input(): return 43\\n")'}])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', evidence=['app.py'], module_ids=['main'])])
        report = self.monitor(worker, reviewer, git_history='required').run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertNotEqual(git('rev-parse', 'HEAD'), before)
        self.assertEqual(git('rev-list', '--count', before+'..HEAD'), '1')
        self.assertIn('return 43', git('show', 'HEAD:app.py'))
        self.assertEqual(git('diff', '--cached', '--name-only'), 'unrelated.txt')
        self.assertIn('Checks: 1/1 passed.', git('log', '-1', '--format=%B'))

    def test_completed_session_cleanup_resumes_publication_without_more_role_calls(self):
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        monitor=self.monitor(worker,reviewer)
        with patch.object(monitor,'_close_delivered_sessions',return_value=['temporary archive failure']):
            report=monitor.run()
        self.assertEqual(report.status,'recovery_failed',report.summary)
        self.assertEqual(json.loads((self.run/'recovery-wait.json').read_text())['condition'],'session_cleanup')
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[])
        report=self.monitor(worker,reviewer,resume=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertFalse(worker.calls or reviewer.calls)
        self.assertEqual(len(json.loads((self.run/'state.json').read_text())['function_tasks']['accepted']),1)

    def test_queue_is_claimed_only_after_current_requirement_is_accepted(self):
        next_task = {**self.final, 'id': 'QUEUED'}
        worker = ProtocolProvider('worker', [message('submit'), message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', module_ids=['main']),
            message('dispatch', plan=[next_task]), message('accept', module_ids=['main'])])
        monitor = self.monitor(worker, reviewer)
        original = worker._command
        def append_queue(*args):
            if not worker.calls:
                monitor.requirement_queue.append('补充下一项需求')
            return original(*args)
        worker._command = append_queue
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        first = json.JSONDecoder().raw_decode(worker.calls[0]['prompt'].split('本轮结构化输入：\n')[1])[0]
        second = json.JSONDecoder().raw_decode(worker.calls[1]['prompt'].split('本轮结构化输入：\n')[1])[0]
        self.assertEqual(first['requirement'], '实现并验证当前需求')
        self.assertEqual(second['requirement'], '补充下一项需求')

    def test_rework_and_evidence_only_round_publish_the_entire_assignment_after_resume(self):
        def git(*args):
            return subprocess.check_output(['git','-C',str(self.root),*args],text=True).strip()
        (self.root/'.gitignore').write_text('run/\n__pycache__/\n')
        git('init','-q');git('add','.')
        git('-c','user.name=Test','-c','user.email=test@local','commit','-qm','初始版本')
        before=git('rev-parse','HEAD')
        unrelated=self.root/'unrelated.py';unrelated.write_text('private draft\n')
        worker=ProtocolProvider('worker',[
            {**message('submit'),'execute':lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return 43\\n")'},
            {**message('submit'),'execute':lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return 44\\n")'},
        ])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('revise',requests=['修正边界']),
            message('revise',requests=['补交执行证据，保留实现'])])
        first=self.monitor(worker,reviewer,git_history='required',max_agent_calls=5).run()
        self.assertEqual(first.status,'budget_exceeded',first.summary)
        self.assertEqual(git('rev-parse','HEAD'),before)
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,git_history='required',resume=True,max_agent_calls=10).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git('show','HEAD:app.py'),'def parse_input(): return 44')
        self.assertEqual(git('rev-list','--count',before+'..HEAD'),'1')
        self.assertNotIn('unrelated.py',git('ls-tree','-r','--name-only','HEAD'))
        self.assertEqual(unrelated.read_text(),'private draft\n')

    def test_inserted_repair_retains_suspended_assignments_original_publication_baseline(self):
        def git(*args):
            return subprocess.check_output(['git','-C',str(self.root),*args],text=True).strip()
        other=self.root/'other.py';other.write_text('helper = 1\n')
        (self.root/'.gitignore').write_text('run/\n__pycache__/\n')
        git('init','-q');git('add','.')
        git('-c','user.name=Test','-c','user.email=test@local','commit','-qm','初始版本')
        original=git('rev-parse','HEAD')
        repair={**self.final,'id':'REPAIR','file':'other.py','symbol':'helper',
                'delivery_scope':'function','criterion_ids':['main:1'],'depends_on':[]}
        # The repair concerns another file; original work must remain pending
        # until its own Reviewer acceptance after the inserted assignment.
        worker=ProtocolProvider('worker',[
            {**message('submit'),'execute':lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return 45\\n")'},
            {**message('submit'),'execute':lambda _:f'Path({str(other)!r}).write_text("helper = 2\\n")'},
            message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('dispatch',plan=[repair,{'id':self.final['id']}]),
            message('accept'),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,git_history='required').run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git('show','HEAD:app.py'),'def parse_input(): return 45')
        self.assertEqual(git('show','HEAD:other.py'),'helper = 2')
        self.assertEqual(git('rev-list','--count',original+'..HEAD'),'2')
        self.assertEqual(git('show','HEAD^:app.py'),'def parse_input(): return 42')

    def test_crash_after_git_publication_resumes_without_duplicate_commit_or_worker(self):
        def git(*args):
            return subprocess.check_output(['git','-C',str(self.root),*args],text=True).strip()
        (self.root/'.gitignore').write_text('run/\n__pycache__/\n')
        git('init','-q');git('add','.')
        git('-c','user.name=Test','-c','user.email=test@local','commit','-qm','初始版本')
        before=git('rev-parse','HEAD')
        worker=ProtocolProvider('worker',[{**message('submit'),
            'execute':lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return 43\\n")'}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        monitor=self.monitor(worker,reviewer,git_history='required')
        original=monitor._event
        def crash(event,**kwargs):
            if event=='approved_local_commit':raise SystemExit('simulated crash after ref update')
            return original(event,**kwargs)
        with patch.object(monitor,'_event',side_effect=crash),self.assertRaises(SystemExit):monitor.run()
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[])
        report=self.monitor(worker,reviewer,git_history='required',resume=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(git('rev-list','--count',before+'..HEAD'),'1')
        self.assertEqual(len(worker.calls)+len(reviewer.calls),0)
        self.assertEqual(len(json.loads((self.run/'state.json').read_text())['function_tasks']['accepted']),1)

    def test_budget_stop_and_resume_do_not_repeat_completed_worker(self):
        worker = ProtocolProvider('worker', [message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned()])
        first = self.monitor(worker, reviewer, max_agent_calls=2).run()
        self.assertEqual(first.status, 'budget_exceeded', first.summary)
        self.assertEqual(json.loads((self.run/'protocol-pipeline.json').read_text())['phase'], 'review')
        reviewer = ProtocolProvider('reviewer', [message('accept', module_ids=['main'])])
        worker = ProtocolProvider('worker', [])
        report = self.monitor(worker, reviewer, resume=True, max_agent_calls=4).run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 0)

    def test_new_user_instruction_during_review_is_replanned_before_publication(self):
        worker = ProtocolProvider('worker', [message('submit'), message('submit')])
        reviewer = ProtocolProvider('reviewer', [self.planned(), message('accept', module_ids=['main']),
            message('dispatch', plan=[{'id': 'FINAL'}]), message('accept', module_ids=['main'])])
        monitor = self.monitor(worker, reviewer)
        original = reviewer._command
        def amend(*args):
            command = original(*args)
            if len(reviewer.calls) == 2:
                monitor.directions.append('增加当前派单的一个边界验证')
            return command
        reviewer._command = amend
        report = monitor.run()
        self.assertEqual(report.status, 'done', report.summary)
        self.assertEqual(len(worker.calls), 2)
        self.assertIn('增加当前派单的一个边界验证', reviewer.calls[2]['prompt'])

    def test_captured_worker_result_survives_post_execution_budget_stop(self):
        from auto_monitor.supervisor_models import BudgetExceeded
        marker=self.root/'executions'
        worker=ProtocolProvider('worker',[{**message('submit'),
            'execute':lambda _:f'Path({str(marker)!r}).write_text("once")'}])
        reviewer=ProtocolProvider('reviewer',[self.planned()])
        monitor=self.monitor(worker,reviewer)
        original=monitor._check_budget
        def stop_after_capture(*args,**kwargs):
            captured=getattr(monitor,'_protocol_state',{}).get('captured_turn',{})
            if captured.get('stage')=='execute': raise BudgetExceeded('runtime budget reached after capture')
            return original(*args,**kwargs)
        with patch.object(monitor,'_check_budget',side_effect=stop_after_capture):
            report=monitor.run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        self.assertEqual(marker.read_text(),'once')
        worker=ProtocolProvider('worker',[])
        reviewer=ProtocolProvider('reviewer',[message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),0)

    def test_referee_recovery_instructions_are_forwarded_to_worker(self):
        worker=ProtocolProvider('worker',[message('wait',wait_condition='需准备隔离测试环境'),message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned(),
            message('retry_worker',requests=['在本轮执行目录准备测试数据库']),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,referee=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertIn('在本轮执行目录准备测试数据库',worker.calls[-1]['prompt'])

    def test_worker_format_correction_preserves_source_and_does_not_repeat_execution(self):
        invalid=message('submit');invalid['verdict']['extra']='invalid'
        invalid['execute']=lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return 43\\n")'
        def report_only(context):
            return (f'\ntry: Path({str(self.source)!r}).write_text("repeated execution")\n'
                    'except OSError: pass\nelse: raise SystemExit("report correction can modify source")\n'
                    f'Path({str(Path(context["execution_root"])/"corrected")!r}).write_text("report only")')
        worker=ProtocolProvider('worker',[invalid,{**message('submit'),'execute':report_only}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertIn('return 43',self.source.read_text())
        self.assertEqual((self.root/'.worker-execution/run/1/corrected').read_text(),'report only')
        self.assertEqual(report.rounds,1)

    def test_non_code_task_resumes_without_enabling_function_gates(self):
        for task_type in ('documentation','deployment'):
            with self.subTest(task_type=task_type):
                run=self.root/task_type
                worker=ProtocolProvider('worker',[message('submit')])
                reviewer=ProtocolProvider('reviewer',[self.planned()])
                report=self.monitor(worker,reviewer,task_type=task_type,run_dir=run,
                    function_dispatch=False,full_function_plan=False,max_agent_calls=2).run()
                self.assertEqual(report.status,'budget_exceeded',report.summary)
                worker=ProtocolProvider('worker',[])
                reviewer=ProtocolProvider('reviewer',[message('accept',module_ids=['main'])])
                report=self.monitor(worker,reviewer,task_type=task_type,run_dir=run,resume=True,
                    function_dispatch=False,full_function_plan=False,max_agent_calls=4).run()
                self.assertEqual(report.status,'done',report.summary)
                state=json.loads((run/'state.json').read_text())
                self.assertFalse(state['function_dispatch'] or state['full_function_plan'] or state['function_gate'])

    def test_protocol_integration_resumes_without_legacy_scope_registration(self):
        integration={key:value for key,value in self.final.items() if key not in ('file','symbol')}
        integration.update(kind='integration',integration_scope='reviewer-defined',
            targets=[{'file':'app.py','symbol':'parse_input'},{'file':'client.py','symbol':'consume'}],
            atomic_reason='调用方与返回结构需要一起调整')
        (self.root/'client.py').write_text('def consume(): return 42\n')
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[self.planned(integration)])
        report=self.monitor(worker,reviewer,max_agent_calls=2).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        worker=ProtocolProvider('worker',[]);reviewer=ProtocolProvider('reviewer',[message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True,max_agent_calls=4).run()
        self.assertEqual(report.status,'done',report.summary);self.assertFalse(worker.calls)

    def test_referee_elapsed_time_survives_resume(self):
        worker=ProtocolProvider('worker',[message('wait',wait_condition='执行环境暂不可用')])
        reviewer=ProtocolProvider('reviewer',[self.planned(),
            message('retry_worker',requests=['在执行目录准备依赖'])])
        report=self.monitor(worker,reviewer,referee=True,max_agent_calls=3).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        before=json.loads((self.run/'state.json').read_text())['usage']['stage_elapsed_s']['referee']
        self.assertGreater(before,0)
        worker=ProtocolProvider('worker',[message('submit')]);reviewer=ProtocolProvider('reviewer',[message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True,referee=True,max_agent_calls=5).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(json.loads((self.run/'state.json').read_text())['usage']['stage_elapsed_s']['referee'],before)

    def test_routing_journal_recovers_if_state_write_is_interrupted_after_acceptance(self):
        first={**self.final,'id':'FIRST','delivery_scope':'function'}
        second={**self.final,'id':'SECOND','depends_on':['FIRST']}
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[message('dispatch',plan=[first,second],modules=_verdict('continue')['modules']),
            message('accept',module_ids=['main'])])
        monitor=self.monitor(worker,reviewer)
        original=monitor._write_state
        def crash(*args,**kwargs):
            if monitor.function_tasks.accepted and (monitor.function_tasks.current or {}).get('id')=='SECOND':
                raise SystemExit('simulated process interruption between journal and state')
            return original(*args,**kwargs)
        with patch.object(monitor,'_write_state',side_effect=crash),self.assertRaises(SystemExit):
            monitor.run()
        worker=ProtocolProvider('worker',[message('submit')])
        reviewer=ProtocolProvider('reviewer',[message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),1)
        state=json.loads((self.run/'state.json').read_text())
        self.assertEqual([row['task']['id'] for row in state['function_tasks']['accepted']],['FIRST','SECOND'])

    def test_independent_coverage_can_return_missing_requirements_to_planner(self):
        entries=[{**self.final,'id':str(i),'delivery_scope':'function' if i<3 else 'requirement'} for i in range(1,4)]
        entries=[{**row,'id':'T'+row['id']} for row in entries]
        proposal=message('dispatch',plan=entries,modules=_verdict('continue')['modules'])
        worker=ProtocolProvider('worker',[message('submit') for _ in entries])
        reviewer=ProtocolProvider('reviewer',[proposal,message('revise',requests=['补入非法输入的边界要求']),
            proposal,message('accept'),*[message('accept',module_ids=['main']) for _ in entries]])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertIn('补入非法输入的边界要求',reviewer.calls[2]['prompt'])
        self.assertEqual(len(worker.calls),3)

    def test_forward_dependencies_are_sorted_without_changing_reviewer_contracts(self):
        first={**self.final,'id':'IMPLEMENT','delivery_scope':'function'}
        verify={**self.final,'id':'VERIFY','delivery_scope':'function','depends_on':['IMPLEMENT']}
        final={**self.final,'id':'DELIVER','depends_on':['VERIFY']}
        worker=ProtocolProvider('worker',[message('submit') for _ in range(3)])
        def inspect(context):
            self.assertEqual(context['coverage_proposal']['plan'],[first,verify,final])
        reviewer=ProtocolProvider('reviewer',[
            message('dispatch',plan=[final,verify,first],modules=_verdict('continue')['modules']),
            {**message('accept'),'inspect':inspect},
            *[message('accept',module_ids=['main']) for _ in range(3)]])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual([json.loads(call['prompt'].split('本轮结构化输入：\n')[1])['task']['id'] for call in worker.calls],
                         ['IMPLEMENT','VERIFY','DELIVER'])

    def test_coverage_repair_can_reference_new_saved_draft_assignments(self):
        entries=[{**self.final,'id':'T'+str(i),'delivery_scope':'function' if i<3 else 'requirement'} for i in range(1,4)]
        worker=ProtocolProvider('worker',[message('submit') for _ in entries])
        def inspect(context):
            self.assertEqual(context['plan_draft']['plan'],entries)
            self.assertEqual(context['requests'],['只补第一项边界，保留草案'])
        changed={**entries[0],'boundaries':['新增独立错误输入边界']}
        reviewer=ProtocolProvider('reviewer',[
            message('dispatch',plan=entries,modules=_verdict('continue')['modules']),
            message('revise',requests=['只补第一项边界，保留草案']),
            {**message('dispatch',plan=[changed,{'id':'T2'},{'id':'T3'}],modules=_verdict('continue')['modules']), 'inspect':inspect},
            message('accept'),*[message('accept',module_ids=['main']) for _ in entries]])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),3)
        self.assertEqual(len(reviewer.calls),7)

    def test_rejected_dependency_draft_survives_resume_without_authorizing_execution(self):
        implementation={**self.final,'id':'NEW','delivery_scope':'function','depends_on':['MISSING']}
        final={**self.final,'id':'DELIVER','depends_on':['NEW']}
        worker=ProtocolProvider('worker',[])
        reviewer=ProtocolProvider('reviewer',[
            message('dispatch',plan=[implementation,final],modules=_verdict('continue')['modules'])])
        report=self.monitor(worker,reviewer,max_agent_calls=1).run()
        self.assertEqual(report.status,'budget_exceeded',report.summary)
        self.assertFalse(worker.calls)
        saved=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(saved['plan_draft']['plan'],[implementation,final])
        def inspect(context):
            self.assertEqual(context['plan_draft']['plan'],[implementation,final])
        repaired={**implementation,'depends_on':[]}
        worker=ProtocolProvider('worker',[message('submit'),message('submit')])
        reviewer=ProtocolProvider('reviewer',[
            {**message('dispatch',plan=[repaired,{'id':'DELIVER'}],modules=_verdict('continue')['modules']),'inspect':inspect},
            message('accept'),message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,resume=True,max_agent_calls=6).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),2)

    def test_dependency_cycles_are_still_rejected_without_worker_execution(self):
        first={**self.final,'id':'FIRST','delivery_scope':'function','depends_on':['FINAL']}
        final={**self.final,'depends_on':['FIRST']}
        worker=ProtocolProvider('worker',[])
        reviewer=ProtocolProvider('reviewer',[
            message('dispatch',plan=[first,final],modules=_verdict('continue')['modules']) for _ in range(3)])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'action_required',report.summary)
        self.assertIn('循环依赖',report.summary)
        self.assertFalse(worker.calls)

    def test_new_user_input_cannot_reuse_a_stale_unapproved_draft(self):
        from auto_monitor.protocol_plans import draft, remember
        state={'input_revision':'old'}
        remember(state,{'input_revision':'old','plan':[self.final]})
        self.assertEqual(draft(state)['plan'],[self.final])
        self.assertEqual(draft(state,revision='new'),{})
        state['input_revision']='new'
        self.assertEqual(draft(state),{})

    def test_empty_or_partial_plan_repair_keeps_full_contracts_available(self):
        from auto_monitor.protocol_plans import draft, remember
        first={**self.final,'id':'FIRST','delivery_scope':'function'}
        final={**self.final,'depends_on':['FIRST']}
        proposal={'input_revision':'current','plan':[first,final]}
        state={'input_revision':'current','proposal':proposal,
               'plan_draft':{'input_revision':'current','plan':[]}}
        self.assertEqual(draft(state)['plan'],[first,final])
        remember(state,{'input_revision':'current','plan':[{'id':'FIRST'}]})
        self.assertEqual(draft(state)['plan'],[first,final])
        remember(state,{'input_revision':'current','plan':[]})
        self.assertEqual(draft(state)['plan'],[first,final])
        remember(state,{'input_revision':'current','plan':[{'id':'FIRST'}], 'retired_task_ids':['FINAL']})
        self.assertEqual(draft(state)['plan'],[first])
        self.assertEqual(draft(state,revision='new'),{})

    def test_planner_sees_same_coverage_contract_as_recovery_after_rejection(self):
        from auto_monitor.protocol_pipeline import _context, _input_revision
        monitor=self.monitor(ProtocolProvider('worker',[]),ProtocolProvider('reviewer',[]))
        revision=_input_revision(monitor)
        proposal={'input_revision':revision,'plan':[self.final]}
        state={'input_revision':revision,'proposal':proposal,
               'plan_draft':{'input_revision':revision,'plan':[]}}
        for stage in ('plan','coverage','recover'):
            self.assertEqual(_context(monitor,state,stage)['coverage_proposal'],proposal)
        state['proposal']['input_revision']='stale'
        for stage in ('plan','coverage','recover'):
            self.assertIsNone(_context(monitor,state,stage)['coverage_proposal'])

    def test_non_review_roles_cannot_emit_audit_resolutions_in_native_schema(self):
        for stage in ('plan','coverage','recover','execute'):
            self.assertEqual(pipeline_protocol.schema(stage)['properties']['issue_resolutions']['maxItems'],0)
        self.assertGreater(pipeline_protocol.schema('review')['properties']['issue_resolutions']['maxItems'],0)

    def test_worker_context_includes_declared_test_write_permissions(self):
        from auto_monitor.protocol_pipeline import _context
        from auto_monitor.function_tasks import validate
        monitor = self.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []))
        monitor.function_tasks.current = validate({**self.final, 'test_files': ['tests/test_new.py'],
                                                   'edit_files': ['support.py', 'tests/test_new.py']})
        self.assertEqual(monitor.function_tasks.current['edit_files'], ['support.py'])
        context = _context(monitor, {}, 'execute')
        self.assertEqual(context['writable_files'], ['app.py', 'support.py', 'tests/test_new.py'])
        monitor.function_tasks.current['kind'] = 'verification'
        self.assertEqual(_context(monitor, {}, 'execute')['writable_files'], [])

    def test_worker_scope_gap_requires_referee_before_planner_preserving_candidate(self):
        saved = self.root/'scope-evidence.txt'
        worker=ProtocolProvider('worker',[
            {**message('replan',requests=['将 helper.py 加入当前派单的补充范围'],evidence=['入口调用 helper.py，当前范围缺失']),
             'execute':lambda _:f'Path({str(saved)!r}).write_text("real investigation")'},
            {**message('submit'), 'execute':lambda _:f'Path({str(self.root/"helper.py")!r}).write_text("result = 1\\n")'}])
        revised={**self.final,'edit_files':['helper.py']}
        def inspect(context):
            self.assertEqual(context['stage'],'plan')
            self.assertEqual(context['worker_report']['action'],'replan')
            self.assertEqual(saved.read_text(),'real investigation')
            self.assertEqual(context['task']['id'],self.final['id'])
        reviewer=ProtocolProvider('reviewer',[self.planned(),message('retry_reviewer'),
            message('replan',requests=['保留原需求，核对并重排文件权限']),
            {**self.planned(revised),'inspect':inspect},message('accept',module_ids=['main'])])
        report=self.monitor(worker,reviewer,referee=True).run()
        self.assertEqual(report.status,'done',report.summary)
        self.assertEqual(len(worker.calls),2)
        self.assertEqual(len(reviewer.calls),5)
        self.assertEqual((self.root/'helper.py').read_text(),'result = 1\n')

    def test_worker_scope_gap_without_referee_waits_and_resume_does_not_execute_worker(self):
        worker=ProtocolProvider('worker',[message('replan',requests=['先裁决文件边界'],evidence=['需要额外路径'])])
        reviewer=ProtocolProvider('reviewer',[self.planned()])
        report=self.monitor(worker,reviewer,referee=False).run()
        self.assertEqual(report.status,'action_required')
        self.assertIn('Referee',report.summary)
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(state['resume_phase'],'recover')
        self.assertEqual(state['worker_report']['action'],'replan')
        replay_worker=ProtocolProvider('worker',[])
        replay_reviewer=ProtocolProvider('reviewer',[])
        resumed=self.monitor(replay_worker,replay_reviewer,referee=False,resume=True).run()
        self.assertEqual(resumed.status,'action_required')
        self.assertEqual(len(replay_worker.calls),0)
        self.assertEqual(len(replay_reviewer.calls),0)

    def test_captured_referee_result_is_consumed_even_if_referee_is_now_disabled(self):
        worker=ProtocolProvider('worker',[message('replan',requests=['裁决文件边界'],evidence=['需要额外路径'])])
        reviewer=ProtocolProvider('reviewer',[self.planned()])
        self.monitor(worker,reviewer,referee=False).run()
        state=json.loads((self.run/'protocol-pipeline.json').read_text())
        decision=pipeline_protocol.empty('wait','保存的 Referee 结论',task_id=self.final['id'],
            candidate_id=state['candidate_id'],input_revision=state['input_revision'],wait_condition='等待外部条件')
        output=self.run/'saved-referee.json'
        output.write_text(json.dumps(decision))
        state['captured_turn']={'stage':'recover','round':state['round'],'turn':{
            'text':json.dumps(decision),'session_id':'saved-referee','exit_code':0,'timed_out':False,
            'elapsed_s':0.01,'output_path':str(output),'command':[],'structured':True,'stderr':'','interruption':''}}
        from auto_monitor.storage import write_json
        write_json(self.run/'protocol-pipeline.json',state,durable=True)
        replay_worker=ProtocolProvider('worker',[])
        replay_reviewer=ProtocolProvider('reviewer',[])
        report=self.monitor(replay_worker,replay_reviewer,referee=False,resume=True).run()
        self.assertEqual(report.status,'action_required')
        self.assertIn('保存的 Referee 结论',report.summary)
        saved=json.loads((self.run/'protocol-pipeline.json').read_text())
        self.assertEqual(saved['referee_report'],decision)
        self.assertNotIn('captured_turn',saved)
        self.assertEqual(len(replay_worker.calls),0)
        self.assertEqual(len(replay_reviewer.calls),0)

    def test_implementation_input_is_distinct_from_submitted_candidate_binding(self):
        captured={}
        def worker_input(context):
            captured['input']=context['candidate_id']
            self.assertEqual(context['candidate_binding']['phase'],'implementation_input')
        def review(context):
            binding=context['candidate_binding']
            self.assertEqual(binding['worker_input_id'],captured['input'])
            self.assertEqual(binding['submitted_workspace_id'],context['candidate_id'])
            self.assertNotEqual(binding['submitted_workspace_id'],captured['input'])
            self.assertEqual(self.source.read_text(),'def parse_input(): return 99\n')
        worker=ProtocolProvider('worker',[{**message('submit'),'inspect':worker_input,
            'execute':lambda _:f'Path({str(self.source)!r}).write_text("def parse_input(): return 99\\n")'}])
        reviewer=ProtocolProvider('reviewer',[self.planned(),{**message('accept',module_ids=['main']),'inspect':review}])
        report=self.monitor(worker,reviewer).run()
        self.assertEqual(report.status,'done',report.summary)

    def test_worker_replan_requires_evidence_and_cannot_grant_permissions(self):
        report=pipeline_protocol.empty('replan','缺少范围',requests=['增加入口文件'],evidence=['实际调用路径'])
        pipeline_protocol.parse(json.dumps(report),'execute')
        for changes in ({'requests':[]},{'evidence':[]},{'plan':[self.final]},{'module_ids':['main']}):
            with self.assertRaises(ValueError):
                pipeline_protocol.parse(json.dumps({**report,**changes}),'execute')

    def test_prompt_omits_large_merge_snapshot_without_mutating_checkpoint(self):
        from auto_monitor.protocol_pipeline import _context
        monitor=self.monitor(ProtocolProvider('worker',[]),ProtocolProvider('reviewer',[]))
        snapshot={f'/source/{i}':'fingerprint'*6 for i in range(2000)}
        merge={'commit':'exact-commit','tree':'exact-tree','status':'merged','source_snapshot':snapshot,
               'previous_verification':{'tree':'previous-tree','source_snapshot':snapshot}}
        state={'main_merge':merge}
        view=_context(monitor,state,'plan')['main_merge']
        self.assertNotIn('source_snapshot',view)
        self.assertNotIn('source_snapshot',view['previous_verification'])
        self.assertEqual(view['commit'],'exact-commit')
        self.assertLess(len(json.dumps(view)),300)
        self.assertIs(state['main_merge']['source_snapshot'],snapshot)

    def test_report_schema_only_offers_registered_module_ids(self):
        for stage in ('execute', 'review', 'recover'):
            empty = pipeline_protocol.schema(stage, module_ids=[])['properties']['module_ids']
            self.assertEqual(empty['maxItems'], 0)
            known = pipeline_protocol.schema(stage, module_ids=['main'])['properties']['module_ids']
            self.assertEqual(known['items']['enum'], ['main'])
        self.assertNotIn('enum', pipeline_protocol.schema('plan')['properties']['module_ids']['items'])

    def test_verification_can_acquire_shared_workspace_locks_without_source_writes(self):
        from auto_monitor.isolation import EvidenceIsolation
        from auto_monitor.locking import workspace_lease
        from auto_monitor.providers import PreparedCommand
        root = self.root/'lock-evidence'; root.mkdir()
        temporary_workspace = root/'temporary-project'; temporary_workspace.mkdir()
        code = ('from pathlib import Path\n'
                'from auto_monitor.locking import workspace_lease\n'
                f'with workspace_lease(Path({str(temporary_workspace)!r})): pass\n')
        isolation = EvidenceIsolation(self.root, self.run, root)
        command = isolation.wrap(PreparedCommand([sys.executable, '-c', code]), 'codex')
        # The shared rendezvous must see locks held by a real host process.
        with workspace_lease(temporary_workspace):
            blocked = subprocess.run(command.argv, capture_output=True, text=True,
                                     env={**__import__('os').environ, 'PYTHONPATH':str(Path.cwd())})
            self.assertNotEqual(blocked.returncode, 0)
            self.assertIn('Another supervisor owns', blocked.stderr)
        completed = subprocess.run(command.argv, capture_output=True, text=True,
                                   env={**__import__('os').environ, 'PYTHONPATH':str(Path.cwd())})
        self.assertEqual(completed.returncode, 0, completed.stderr)


if __name__ == '__main__':
    unittest.main()
