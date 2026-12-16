"""Role capabilities are enforced by both the schema and the receiver."""
import json
import unittest

from auto_monitor import pipeline_protocol
from tests.support import task, _verdict


class PipelineProtocolContractTests(unittest.TestCase):
    samples = {
        'plan': [task('T', 'app.py')],
        'modules': _verdict('continue')['modules'],
        'retired_task_ids': ['OLD'],
        'module_ids': ['main'],
        'execution_results': [{'check_id': 'test', 'command': 'run test', 'status': 'passed',
            'exit_code': 0, 'stdout': '', 'stderr': '', 'artifacts': []}],
        'issue_resolutions': [{'id': 'AUD-1', 'summary': '已核对修复', 'evidence': ['app.py:1']}],
    }

    def report(self, action, **changes):
        return pipeline_protocol.empty(action, '当前角色结论', requests=['具体操作'],
                                       evidence=['实际观察'], wait_condition='等待明确条件', **changes)

    def test_each_stage_and_action_rejects_foreign_capabilities(self):
        for stage, actions in pipeline_protocol.ACTIONS.items():
            for action in actions:
                for field, sample in self.samples.items():
                    allowed = {
                        'plan': stage in ('plan', 'review') and action == 'dispatch',
                        'modules': stage in ('plan', 'review') and action == 'dispatch',
                        'retired_task_ids': stage in ('plan', 'review') and action == 'dispatch',
                        'module_ids': stage in ('plan', 'coverage', 'review'),
                        'execution_results': stage in ('execute', 'review'),
                        'issue_resolutions': stage == 'review',
                    }[field]
                    with self.subTest(stage=stage, action=action, field=field):
                        raw = json.dumps(self.report(action, **{field: sample}))
                        if allowed:
                            self.assertEqual(pipeline_protocol.parse(raw, stage)[field], sample)
                        else:
                            with self.assertRaisesRegex(ValueError, field):
                                pipeline_protocol.parse(raw, stage)

    def test_schema_denies_fields_outside_the_role(self):
        forbidden = {
            'execute': ['plan', 'modules', 'retired_task_ids', 'module_ids', 'issue_resolutions'],
            'recover': list(self.samples),
            'coverage': ['plan', 'modules', 'retired_task_ids', 'execution_results', 'issue_resolutions'],
            'plan': ['execution_results', 'issue_resolutions'],
        }
        for stage, fields in forbidden.items():
            for field in fields:
                with self.subTest(stage=stage, field=field):
                    self.assertEqual(pipeline_protocol.schema(stage)['properties'][field]['maxItems'], 0)

    def test_known_references_and_duplicate_modules_are_checked_on_receive(self):
        accepted = self.report('accept', module_ids=['main'], issue_resolutions=self.samples['issue_resolutions'])
        self.assertEqual(pipeline_protocol.parse(json.dumps(accepted), 'review',
            module_ids=['main'], issue_ids=['AUD-1']), {**accepted, 'progress': None})
        for changes, modules, issues, error in [
            ({'module_ids': ['UNKNOWN']}, ['main'], ['AUD-1'], 'module_ids'),
            ({'module_ids': ['main', 'main']}, ['main'], ['AUD-1'], 'module_ids'),
            ({}, [], ['AUD-1'], 'module_ids'),
            ({}, ['main'], [], 'issue_resolutions'),
        ]:
            with self.subTest(changes=changes, modules=modules, issues=issues):
                with self.assertRaisesRegex(ValueError, error):
                    pipeline_protocol.parse(json.dumps({**accepted, **changes}), 'review',
                                            module_ids=modules, issue_ids=issues)

    def test_schema_binds_audit_ids_without_changing_required_properties(self):
        empty = pipeline_protocol.schema('review', issue_ids=[])['properties']['issue_resolutions']
        self.assertEqual(empty['maxItems'], 0)
        known = pipeline_protocol.schema('review', issue_ids=['AUD-2', 'AUD-1'])['properties']['issue_resolutions']
        self.assertEqual(known['items']['properties']['id']['enum'], ['AUD-1', 'AUD-2'])
        self.assertEqual(set(known['items']['properties']), set(known['items']['required']))
