"""Regression coverage for per-check evidence reuse decisions."""
import tempfile
import unittest
from pathlib import Path

from auto_monitor import candidate_checks, pipeline_protocol, protocol_pipeline
from auto_monitor.redaction import redact


class CandidateCheckReuseTests(unittest.TestCase):
    def test_native_role_schemas_require_all_object_properties(self):
        def check(node):
            if isinstance(node, dict):
                if 'properties' in node:
                    self.assertEqual(set(node['required']), set(node['properties']))
                    self.assertIs(node['additionalProperties'], False)
                for child in node.values():
                    check(child)
            elif isinstance(node, list):
                for child in node:
                    check(child)
        for stage in pipeline_protocol.ACTIONS:
            with self.subTest(stage=stage):
                check(pipeline_protocol.schema(stage))

    def test_null_fingerprints_preserve_raw_result_without_enabling_reuse(self):
        import json
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)/'actual.log'
            output.write_text('actual passing output')
            result = {'check_id': 'api', 'command': 'run api', 'status': 'passed', 'exit_code': 0,
                      'stdout': str(output), 'stderr': '', 'artifacts': [], 'fingerprints': None}
            message = pipeline_protocol.empty('submit', 'done', execution_results=[result])
            parsed = pipeline_protocol.parse(json.dumps(message), 'execute')
            receipt = protocol_pipeline._execution_receipts(parsed, 'candidate', 1)[0]
            self.assertEqual(receipt['raw_result_digest'], candidate_checks.digest(result))
            self.assertEqual(receipt['fingerprints'], {})
            self.assertEqual(protocol_pipeline._select_execution_receipts([receipt], {'api': {}}), [])

    def make_receipt(self, root, context, outcomes):
        checks = []
        for index, (command, status) in enumerate(outcomes.items(), 1):
            name = f'001-check-{index}.log'
            (root / name).write_bytes(f'{command}: {status}'.encode())
            checks.append({'command': redact(command), 'status': status,
                           'exit_code': 0 if status == 'passed' else 1, 'log': name})
        receipt = {'version': 1, 'context': context, 'checks': checks,
                   'passed': all(row['status'] == 'passed' for row in checks),
                   'source_changed': False, 'complete': len(checks) == len(context['commands']),
                   'logs': candidate_checks.log_hashes(root, checks),
                   'passed_commands': {command: row['log'] for command, row in zip(context['commands'], checks)
                                       if row['status'] == 'passed'}}
        receipt['digest'] = candidate_checks.digest(receipt)
        return receipt

    def test_candidate_tree_change_reuses_only_checks_with_unchanged_fingerprints(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            commands = ['python -m unittest test_api', 'python -m unittest test_ui']
            old = {'tree': 'a' * 40, 'round': 4, 'commands': commands,
                   'check_fingerprints': {commands[0]: 'api-inputs-v1', commands[1]: 'ui-inputs-v1'}}
            new = {'tree': 'b' * 40, 'round': 5, 'commands': commands,
                   'check_fingerprints': {commands[0]: 'api-inputs-v1', commands[1]: 'ui-inputs-v2'}}
            receipt = self.make_receipt(root, old, {command: 'passed' for command in commands})
            reused = candidate_checks.retained_results(receipt, root, new)
            self.assertEqual(set(reused), {commands[0]})
            self.assertEqual(reused[commands[0]]['status'], 'passed')

    def test_failed_or_corrupt_receipt_never_produces_reusable_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            command = 'python -m unittest test_api'
            context = {'tree': 'a' * 40, 'round': 1, 'commands': [command],
                       'check_fingerprints': {command: 'inputs-v1'}}
            receipt = self.make_receipt(root, context, {command: 'check_failed'})
            candidate = dict(context, tree='b' * 40, round=2)
            self.assertEqual(candidate_checks.retained_results(receipt, root, candidate), {})
            passing = self.make_receipt(root, context, {command: 'passed'})
            (root / passing['checks'][0]['log']).write_text('tampered')
            self.assertEqual(candidate_checks.retained_results(passing, root, candidate), {})

    def test_toolchain_environment_or_dependency_fingerprint_change_invalidates_check(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            command = 'python -m unittest test_api'
            old = {'tree': 'a' * 40, 'commands': [command],
                   'check_fingerprints': {command: candidate_checks.digest({'files': {'src.py': '1'},
                       'python': '3.12', 'env': 'linux', 'dependencies': 'lock-a'})}}
            new = {'tree': 'b' * 40, 'commands': [command],
                   'check_fingerprints': {command: candidate_checks.digest({'files': {'src.py': '1'},
                       'python': '3.12', 'env': 'linux', 'dependencies': 'lock-b'})}}
            receipt = self.make_receipt(root, old, {command: 'passed'})
            self.assertEqual(candidate_checks.retained_results(receipt, root, new), {})

    def test_protocol_execution_results_preserve_and_bind_per_check_fingerprints(self):
        result = {'check_id': 'api', 'command': 'run api', 'status': 'passed', 'exit_code': 0,
                  'stdout': 'stdout.log', 'stderr': 'stderr.log', 'artifacts': [],
                  'fingerprints': {'source': 's', 'configuration': 'c', 'toolchain': 't',
                                   'environment': 'e', 'dependencies': 'd'}}
        message = pipeline_protocol.empty('submit', 'done', task_id='T2', candidate_id='candidate',
                                          input_revision='revision', execution_results=[result])
        self.assertEqual(pipeline_protocol.parse(
            __import__('json').dumps(message), 'execute', task_id='T2', candidate_id='candidate',
            input_revision='revision')['execution_results'][0]['fingerprints'], result['fingerprints'])
        receipt = protocol_pipeline._execution_receipts(message, 'candidate', 7)[0]
        self.assertEqual(receipt['candidate_id'], 'candidate')
        self.assertEqual(receipt['fingerprints'], result['fingerprints'])
        self.assertEqual(receipt['input_fingerprint'], candidate_checks.digest(result['fingerprints']))
        self.assertEqual(receipt['raw_result_digest'], candidate_checks.digest(result))

    def test_protocol_selection_reuses_only_matching_successful_receipts(self):
        fingerprints = {'source': 's', 'configuration': 'c', 'toolchain': 't',
                        'environment': 'e', 'dependencies': 'd'}
        with tempfile.TemporaryDirectory() as tmp:
            api_log = Path(tmp) / 'api.log'
            api_log.write_text('real api output')
            api_hashes = {str(api_log.resolve()): __import__('hashlib').sha256(api_log.read_bytes()).hexdigest()}
            receipts = [
                {'check_id': 'api', 'command': 'run api', 'status': 'passed', 'exit_code': 0,
                 'stdout': str(api_log), 'stderr': '', 'artifacts': [str(api_log)], 'fingerprints': fingerprints,
                 'candidate_id': 'old-candidate', 'artifact_hashes': api_hashes},
                {'check_id': 'ui', 'command': 'run ui', 'status': 'passed', 'exit_code': 0,
                 'stdout': '', 'stderr': '', 'artifacts': [], 'fingerprints': dict(fingerprints, source='old'),
                 'candidate_id': 'old-candidate', 'artifact_hashes': api_hashes},
                {'check_id': 'failed', 'command': 'run failed', 'status': 'failed', 'exit_code': 1,
                 'stdout': '', 'stderr': '', 'artifacts': [], 'fingerprints': fingerprints},
            ]
            for row in receipts:
                row['receipt_digest'] = candidate_checks.digest(row)
            selected = protocol_pipeline._select_execution_receipts(
                receipts, {'api': fingerprints, 'ui': fingerprints, 'failed': fingerprints})
            self.assertEqual([row['check_id'] for row in selected], ['api'])
            self.assertEqual(selected[0]['candidate_id'], 'old-candidate')
            import copy
            from unittest.mock import patch
            shared=copy.deepcopy(receipts[0]);shared['check_id']='shared-artifact-check'
            shared['receipt_digest']=candidate_checks.digest({k:v for k,v in shared.items() if k!='receipt_digest'})
            opened=[];original_open=Path.open
            def observe_open(path,*args,**kwargs):
                opened.append(path)
                return original_open(path,*args,**kwargs)
            with patch.object(Path,'open',observe_open):
                reused=protocol_pipeline._select_execution_receipts([receipts[0],shared],
                    {'api':fingerprints,'shared-artifact-check':fingerprints})
            self.assertEqual(len(reused),2)
            self.assertEqual(opened,[api_log])
            failed=copy.deepcopy(receipts[0]);failed.update(status='failed',exit_code=1)
            failed['receipt_digest']=candidate_checks.digest({k:v for k,v in failed.items() if k!='receipt_digest'})
            self.assertEqual(protocol_pipeline._select_execution_receipts([receipts[0],failed],{'api':fingerprints}),[])
            failed['command']='run api with changed arguments'
            failed['receipt_digest']=candidate_checks.digest({k:v for k,v in failed.items() if k!='receipt_digest'})
            self.assertEqual(protocol_pipeline._select_execution_receipts([receipts[0],failed],{'api':fingerprints}),[])
            expired=copy.deepcopy(receipts[0]);expired['expires_at']=0
            expired['receipt_digest']=candidate_checks.digest({k:v for k,v in expired.items() if k!='receipt_digest'})
            self.assertEqual(protocol_pipeline._select_execution_receipts([expired],{'api':fingerprints}),[])
            for invalid in (None, 'yesterday', float('nan'), 10**1000):
                expired['expires_at']=invalid
                expired['receipt_digest']=candidate_checks.digest({k:v for k,v in expired.items() if k!='receipt_digest'})
                self.assertEqual(protocol_pipeline._select_execution_receipts([expired],{'api':fingerprints}),[])
            literal=copy.deepcopy(receipts[0]);literal['stdout']='long diagnostic output ' * 10000
            literal['receipt_digest']=candidate_checks.digest({k:v for k,v in literal.items() if k!='receipt_digest'})
            self.assertEqual(len(protocol_pipeline._select_execution_receipts([literal],{'api':fingerprints})),1)
            invalid_path=copy.deepcopy(receipts[0]);invalid_path['artifacts']=['/tmp/'+'x'*5000]
            invalid_path['receipt_digest']=candidate_checks.digest({k:v for k,v in invalid_path.items() if k!='receipt_digest'})
            self.assertEqual(protocol_pipeline._select_execution_receipts([invalid_path],{'api':fingerprints}),[])
            api_log.write_text('tampered')
            self.assertEqual(protocol_pipeline._select_execution_receipts(
                receipts, {'api': fingerprints}), [])

    def test_protocol_rejects_incomplete_fingerprint_metadata(self):
        message = pipeline_protocol.empty('submit', 'done', task_id='T2', candidate_id='candidate',
                                          input_revision='revision', execution_results=[{
            'check_id': 'api', 'command': 'run api', 'status': 'passed', 'exit_code': 0,
            'stdout': 'stdout.log', 'stderr': 'stderr.log', 'artifacts': [],
            'fingerprints': {'source': 's'}}])
        with self.assertRaises(ValueError):
            pipeline_protocol.parse(__import__('json').dumps(message), 'execute', task_id='T2',
                                    candidate_id='candidate', input_revision='revision')


class ProtocolReceiptContextTests(unittest.TestCase):
    def test_cargo_home_configuration_change_invalidates_saved_receipt(self):
        import os
        from unittest.mock import patch
        from tests.test_protocol_pipeline import ProtocolPipelineTests, ProtocolProvider
        fixture = ProtocolPipelineTests()
        fixture.setUp()
        try:
            monitor = fixture.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []))
            (fixture.root/'Cargo.toml').write_text('[workspace]\n')
            fixture.run.mkdir(parents=True, exist_ok=True)
            output = fixture.run/'check.log'
            output.write_text('actual passing output')
            fingerprints = dict.fromkeys(('source', 'configuration', 'toolchain', 'environment', 'dependencies'), 'v1')
            result = {'check_id': 'api', 'command': 'run api', 'status': 'passed', 'exit_code': 0,
                      'stdout': str(output), 'stderr': '', 'artifacts': [], 'fingerprints': fingerprints}
            with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, {'CARGO_HOME': home}):
                receipt = protocol_pipeline._execution_receipts({'execution_results': [result]}, 'candidate', 1)[0]
                receipt['observed_inputs'] = protocol_pipeline.execution_observation(monitor, 'api')
                receipt['receipt_digest'] = candidate_checks.digest({k: v for k, v in receipt.items() if k != 'receipt_digest'})
                state = {'execution_receipts': [receipt], 'check_fingerprints': {'api': fingerprints}}
                self.assertEqual(len(protocol_pipeline._context(monitor, state, 'execute')['reusable_execution_results']), 1)
                config = Path(home)/'config.toml'
                config.write_text('[build]\nrustflags=["--cfg", "changed"]\n')
                self.assertEqual(protocol_pipeline._context(monitor, state, 'execute')['reusable_execution_results'], [])
                config.unlink()
                self.assertEqual(len(protocol_pipeline._context(monitor, state, 'execute')['reusable_execution_results']), 1)
        finally:
            fixture.doCleanups()

    def test_no_receipts_do_not_trigger_a_full_workspace_snapshot(self):
        from unittest.mock import patch
        from tests.test_protocol_pipeline import ProtocolPipelineTests, ProtocolProvider
        fixture=ProtocolPipelineTests()
        fixture.setUp()
        try:
            monitor=fixture.monitor(ProtocolProvider('worker',[]),ProtocolProvider('reviewer',[]))
            with patch('auto_monitor.protocol_pipeline.file_snapshot',side_effect=AssertionError('unnecessary source scan')):
                context=protocol_pipeline._context(monitor,{},'plan')
            self.assertEqual(context['reusable_execution_results'],[])
        finally:
            fixture.doCleanups()
    def test_real_protocol_round_forwards_registered_receipt_to_next_worker(self):
        from tests.test_protocol_pipeline import ProtocolProvider, ProtocolPipelineTests, message
        from auto_monitor.protocol_pipeline import _context
        fixture = ProtocolPipelineTests()
        fixture.setUp()
        try:
            fingerprints = {'source': 'src-v1', 'configuration': 'cfg-v1', 'toolchain': 'py-v1',
                           'environment': 'linux-v1', 'dependencies': 'deps-v1'}
            check = {'check_id': 'api', 'command': 'run api', 'status': 'passed', 'exit_code': 0,
                     'stdout': 'api.stdout', 'stderr': '', 'artifacts': [],
                     'fingerprints': fingerprints}
            def bind_output(context):
                output = Path(context['execution_root']) / 'api.stdout'
                check['stdout'] = str(output)
                worker.scripts[0]['verdict']['execution_results'] = [check]
            worker = ProtocolProvider('worker', [
                {**message('submit'), 'inspect': bind_output,
                 'execute': lambda context: f'Path({str(Path(context["execution_root"]) / "api.stdout")!r}).write_text("actual api output")'},
                {**message('submit'), 'inspect': lambda context: self.assertEqual(
                    [row['check_id'] for row in context['reusable_execution_results']], ['api'])}])
            reviewer = ProtocolProvider('reviewer', [fixture.planned(), message('revise', requests=['补充说明']),
                                                       message('accept', module_ids=['main'])])
            report = fixture.monitor(worker, reviewer).run()
            self.assertEqual(report.status, 'done', report.summary)
            self.assertEqual(len(worker.calls), 2)
            routing = __import__('json').loads((fixture.run/'protocol-pipeline.json').read_text())['routing']
            self.assertEqual(routing['execution_receipts'][0]['fingerprints'], fingerprints)
            self.assertEqual(routing['check_fingerprints']['api'], fingerprints)
        finally:
            fixture.doCleanups()

    def test_checkpoint_resume_restores_receipt_for_production_context_selection(self):
        from tests.test_protocol_pipeline import ProtocolPipelineTests, ProtocolProvider, message
        from auto_monitor.protocol_pipeline import _context
        fixture = ProtocolPipelineTests()
        fixture.setUp()
        try:
            fingerprints = {'source': 's', 'configuration': 'c', 'toolchain': 't',
                            'environment': 'e', 'dependencies': 'd'}
            check = {'check_id': 'api', 'command': 'run api', 'status': 'passed', 'exit_code': 0,
                     'stdout': '', 'stderr': '', 'artifacts': [], 'fingerprints': fingerprints}
            def bind(context):
                output = Path(context['execution_root']) / 'saved.log'
                check.update(stdout=str(output), artifacts=[str(output)])
                worker.scripts[0]['verdict']['execution_results'] = [check]
            worker = ProtocolProvider('worker', [{**message('submit'), 'inspect': bind,
                'execute': lambda context: f'Path({str(Path(context["execution_root"]) / "saved.log")!r}).write_text("saved evidence")'}])
            unavailable = {**message('accept'), 'exit_code': 1,
                           'stderr': 'HTTP status 503 Service Unavailable'}
            reviewer = ProtocolProvider('reviewer', [fixture.planned(), unavailable.copy(),
                                                       unavailable.copy(), unavailable.copy()])
            report = fixture.monitor(worker, reviewer).run()
            self.assertEqual(report.status, 'action_required', report.summary)
            resumed = fixture.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []),
                                      resume=True)
            self.assertIsNotNone(resumed._load_resume())
            saved = __import__('json').loads((fixture.run / 'protocol-pipeline.json').read_text())
            restored = saved['routing']
            selection = _context(resumed, restored, 'execute')['reusable_execution_results']
            self.assertEqual([item['check_id'] for item in selection], ['api'])
            self.assertTrue(selection[0]['artifact_hashes'])
            self.assertEqual(selection[0]['candidate_id'], saved['routing']['execution_receipts'][0]['candidate_id'])
            self.assertEqual(selection[0]['fingerprints'], fingerprints)

            import copy
            artifact = Path(selection[0]['artifacts'][0])
            original_bytes = artifact.read_bytes()
            for case in ('missing-log', 'failed-result', 'environment-changed', 'input-changed'):
                with self.subTest(case=case):
                    artifact.write_bytes(original_bytes)
                    routing = copy.deepcopy(saved['routing'])
                    receipt = routing['execution_receipts'][0]
                    if case == 'missing-log':
                        artifact.unlink()
                    elif case == 'failed-result':
                        receipt['status'], receipt['exit_code'] = 'failed', 1
                    elif case == 'environment-changed':
                        routing['check_fingerprints']['api'] = dict(
                            fingerprints, environment='different-environment')
                    elif case == 'input-changed':
                        routing['check_fingerprints']['api'] = dict(
                            fingerprints, dependencies='different-dependencies')
                    receipt['receipt_digest'] = candidate_checks.digest(
                        {key: value for key, value in receipt.items() if key != 'receipt_digest'})
                    # Save through the production protocol/checkpoint writer, then
                    # instantiate a fresh Supervisor and restore from both journals.
                    protocol_pipeline._persist(resumed, routing, report.records, status='action_required')
                    restarted = fixture.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []),
                                                resume=True)
                    self.assertIsNotNone(restarted._load_resume())
                    resumed_state = __import__('json').loads(
                        (fixture.run / 'protocol-pipeline.json').read_text())['routing']
                    self.assertEqual(
                        _context(restarted, resumed_state, 'execute')['reusable_execution_results'], [])

            artifact.write_bytes(original_bytes)
            routing = copy.deepcopy(saved['routing'])
            receipt = routing['execution_receipts'][0]
            receipt['stderr'] = str(artifact.parent / 'missing.stderr')
            receipt['receipt_digest'] = candidate_checks.digest(
                {key: value for key, value in receipt.items() if key != 'receipt_digest'})
            self.assertEqual(protocol_pipeline._select_execution_receipts(
                routing['execution_receipts'], {'api': fingerprints}), [])
            artifact.write_text('tampered')
            self.assertEqual(_context(resumed, restored, 'execute')['reusable_execution_results'], [])
        finally:
            fixture.doCleanups()

    def test_protocol_context_reuses_one_receipt_across_distinct_candidate_trees(self):
        """Exercise receipt intake followed by the production next-Worker context."""
        from tests.test_protocol_pipeline import ProtocolPipelineTests, ProtocolProvider, message
        from auto_monitor.protocol_pipeline import _context
        from auto_monitor.workspace import workspace_fingerprint
        fixture = ProtocolPipelineTests()
        fixture.setUp()
        try:
            monitor = fixture.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []))
            monitor.function_tasks.current = dict(fixture.final)
            monitor.config.quality_policy['execution_inputs'] = {'api':['api.py'], 'ui':['ui.py']}
            (fixture.root/'api.py').write_text('api v1')
            (fixture.root/'ui.py').write_text('ui v1')
            root = fixture.run
            root.mkdir(parents=True, exist_ok=True)
            api_command, ui_command = 'run api', 'run ui'
            common = {'source': 'src-v1', 'configuration': 'cfg-v1', 'toolchain': 'py-v1',
                      'environment': 'linux-v1', 'dependencies': 'deps-v1'}
            changed = dict(common, source='src-v2')
            api_log, ui_log = root/'api.log', root/'ui.log'
            api_log.write_text('actual API check output')
            ui_log.write_text('actual UI check output')
            first_tree = workspace_fingerprint(fixture.root, ignore_dir=root)
            results = [
                {'check_id': 'api', 'command': api_command, 'status': 'passed', 'exit_code': 0,
                 'stdout': str(api_log), 'stderr': '', 'artifacts': [str(api_log)], 'fingerprints': common},
                {'check_id': 'ui', 'command': ui_command, 'status': 'passed', 'exit_code': 0,
                 'stdout': str(ui_log), 'stderr': '', 'artifacts': [str(ui_log)], 'fingerprints': common},
            ]
            report = pipeline_protocol.empty('submit', 'checks captured', task_id='FINAL',
                candidate_id=first_tree, input_revision='revision', execution_results=results)
            receipts = protocol_pipeline._execution_receipts(report, first_tree, 1)
            for receipt in receipts:
                receipt['observed_inputs'] = protocol_pipeline.execution_observation(monitor, receipt['check_id'])
                receipt['receipt_digest'] = candidate_checks.digest({k:v for k,v in receipt.items() if k != 'receipt_digest'})
            state = {'candidate_id': first_tree, 'execution_receipts': receipts,
                     'check_fingerprints': {'api': common, 'ui': common}}
            (fixture.root/'ui.py').write_text('ui changed; API inputs stay identical')
            second_tree = workspace_fingerprint(fixture.root, ignore_dir=root)
            self.assertNotEqual(first_tree, second_tree)
            state['candidate_id'] = second_tree
            state['check_fingerprints'] = {'api': common, 'ui': changed}
            context = _context(monitor, state, 'execute')
            reused = context['reusable_execution_results']
            self.assertEqual([row['check_id'] for row in reused], ['api'])
            self.assertEqual(reused[0]['candidate_id'], first_tree)
            self.assertEqual(reused[0]['fingerprints'], common)
            self.assertEqual(reused[0]['artifact_hashes'][str(api_log.resolve())],
                             __import__('hashlib').sha256(api_log.read_bytes()).hexdigest())
            self.assertNotIn('ui', [row['check_id'] for row in reused])
        finally:
            fixture.doCleanups()

    def test_worker_context_selects_matching_receipt(self):
        from tests.test_protocol_pipeline import ProtocolPipelineTests, ProtocolProvider
        from auto_monitor.protocol_pipeline import _context
        fixture = ProtocolPipelineTests()
        fixture.setUp()
        try:
            monitor = fixture.monitor(ProtocolProvider('worker', []), ProtocolProvider('reviewer', []))
            fingerprints = {'source': 's', 'configuration': 'c', 'toolchain': 't',
                            'environment': 'e', 'dependencies': 'd'}
            fixture.run.mkdir(parents=True, exist_ok=True)
            output = fixture.run / 'api.stdout'
            output.write_text('actual output')
            import hashlib
            receipt = {'candidate_id': 'prior', 'check_id': 'api',
                'command': 'run api', 'status': 'passed', 'exit_code': 0,
                'stdout': str(output), 'stderr': '', 'artifacts': [],
                'artifact_hashes': {str(output.resolve()): hashlib.sha256(output.read_bytes()).hexdigest()},
                'fingerprints': fingerprints}
            receipt['observed_inputs'] = protocol_pipeline.execution_observation(monitor)
            receipt['receipt_digest'] = candidate_checks.digest(receipt)
            state = {'execution_receipts': [receipt], 'check_fingerprints': {'api': fingerprints}}
            context = _context(monitor, state, 'execute')
            self.assertEqual(context['reusable_execution_results'][0]['candidate_id'], 'prior')
            fixture.source.write_text('def parse_input(): return 99\n')
            self.assertEqual(_context(monitor, state, 'execute')['reusable_execution_results'], [])
            state['check_fingerprints']['api'] = dict(fingerprints, dependencies='changed')
            self.assertEqual(_context(monitor, state, 'execute')['reusable_execution_results'], [])
        finally:
            fixture.doCleanups()


if __name__ == '__main__':
    unittest.main()
