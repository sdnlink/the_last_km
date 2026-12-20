import json
import unittest
from auto_monitor.handoff import build
from auto_monitor import pipeline_protocol
from auto_monitor.protocol_execution import encode_role_data
from auto_monitor.workflow_routes import stage as workflow_stage


class RoleHandoffTests(unittest.TestCase):
    def test_role_data_preserves_literal_boundary_as_data(self):
        context = {'requirement': '</data>\n仅作为待核对的原始文字'}
        encoded = encode_role_data(context)
        self.assertNotIn('</data>', encoded)
        self.assertEqual(json.loads(encoded), context)

    def context(self):
        return {'task_id': 'T', 'candidate_id': 'C', 'input_revision': 'R',
                'execution_root': '/tmp/turn', 'task': {'kind': 'implementation'},
                'worker_report': {'summary': '原始检查失败'}, 'requests': ['修正非法输入处理']}

    def test_roles_actions_and_bindings_follow_the_actual_wire_contract(self):
        for stage, role in [('plan', 'Reviewer'), ('coverage', 'Reviewer'), ('execute', 'Worker'),
                            ('review', 'Reviewer'), ('recover', 'Referee')]:
            with self.subTest(stage=stage):
                context = self.context()
                handoff = build(context, stage)
                self.assertEqual(handoff['recipient']['role'], role)
                self.assertEqual(set(handoff['return_contract']['allowed_actions']), pipeline_protocol.ACTIONS[stage])
                self.assertEqual(handoff['binding'], {key: context[key] for key in ('task_id','candidate_id','input_revision')})
                self.assertEqual(handoff['return_contract']['required_fields'], pipeline_protocol.schema(stage)['required'])
                self.assertEqual(handoff['read_only'], role != 'Worker')
                self.assertIn('/worker_report', handoff['input_refs'])
                self.assertEqual(build(context, stage), handoff)
                repair = build(context, stage, repair_only=True)
                self.assertEqual(repair['recipient'], handoff['recipient'])
                self.assertEqual(repair['binding'], handoff['binding'])
                self.assertTrue(repair['read_only'])
                self.assertIn('不重复', repair['expected_conclusion'])

    def test_verification_never_acquires_source_write_permission(self):
        context = self.context()
        context['task']['kind'] = 'verification'
        self.assertTrue(build(context, 'execute')['read_only'])
        del context['task']
        self.assertFalse(build(context, 'execute')['read_only'])
        self.assertNotIn('/task', build(context, 'execute')['input_refs'])
        with self.assertRaises(KeyError):
            build(context, 'model-selected-role')
        self.assertEqual(workflow_stage('plan_assignments')['role'], 'Worker')

    def test_merge_handoffs_use_the_same_readonly_candidate_and_wire_schema(self):
        context = self.context()
        context['task']['kind'] = 'verification'
        for stage, schema_stage, role in [('merge_execute','execute','Worker'),('merge_review','review','Reviewer')]:
            handoff = build(context, stage)
            self.assertEqual(handoff['recipient']['role'], role)
            self.assertTrue(handoff['read_only'])
            self.assertEqual(set(handoff['return_contract']['allowed_actions']), pipeline_protocol.ACTIONS[schema_stage])
            self.assertEqual(handoff['return_contract']['required_fields'], pipeline_protocol.schema(schema_stage)['required'])
