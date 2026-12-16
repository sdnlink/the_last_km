"""Typed role messages. Validation here concerns the wire contract, not acceptance."""
from copy import deepcopy
import json
import re

from auto_monitor import function_tasks


MODULES_SCHEMA = {'type': 'array',
 'items': {'type': 'object',
           'additionalProperties': False,
           'properties': {'id': {'type': 'string'},
                          'title': {'type': 'string'},
                          'acceptance': {'type': 'array', 'items': {'type': 'string'}},
                          'depends_on': {'type': 'array', 'items': {'type': 'string'}},
                          'files': {'type': 'array', 'items': {'type': 'string'}}},
           'required': ['id', 'title', 'acceptance', 'depends_on', 'files']}}

ISSUE_RESOLUTIONS_SCHEMA = {'type': 'array',
 'maxItems': 128,
 'items': {'type': 'object',
           'additionalProperties': False,
           'properties': {'id': {'type': 'string',
                                 'pattern': '^AUD-[1-9][0-9]{0,11}$',
                                 'minLength': 5},
                          'summary': {'type': 'string', 'minLength': 1},
                          'evidence': {'type': 'array',
                                       'minItems': 1,
                                       'maxItems': 4,
                                       'items': {'type': 'string', 'minLength': 1}}},
           'required': ['id', 'summary', 'evidence']}}

VERSION = 1
ACTIONS = {
    'plan': {'dispatch', 'wait'},
    'execute': {'submit', 'replan', 'wait'},
    'review': {'accept', 'revise', 'dispatch', 'wait'},
    'coverage': {'accept', 'revise'},
    'recover': {'retry_worker', 'retry_reviewer', 'replan', 'wait'},
}
_STRINGS = ('summary', 'task_id', 'candidate_id', 'wait_condition', 'input_revision')
_LISTS = ('requests', 'evidence', 'blockers', 'module_ids', 'retired_task_ids')
_EXECUTION_FIELDS = {'check_id', 'command', 'status', 'exit_code', 'stdout', 'stderr', 'artifacts'}
_FINGERPRINT_FIELDS = {'source', 'configuration', 'toolchain', 'environment', 'dependencies'}
_FIELD_STAGES = {
    'plan': {'plan', 'review'}, 'modules': {'plan', 'review'},
    'retired_task_ids': {'plan', 'review'}, 'module_ids': {'plan', 'coverage', 'review'},
    'execution_results': {'execute', 'review'}, 'issue_resolutions': {'review'},
}
_DISPATCH_FIELDS = {'plan', 'modules', 'retired_task_ids'}


def schema(stage, *, bindings=None, reference_ids=None, module_ids=None, issue_ids=None):
    assignment = function_tasks.assignment_schema()
    variants = deepcopy(assignment['anyOf'][1:])
    for variant in variants:
        variant['properties']['test_files']['description'] = (
            'Approved test files owned and writable by this implementation assignment, including new files. '
            'Verification assignments remain read-only. Do not duplicate these paths in edit_files: normalization removes them there.')
        variant['properties']['check_ids']['description'] = (
            'IDs of configured checks or the specific dynamic observations defined in verification. '
            'Worker executes them; dynamic browser, benchmark or environment observations need no manual executor registration.')
    if reference_ids is None or reference_ids:
        reference = deepcopy(function_tasks.IDENTIFIER_SCHEMA)
        if reference_ids is not None:
            reference['enum'] = sorted(set(reference_ids))
        variants.append({'type': 'object', 'additionalProperties': False,
                         'properties': {'id': reference}, 'required': ['id']})
    execution = {'type': 'object', 'additionalProperties': False, 'properties': {
        **{key: {'type': 'string'} for key in ('check_id', 'command', 'stdout', 'stderr')},
        'status': {'type': 'string', 'enum': ['passed', 'failed', 'blocked']},
        'exit_code': {'type': ['integer', 'null']},
        'artifacts': {'type': 'array', 'items': {'type': 'string'}},
        'fingerprints': {'type': ['object', 'null'], 'additionalProperties': False,
                         'properties': {key: {'type': 'string', 'minLength': 1, 'maxLength': 256}
                                        for key in sorted(_FINGERPRINT_FIELDS)},
                         'required': sorted(_FINGERPRINT_FIELDS)}},
        # Native structured output requires every property to be required.
        # Null preserves the meaning of absent, non-reusable legacy metadata.
        'required': sorted(_EXECUTION_FIELDS | {'fingerprints'})}
    properties = {
        'version': {'type': 'integer', 'enum': [VERSION]},
        'action': {'type': 'string', 'enum': sorted(ACTIONS[stage])},
        **{key: {'type': 'string'} for key in _STRINGS},
        **{key: {'type': 'array', 'items': {'type': 'string'}, 'maxItems': 200} for key in _LISTS},
        'plan': {'type': 'array', 'maxItems': 200, 'items': {'anyOf': variants}},
        'modules': deepcopy(MODULES_SCHEMA),
        'execution_results': {'type': 'array', 'maxItems': 200, 'items': execution},
        'issue_resolutions': deepcopy(ISSUE_RESOLUTIONS_SCHEMA),
    }
    for key, value in (bindings or {}).items():
        if key not in {'task_id', 'candidate_id', 'input_revision'} or not isinstance(value, str):
            raise ValueError('Invalid protocol binding')
        properties[key]['enum'] = [value]
    properties['summary']['minLength'] = 1
    if stage == 'review':
        properties['progress'] = {'anyOf':[{'type':'null'}, {'type':'object','additionalProperties':False,
            'properties':{'issue_key':{'type':'string','minLength':1,'maxLength':128},
                'kind':{'type':'string','enum':['code','evidence','none']},
                'evidence':{'type':'array','maxItems':8,'items':{'type':'string','minLength':1,'maxLength':2000}}},
            'required':['issue_key','kind','evidence']}]}
    if module_ids is not None:
        ids = sorted(set(module_ids))
        if ids:
            properties['module_ids']['items']['enum'] = ids
        else:
            properties['module_ids']['maxItems'] = 0
    if issue_ids is not None:
        ids = sorted(set(issue_ids))
        if ids:
            properties['issue_resolutions']['items']['properties']['id']['enum'] = ids
        else:
            properties['issue_resolutions']['maxItems'] = 0
    for field, stages in _FIELD_STAGES.items():
        if stage not in stages:
            properties[field]['maxItems'] = 0
    return {'type': 'object', 'additionalProperties': False, 'properties': properties,
            'required': sorted(properties)}


def parse(text, stage, *, task_id='', candidate_id='', input_revision='', module_ids=None, issue_ids=None):
    if len(text.encode('utf-8')) > 2*1024*1024:
        raise ValueError('角色报告超过 2 MiB，请保留具体证据路径并缩短报告。')
    value = json.loads(text)
    if stage == 'review' and isinstance(value, dict):
        value.setdefault('progress', None)
    required = set(schema(stage)['required'])
    # Additive v1 field: already captured reports keep their original meaning.
    if isinstance(value, dict) and 'retired_task_ids' not in value:
        value['retired_task_ids'] = []
    if not isinstance(value, dict) or set(value) != required:
        raise ValueError('角色报告字段缺失或包含未知字段；请完整返回当前 Schema 所列字段。')
    if (type(value['version']) is not int or value['version'] != VERSION
            or not isinstance(value['action'], str) or value['action'] not in ACTIONS[stage]):
        raise ValueError('version 或 action 不符合当前阶段的协议。')
    for key in _STRINGS:
        if not isinstance(value[key], str) or len(value[key]) > 16000 or '\0' in value[key]:
            raise ValueError(key + ' 须为不超过 16000 字的字符串。')
    if not value['summary'].strip():
        raise ValueError('summary 须说明当前结论。')
    progress = value.get('progress')
    if progress is not None and (not isinstance(progress, dict) or set(progress) != {'issue_key','kind','evidence'}
            or not isinstance(progress.get('issue_key'), str) or not progress['issue_key'].strip()
            or not 1 <= len(progress['issue_key']) <= 128 or '\0' in progress['issue_key']
            or progress.get('kind') not in ('code','evidence','none')
            or not isinstance(progress.get('evidence'), list) or len(progress['evidence'])>8
            or any(not isinstance(item, str) or not item.strip() or len(item)>2000 or '\0' in item for item in progress['evidence'])
            or progress['kind'] != 'none' and not progress['evidence']):
        raise ValueError('progress 须由 Reviewer 声明稳定 issue_key、code/evidence/none 和实质进展依据。')
    if (value['task_id'] != task_id or value['candidate_id'] != candidate_id
            or value['input_revision'] != input_revision):
        raise ValueError('task_id、candidate_id 或 input_revision 与本轮输入不一致，请原样返回输入编号。')
    for key in _LISTS:
        if (not isinstance(value[key], list) or len(value[key]) > 200
                or any(not isinstance(s, str) or len(s) > 16000 or '\0' in s for s in value[key])):
            raise ValueError(key + ' 须为最多 200 项的字符串数组。')
    if not isinstance(value['modules'], list) or not isinstance(value['plan'], list) or len(value['plan']) > 200:
        raise ValueError('modules 和 plan 须为数组，plan 最多 200 项。')
    for field, stages in _FIELD_STAGES.items():
        if value[field] and (stage not in stages or field in _DISPATCH_FIELDS and value['action'] != 'dispatch'):
            raise ValueError(field + ' 不属于当前阶段和动作的输出权限；请保留原角色结论。')
    if (len(set(value['module_ids'])) != len(value['module_ids'])
            or module_ids is not None and set(value['module_ids']) - set(module_ids)):
        raise ValueError('module_ids 须为已登记且不重复的模块编号。')
    for task in value['plan']:
        if isinstance(task, dict) and set(task) == {'id'}:
            if not function_tasks.identifier(task['id']):
                raise ValueError('plan 引用的 id 格式无效。')
        else:
            function_tasks.validate(task)
    results = value['execution_results']
    if not isinstance(results, list) or len(results) > 200:
        raise ValueError('execution_results 须为最多 200 项的数组。')
    for result in results:
        if not isinstance(result, dict) or set(result) - (_EXECUTION_FIELDS | {'fingerprints'}) or not _EXECUTION_FIELDS <= set(result):
            raise ValueError('execution_results 缺少命令、状态、退出码或输出路径字段，或含未知字段。')
        fingerprints = result.get('fingerprints')
        if fingerprints is None:
            fingerprints = {}
        if (not isinstance(fingerprints, dict) or set(fingerprints) - _FINGERPRINT_FIELDS
                or fingerprints and set(fingerprints) != _FINGERPRINT_FIELDS
                or any(not isinstance(value, str) or not value.strip() or len(value) > 256 or '\0' in value
                       for value in fingerprints.values())
                or any(not isinstance(result[key], str) or '\0' in result[key]
                for key in ('check_id', 'command', 'stdout', 'stderr'))
                or result['status'] not in ('passed', 'failed', 'blocked')
                or result['exit_code'] is not None and type(result['exit_code']) is not int
                or not isinstance(result['artifacts'], list)
                or any(not isinstance(path, str) or '\0' in path for path in result['artifacts'])):
            raise ValueError('execution_results 的字段类型或状态枚举无效。')
    if value['action'] == 'wait' and not value['wait_condition'].strip():
        raise ValueError('wait 须填写具体 wait_condition；环境准备和补证要求应先交 Worker 执行。')
    if value['action'] == 'revise' and not any(item.strip() for item in value['requests']):
        raise ValueError('revise 须在 requests 写明应交给下一角色的具体修改或补验要求。')
    if stage == 'execute' and value['action'] == 'replan':
        if not any(item.strip() for item in value['requests']) or not any(item.strip() for item in value['evidence']):
            raise ValueError('Worker replan 须提供实际范围缺口证据和交给 Reviewer 的具体修订请求。')
        if value['plan'] or value['modules'] or value['module_ids']:
            raise ValueError('Worker replan 只能请求修订，不能自行定义派单或接受模块。')
    from auto_monitor.audit import resolutions
    resolutions(value['issue_resolutions'])
    if issue_ids is not None and any(row['id'] not in issue_ids for row in value['issue_resolutions']):
        raise ValueError('issue_resolutions 引用了未知审核编号。')
    # A contradictory result is evidence for Reviewer, never a Watcher verdict.
    return value


def empty(action, summary, **changes):
    return {'version': VERSION, 'action': action, 'summary': summary,
            'task_id': '', 'candidate_id': '', 'wait_condition': '', 'input_revision': '',
            'requests': [], 'evidence': [], 'blockers': [], 'module_ids': [],
            'retired_task_ids': [],
            'plan': [], 'modules': [], 'execution_results': [], 'issue_resolutions': [], **changes}
