# AM-CONTRACT FLOW-21: 提示与实际角色调度读取同一责任人及动作。 验收 FLOW1。
"""Controller-owned role identity for the Python compatibility pipeline."""
from functools import lru_cache
from importlib.resources import files
import hashlib
import json

from auto_monitor import pipeline_protocol
from auto_monitor.workflow_routes import actions, stage as workflow_stage


@lru_cache(maxsize=1)
def definitions():
    return json.loads(files('auto_monitor').joinpath('role_handoff.json').read_text(encoding='utf-8'))


def build(context, stage, *, repair_only=False):
    rules = definitions()
    definition = rules['stages'][stage]
    entry = workflow_stage(stage)
    schema_stage = entry['report']
    role = entry['role']
    binding = {key: context[key] for key in ('task_id', 'candidate_id', 'input_revision')}
    routes = {action: {**rules['routes'][action], 'next_stages': entry['routes'][role][action]}
              for action in sorted(actions(stage))}
    read_only = (repair_only or role != 'Worker' or stage == 'merge_execute'
                 or (context.get('task') or {}).get('kind') == 'verification')
    identity = [context.get('execution_root'), stage, binding]
    return {
        'version': rules['version'],
        'id': hashlib.sha256(json.dumps(identity, sort_keys=True, ensure_ascii=False).encode()).hexdigest(),
        'recipient': {'role': role, **rules['roles'][role]},
        'stage': stage, 'read_only': read_only, 'repair_only': repair_only,
        'binding': binding,
        'expected_conclusion': ('只修正原报告的协议格式，保持原角色、需求、候选和已执行证据，不重复实施或取证。'
                                if repair_only else definition['expected_conclusion']),
        'input_refs': ['/'+key for key in ('task', 'worker_report', 'reviewer_report', 'requests', 'error',
                         'approved_check_commands', 'saved_evidence', 'main_merge', 'merge_requests',
                         'previous_attempt_log') if context.get(key) is not None],
        'return_contract': {'format': 'one_json_report', 'schema_ref': 'attached_report_schema',
                            'required_fields': pipeline_protocol.schema(schema_stage)['required'],
                            'allowed_actions': list(routes), 'routes': routes},
        'invariants': rules['invariants'],
    }
