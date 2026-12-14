"""Controller-owned role identity for the Python compatibility pipeline."""
from functools import lru_cache
from importlib.resources import files
import hashlib
import json

from auto_monitor import pipeline_protocol


@lru_cache(maxsize=1)
def definitions():
    return json.loads(files('auto_monitor').joinpath('role_handoff.json').read_text(encoding='utf-8'))


def build(context, stage, *, repair_only=False):
    rules = definitions()
    definition = rules['stages'][stage]
    schema_stage = {'merge_execute': 'execute', 'merge_review': 'review'}.get(stage, stage)
    role = definition['role']
    binding = {key: context[key] for key in ('task_id', 'candidate_id', 'input_revision')}
    routes = {action: rules['routes'][action] for action in sorted(pipeline_protocol.ACTIONS[schema_stage])}
    read_only = repair_only or role != 'Worker' or (context.get('task') or {}).get('kind') == 'verification'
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
