"""Record operator evidence for an exact verification checkpoint."""
from copy import deepcopy
import hashlib
import re
import secrets
import uuid
from urllib.parse import urlsplit
from datetime import datetime, timezone

from auto_monitor import candidate_checks
from auto_monitor.directions import Directions
from auto_monitor.redaction import safe
from auto_monitor.storage import write_json

FILE = 'field-handoff.json'
EXECUTOR_RESULT = 'field-handoff-result.json'
EXECUTOR_REQUEST = 'field-handoff-request.json'
SHA256 = re.compile(r'[a-f0-9]{64}')
CHECK_ARCHIVE_CASE = 'watcher-check-archive'
FIELDS = {
    'observation': ('result',),
    'deployment': ('version', 'manifest_sha256', 'rollback', 'result'),
    'browser': ('version', 'session_reference', 'result'),
}

REQUEST_FIELDS = {'kind', 'title', 'owner', 'evidence_needed'}
REQUEST_TEXT_LIMITS = {'title': 300, 'owner': 200, 'evidence_needed': 1000}
REQUEST_SCHEMA = {'type': 'array', 'maxItems': 12, 'items': {
    'type': 'object', 'additionalProperties': False,
    'properties': {key: {'type': 'string'} for key in sorted(REQUEST_FIELDS)},
    'required': sorted(REQUEST_FIELDS),
}}
for field, limit in REQUEST_TEXT_LIMITS.items():
    REQUEST_SCHEMA['items']['properties'][field].update(minLength=1, maxLength=limit)
REQUEST_SCHEMA['items']['properties']['case_id'] = {'type': 'string'}
REQUEST_SCHEMA['items']['required'].append('case_id')
REQUEST_SCHEMA['items']['properties']['kind']['enum'] = list(FIELDS)
REQUEST_SCHEMA['items']['properties']['depends_on'] = {
    'type': 'array', 'maxItems': 11, 'items': {'type': 'string'},
    'description': 'Numbered earlier handoff items required by this item. Use [] for independent work.',
}
REQUEST_SCHEMA['items']['properties']['capability'] = {
    'type': 'string', 'description': 'Exact operator-registered executor capability, or empty.',
}
REQUEST_SCHEMA['items']['required'].extend(['depends_on', 'capability'])
SOURCE_FIELDS = {'source_task_id', 'source_check_id'}
for field in sorted(SOURCE_FIELDS):
    REQUEST_SCHEMA['items']['properties'][field] = {'type': 'string'}
    REQUEST_SCHEMA['items']['required'].append(field)

# Expose the kind/case/source combinations enforced by runtime to the model.
_request_item = REQUEST_SCHEMA['items']
_variants = []
for _kind, _linked in [('observation', False), ('observation', True), ('browser', False), ('deployment', False)]:
    _variant = deepcopy(_request_item)
    _properties = _variant['properties']
    _properties['kind'] = {'type': 'string', 'enum': [_kind]}
    _properties['case_id'] = ({'type': 'string', 'pattern': r'^(?:|[a-z][a-z0-9-]{0,63})$'}
                              if _kind == 'browser' else {'type': 'string', 'enum':
                              ['', CHECK_ARCHIVE_CASE] if _kind == 'observation' and not _linked else ['']})
    _properties['capability'] = {'type': 'string', **({'enum': ['']} if _linked else
                                {'pattern': r'^(?:|[a-z][a-z0-9-]{0,63})$'})}
    for _field in SOURCE_FIELDS:
        _properties[_field] = {'type': 'string', **({'pattern':
            r'^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$' if _field == 'source_task_id' else
            r'^(?:check|regression|auto):[1-9][0-9]{0,3}$'} if _linked else {'enum': ['']})}
    _variants.append(_variant)
REQUEST_SCHEMA['items'] = {'anyOf': _variants}


def request_instructions():
    return (
        'field_handoffs 字段约定：普通 observation 的 case_id 填空字符串，不能填写任务编号。'
        '只有归档当前候选已有通过检查时才用 case_id=watcher-check-archive，不能用于尚未执行的检查。'
        'browser 的 case_id 填已登记用例编号（小写字母开头，最多64位小写字母、数字或连字符）或空字符串；'
        'deployment 的 case_id 必须为空。'
        '引用另一项已批准只读派单的回执时，任务编号放 source_task_id，单个检查编号放 source_check_id，'
        '例如 source_task_id=VERIFY1、source_check_id=regression:1，此时 case_id 和 capability 均须为空；'
        '不得把当前派单引用为自己的回执来源。没有另一派单来源时，两个 source 字段均为空。'
        'depends_on 仅引用前面的交接项序号，独立事项填 []。capability 仅填写已登记能力编号或空字符串。'
        'kind、title、owner、evidence_needed 须写明交接类型、事项、责任方和实际所需证据。'
        '没有现场交接时填写 field_handoffs=[]。')


def _valid_source(item):
    from auto_monitor.function_tasks import identifier

    task, check = (item.get(key, '') for key in ('source_task_id', 'source_check_id'))
    return (task == check == '' or item['kind'] == 'observation' and identifier(task)
            and isinstance(check, str) and bool(re.fullmatch(r'(?:check|regression|auto):[1-9][0-9]{0,3}', check))
            and not any(item.get(key) for key in ('case_id', 'capability', 'executor_task', 'allow_manual')))


def valid_dependencies(values, index):
    return (isinstance(values, list) and len(values) < index
            and all(isinstance(value, str) and value in {str(n) for n in range(1, index)} for value in values)
            and len(set(values)) == len(values))


def valid_capability(value):
    return isinstance(value, str) and bool(re.fullmatch(r'[a-z][a-z0-9-]{0,63}', value))


def requests_valid(requests):
    return not request_problem(requests)


def request_problem(requests):
    if not isinstance(requests, list) or len(requests) > 12:
        return 'field_handoffs 必须是数组，最多 12 项。'
    allowed = REQUEST_FIELDS | SOURCE_FIELDS | {'case_id', 'depends_on', 'capability'}
    for index, row in enumerate(requests, 1):
        prefix = f'field_handoffs 第 {index} 项'
        if not isinstance(row, dict) or not REQUEST_FIELDS <= row.keys() <= allowed:
            return prefix + '缺少必填字段或有未定义字段。'
        for field, limit in REQUEST_TEXT_LIMITS.items():
            value = row[field]
            if not isinstance(value, str) or not value.strip() or len(value) > limit or '\0' in value:
                return f'{prefix}的 {field} 必须为非空文本，最多 {limit} 字。'
        if not isinstance(row['kind'], str) or row['kind'] not in FIELDS:
            return prefix + '的 kind 无效。'
        if not isinstance(row.get('case_id', ''), str) or not _valid_case(row['kind'], row.get('case_id', '')):
            return (prefix + '的 case_id 与交接类型不符。普通 observation 和 deployment 请填空字符串；'
                    'browser 填已登记用例编号或空字符串。任务编号应填写 source_task_id，不能填入 case_id。'
                    'watcher-check-archive 仅用于 observation 归档已有通过检查。')
        if not _valid_source(row):
            return (prefix + '的 source_task_id 或 source_check_id 无效。没有来源时两个字段均为空；'
                    '引用另一项只读派单时用 kind=observation，填写任务编号和一个 check:N、regression:N 或 auto:N，'
                    '并将 case_id、capability 留空。')
        if 'depends_on' in row and not valid_dependencies(row['depends_on'], index):
            return prefix + '的 depends_on 须引用编号更小的待办，且不得重复。'
        if row.get('capability', '') != '' and not valid_capability(row['capability']):
            return prefix + '的 capability 须填写已登记的能力编号或留空。'
    return ''


def _valid_case(kind, case_id):
    return (not case_id or kind == 'observation' and case_id == CHECK_ARCHIVE_CASE
            or kind == 'browser' and bool(re.fullmatch(r'[a-z][a-z0-9-]{0,63}', case_id)))


def binding(state):
    task = (state.get('function_tasks') or {}).get('current') or {}
    rows = state.get('rounds')
    if not isinstance(rows, list):
        rows = state.get('records') or []
    worker = next((row for row in reversed(rows) if row.get('role') == 'worker'
                   and (row.get('watcher_result', {}).get('candidate_checks') or {}).get('context', {}).get('task') == task), {})
    review = next((row for row in reversed(rows)
                   if row.get('role') == 'reviewer' and row.get('index') == worker.get('index')), {})
    check = worker.get('watcher_result', {}).get('candidate_checks') or {}
    if (task.get('kind') != 'verification' or review.get('index') != worker.get('index')
            or not review.get('blockers') or review.get('task_status') != 'changes_required'
            or review.get('watcher_result', {}).get('status') != 'blocked'
            or check.get('context', {}).get('task') != task
            or not re.fullmatch(r'[a-f0-9]{64}', worker.get('tree', ''))):
        raise ValueError('当前没有等待现场回执的只读派单。')
    return {'task_id': task['id'], 'task_sha256': candidate_checks.digest(task),
            'round': worker['index'], 'tree': worker['tree'], 'checks_digest': check['digest'],
            'configured_checks': candidate_checks.digest(state.get('checks') or []),
            'directions': state.get('dispatch_directions') or []}


def read(run, filename=FILE):
    path = run / filename
    return Directions(run).read(filename, 256 * 1024) if path.exists() or path.is_symlink() else {}


def saved_handoffs(run):
    """Return the active handoff and the newest saved revision for each other assignment."""
    seen = set()
    for name in [FILE, *_archive_names(run)]:
        value = read(run, name)
        task_id = value.get('binding', {}).get('task_id')
        if task_id and task_id not in seen:
            seen.add(task_id)
            yield name, value


def _archive_names(run):
    archives = []
    for path in run.glob('field-handoff-*.json'):
        if re.fullmatch(r'field-handoff-[a-f0-9]{32}\.json', path.name):
            try:
                archives.append((path.stat().st_mtime_ns, path.name))
            except FileNotFoundError:
                continue
    return [name for _, name in sorted(archives, reverse=True)]


def deferred_state(run, state, value, *, tree=None, historical=False):
    task_id = value.get('binding', {}).get('task_id')
    ledger = state.get('function_tasks') or {}
    if not task_id or task_id == (ledger.get('current') or {}).get('id'):
        return None
    if any(row['task']['id'] == task_id for row in ledger.get('accepted', [])):
        return None
    task = next((row for row in (state.get('function_plan') or {}).get('tasks', []) if row['id'] == task_id), None)
    if not task or task.get('kind') != 'verification':
        return None
    saved = {**state, 'function_tasks': {**ledger, 'current': task}}
    try:
        identity = binding(saved)
    except ValueError:
        return None
    if (identity != value['binding'] or tree is not None and tree != identity['tree']
            or [row['id'] for row in Directions(run).messages()] != identity['directions']):
        return None
    worker = next((row for row in reversed(saved.get('rounds', []))
                   if row['role'] == 'worker' and row['index'] == identity['round']), {})
    receipt = worker.get('watcher_result', {}).get('candidate_checks', {})
    context = receipt.get('context') or {}
    if not historical and context.get('business_update_count', 0) != state.get('business_update_count', 0):
        return None
    return saved if candidate_checks.valid(receipt, run, context) else None


def pending_fallback(value):
    fallback = value.get('fallback') or {}
    return fallback if (fallback.get('key') and fallback.get('revision') == value.get('revision')
                        and fallback.get('status') in {'pending', 'launched'}) else {}


def finish_fallback(run, fallback):
    value = read(run)
    active = pending_fallback(value)
    if not active or (active['key'], active['revision']) != (fallback['key'], fallback['revision']):
        return
    value['fallback'] = {**active, 'status': 'handled'}
    value['fallback_history'] = list(dict.fromkeys([*value.get('fallback_history', []), active['key']]))
    write_json(run / FILE, value, durable=True)


def activate(run, checkpoint):
    current = read(run)
    if current.get('binding') == checkpoint:
        return current
    for name in _archive_names(run):
        value = read(run, name)
        if value.get('binding') == checkpoint and name == f"field-handoff-{value.get('revision')}.json":
            _archive(run, current)
            write_json(run / FILE, value, durable=True)
            return value
    return {}


def _archive(run, value):
    if value:
        archived = {key: entry for key, entry in value.items() if key != 'browser_inputs'}
        write_json(run / f"field-handoff-{value['revision']}.json", archived, durable=True)


def ready(value):
    return bool(value.get('items')) and all(item.get('receipt') for item in value['items'])


def actionable(value):
    return ready(value) or bool(pending_fallback(value))


def collect_internal(run, state, value, *, filename=FILE, persist=True):
    """Attach accepted same-run check evidence to an explicitly linked observation."""
    from pathlib import Path
    from auto_monitor.check_git_tree import describe_check

    internal = [item for item in value.get('items', []) if item.get('source_task_id')]
    if not internal:
        return value
    try:
        if binding(state) != value['binding']:
            return value
    except ValueError:
        return value
    current = state['function_tasks']['current']
    accepted = {row['task']['id']: row for row in state['function_tasks']['accepted']}
    workers = {row['index']: row for row in state['rounds'] if row['role'] == 'worker'}
    checkpoint = value['binding']
    held = workers[checkpoint['round']]['watcher_result']['candidate_checks']
    target = held['context']
    if not candidate_checks.valid(held, run, target):
        return value
    cwd = Path(state['cwd'])
    target_trees = {tree for command in target['commands'] for tree in describe_check(cwd, command).get('git_trees', [])}
    if target.get('publication_tree'):
        target_trees.add(target['publication_tree'])
    if not persist:
        value = deepcopy(value)
        internal = [item for item in value['items'] if item.get('source_task_id')]
    changed = False
    for item in internal:
        previous = item.pop('receipt', None)
        row = accepted.get(item['source_task_id'])
        if (not row or row['tree'] != checkpoint['tree'] or row['task'].get('kind') != 'verification'
                or candidate_checks.digest(row['task']) != item.get('source_task_sha256')
                or not set(row['task'].get('criterion_ids', [])) & set(current.get('criterion_ids', []))
                or item.get('claim') or dependency_error(value, item)):
            changed |= previous is not None
            continue
        log = row.get('verification', {}).get(item['source_check_id'])
        receipt = workers.get(row['round'], {}).get('watcher_result', {}).get('candidate_checks', {})
        context = receipt.get('context') or {}
        if (not log or context.get('task') != row['task'] or context.get('tree') != checkpoint['tree']
                or context.get('direction_ids', []) != checkpoint['directions']
                or context.get('requirement_cycle') != target.get('requirement_cycle')
                or context.get('business_update_count') != target.get('business_update_count')
                or not receipt.get('passed') or not candidate_checks.valid(receipt, run, context)):
            changed |= previous is not None
            continue
        commands = [command for command, name in receipt['passed_commands'].items() if name == log]
        if len(commands) != 1:
            changed |= previous is not None
            continue
        trees = describe_check(cwd, commands[0]).get('git_trees', [])
        if (trees and not set(trees) <= target_trees
                or not trees and (target_trees or context.get('publication_tree') != target.get('publication_tree'))):
            changed |= previous is not None
            continue
        item['receipt'] = {'result': f'已验收派单 {row["task"]["id"]} 的 {item["source_check_id"]}，原始日志 check:{log}。',
                           'source_task_id': row['task']['id'], 'check_id': item['source_check_id'],
                           'round': row['round'], 'log': log, 'checks_digest': receipt['digest'], 'git_trees': trees}
        if item['receipt'] != previous:
            for key in ('failed_cases', 'executor_status'):
                value.get(key, {}).pop(item['id'], None)
            if item['id'] in (value.get('fallback') or {}).get('failures', {}):
                value.pop('fallback')
            changed = True
    if changed:
        if ready(value):
            value.setdefault('resume', {'status': 'pending', 'agent_calls': (state.get('usage') or {}).get('agent_calls', 0)})
        else:
            value.pop('resume', None)
        if persist:
            write_json(run / filename, value, durable=True)
    return value


def has_executable_wait(value, *, browser_ready=None):
    pending = [item for item in value.get('items', []) if not item.get('receipt')]
    failures = value.get('failed_cases') or {}
    return bool(pending) and all(
        item['id'] not in failures and (item.get('executor_task')
            or item['kind'] == 'browser' and (browser_ready(item) if browser_ready else item.get('case_id')))
        for item in pending
    )


def archive_item(value):
    pending = [item for item in value.get('items', []) if not item.get('receipt')]
    if value.get('automatic') and len(pending) == 1:
        item = pending[0]
        if (item.get('kind') == 'observation' and item.get('case_id') == CHECK_ARCHIVE_CASE
                and not (item.get('claim') or item.get('executor_task'))):
            return item
    return None


def archive_checks(run, state, handoff, item, receipt):
    checkpoint = binding(state)
    context = receipt.get('context', {})
    if (checkpoint != handoff['binding'] or archive_item(handoff) != item
            or checkpoint['checks_digest'] != receipt.get('digest')
            or not receipt.get('passed') or not receipt.get('checks')
            or not candidate_checks.valid(receipt, run, context)):
        raise ValueError('归档需要与当前交接绑定且完整通过的 Watcher 检查记录。')
    archive = {'binding': checkpoint, 'revision': handoff['revision'], 'item_id': item['id'],
               'source': 'watcher_candidate_checks', 'cwd': state['cwd'],
               'business_head': state.get('git_history', {}).get('business_head'),
               'publication_tree': context.get('publication_tree'),
               'source_aliases': context.get('check_source_aliases', []),
               'check_inputs': (context.get('quality_policy') or {}).get('check_inputs', {}),
               'checks': receipt['checks'], 'logs': receipt['logs']}
    name = f"field-check-archive-{candidate_checks.digest(archive)}.json"
    write_json(run / name, safe(archive), durable=True)
    return submit(run, state, {'binding': checkpoint, 'revision': handoff['revision'], 'id': item['id'],
        'receipt': {'result': f'Watcher 已归档候选的正式检查结果。归档文件：{run / name}。'
                              f'回执摘要：{receipt["digest"]}。'
                              + '原始日志：' + '、'.join(f'check:{log}' for log in list(receipt['logs'])[:8])}})


def public(value):
    """The browser receives claim metadata, while the claim key stays with its holder."""
    if not value:
        return {}
    return {**value, 'items': [
        {**{key: ({k: v for k, v in field.items() if k != 'key_sha256'} if key == 'claim' else field)
            for key, field in row.items() if key != 'expected_resources'},
         **({'resources_expected': len(row['expected_resources'])} if 'expected_resources' in row else {}),
         'allow_manual': row.get('allow_manual', False),
         'can_submit_observation': can_submit_observation(value, row)}
        for row in value['items']
    ]}


def can_submit_observation(value, item):
    return (item.get('kind') == 'observation'
            and not any(item.get(key) for key in ('receipt', 'claim', 'executor_task', 'case_id', 'source_task_id',
                                                  'expected_version'))
            and 'expected_resources' not in item and not item.get('browser_proof')
            and not dependency_error(value, item))


def matches(value, *, task, round_index, tree, checks_digest, directions):
    return ready(value) and matches_checkpoint(value, task=task, round_index=round_index, tree=tree,
                                               checks_digest=checks_digest, directions=directions)


def matches_checkpoint(value, *, task, round_index, tree, checks_digest, directions):
    checkpoint = value.get('binding') or {}
    return (checkpoint.get('round') == round_index
            and checkpoint.get('tree') == tree
            and checkpoint.get('task_sha256') == candidate_checks.digest(task)
            and checkpoint.get('checks_digest') == checks_digest
            and checkpoint.get('directions') == directions)


def rebind_after_check_retry(run, previous, current, context):
    """Keep submitted field evidence when only a failed check's result changes."""
    if (not previous or previous.get('passed') or previous.get('context') != context
            or previous.get('source_changed') or current.get('source_changed') or not current.get('complete')
            or not candidate_checks.valid(current, run, context)):
        return
    value = read(run)
    if not matches_checkpoint(
            value, task=context['task'], round_index=context['round'], tree=context['tree'],
            checks_digest=previous['digest'], directions=context['direction_ids']):
        return
    binding = value['binding']
    write_json(run / FILE, {**value,
               'submitted_checks_digest': value.get('submitted_checks_digest', binding['checks_digest']),
               'binding': {**binding, 'checks_digest': current['digest']}}, durable=True)


def citations(value):
    return {row['citation'] for row in review_evidence(value)}


def review_evidence(value):
    return [*value.get('retained_evidence', []),
            *[{**item, 'citation': f"handoff:{value['revision']}:{item['id']}"}
              for item in public(value)['items'] if item.get('receipt')]]


def prepare_executor(run, parent_id, value, item, *, candidate_input=None):
    """Persist the immutable request before launching its assigned executor."""
    request = {
        'parent_task': parent_id, 'binding': value['binding'], 'revision': value['revision'],
        'item': {key: item[key] for key in (
            'id', 'kind', 'title', 'evidence_needed', 'url', 'expected_target',
            'expected_version', 'expected_manifest_sha256', 'artifact_manifest', 'browser_proof', 'capability',
            'executor_resource', 'executor_contract'
        ) if key in item},
    }
    if candidate_input is not None:
        request['candidate_input'] = candidate_input
    existing = Directions(run).read(EXECUTOR_REQUEST)
    if existing and existing != request:
        raise ValueError('执行任务已绑定另一份现场交接，请为新交接关联独立执行任务。')
    if not existing:
        run.mkdir(parents=True, mode=0o700, exist_ok=True)
        write_json(run / EXECUTOR_REQUEST, request, durable=True)


def executor_prompt(cwd, run):
    import json

    request = Directions(run).read(EXECUTOR_REQUEST)
    if not request:
        return ''
    item = request['item']
    path = cwd / EXECUTOR_RESULT
    extra = ''
    if item['kind'] == 'deployment':
        from auto_monitor.deployment import evidence_path

        path = evidence_path(cwd, run).with_name(EXECUTOR_RESULT)
        extra = '由部署报告的 verify 阶段在 evidence 中引用此文件。proof 填实际 target 和资源路径到 SHA-256 的映射。'
    elif item['kind'] == 'browser':
        extra = ('保留原标签页，proof 填同源 url、带时区的 observed_at 和 session_reference。'
                 '只有既有运行环境确实需要人工完成的操作才报告具体阻塞。')
    elif item['kind'] == 'observation':
        extra = ('依据实际运行取得的原始记录填写回执。可以复用与请求候选及取证要求一致的记录。'
                 '保留实际版本、执行目录、检查结果及原始输出。'
                 'Reviewer 验收时引用 field-handoff-result.json 和实际证据文件。')
        if request.get('candidate_input'):
            extra += '仅在独立工作区采集证据。'
    envelope = {key: request[key] for key in ('binding', 'revision')}
    envelope['id'] = item['id']
    return ('\n\nWatcher 已登记的现场交接输入如下。在原任务的授权范围内执行，并独立核对现场证据。'
            '恢复时优先核对已有结果，避免重复部署或覆盖原浏览器会话。'
            f'执行任务须将真实回执写入 {path}。{extra}'
            '保留以下 JSON 外层字段，在 receipt 填入所列字段。缺少证据时报告实际阻塞。\n'
            + json.dumps({'request': item, 'result_binding': envelope, 'receipt_fields': FIELDS[item['kind']],
                          **({'candidate_input': request['candidate_input']} if 'candidate_input' in request else {})},
                         ensure_ascii=False))


def reopen(run, value, blockers, requests=()):
    _archive(run, value)
    items = requests or [
        {'kind': 'observation', 'title': reason[:300], 'owner': '现场执行器'}
        for reason in blockers[:12]
    ]
    state = Directions(run).read('state.json', 32 * 1024 * 1024) if any(item.get('source_task_id') for item in items) else {}
    rows = []
    for index, request in enumerate(items, 1):
        row = dict(safe(request), id=str(index))
        if row.get('source_task_id'):
            _bind_internal_source(state, row, value['binding']['task_id'])
        if not row.get('depends_on'):
            prior = [item for item in value['items'] if item.get('receipt') and not item.get('depends_on')
                     and not (item['kind'] == 'browser' and item.get('allow_manual'))
                     and all((item.get(key) or '') == (row.get(key) or '')
                             for key in REQUEST_FIELDS | SOURCE_FIELDS | {'case_id', 'capability', 'source_task_sha256'})]
            if len(prior) == 1:
                row['receipt'] = prior[0]['receipt']
        if row['kind'] == 'browser' and not row.get('case_id'):
            # Carry the operator's registration only for an unchanged observation.
            registered = [item for item in value['items']
                          if item.get('allow_manual') and not item.get('executor_task')
                          and all(item.get(key) == row.get(key)
                                  for key in REQUEST_FIELDS | {'depends_on', 'capability'})]
            if len(registered) == 1:
                item = registered[0]
                row.update({key: item[key] for key in ('allow_manual', 'url', 'expected_version', 'browser_proof')
                            if key in item})
        rows.append(row)
    if rows and all(row.get('receipt') for row in rows):
        raise ValueError('本轮请求与已有回执完全相同，须明确需要补测的操作或缺失的证据。')
    updated = {**{key: field for key, field in value.items()
                  if key not in ('resume', 'dispatch', 'executor_status', 'fallback', 'failed_cases', 'browser_inputs')},
               'revision': uuid.uuid4().hex, 'review_feedback': safe(blockers),
               'retained_evidence': review_evidence(value)[-12:],
               'automatic': True,
               'items': rows}
    write_json(run / FILE, updated, durable=True)


def _text(value, limit=4000):
    if not isinstance(value, str) or not value.strip() or len(value) > limit or '\0' in value:
        raise ValueError('请填写完整的交接信息或现场结果。')
    return value.strip()


def _resources(value):
    if (not isinstance(value, dict) or not 1 <= len(value) <= 1000
            or any(not isinstance(path, str) or len(path) > 500 or '\\' in path
                   or any(part in ('', '.', '..') for part in path.split('/'))
                   or not isinstance(digest, str) or not SHA256.fullmatch(digest)
                   for path, digest in value.items())):
        raise ValueError('资源对账须提供相对文件路径及对应的 SHA-256。')
    return value


def configure(run, state, items, *, automatic=False, replace_revision=None, independent=()):
    checkpoint = binding(state)
    existing = read(run)
    if existing.get('binding') == checkpoint:
        if (automatic or any(row.get('receipt') or row.get('claim') for row in existing['items'])
                or not (existing.get('automatic') or replace_revision == existing.get('revision'))):
            raise ValueError('此派单已有交接待办，请继续补交原回执。')
    if not isinstance(items, list) or not 1 <= len(items) <= 12:
        raise ValueError('交接待办需要 1 至 12 项。')
    rows = []
    for index, item in enumerate(items, 1):
        if not isinstance(item, dict) or item.get('kind') not in FIELDS:
            raise ValueError('交接类型无效。')
        kind = item['kind']
        row = {'id': str(index), 'kind': kind,
               'title': _text(item.get('title'), REQUEST_TEXT_LIMITS['title']),
               'owner': _text(item.get('owner'), REQUEST_TEXT_LIMITS['owner'])}
        if 'evidence_needed' in item:
            row['evidence_needed'] = _text(item['evidence_needed'], REQUEST_TEXT_LIMITS['evidence_needed'])
        if 'depends_on' in item:
            if not valid_dependencies(item['depends_on'], index):
                raise ValueError('交接依赖须引用编号更小的待办，且不得重复。')
            row['depends_on'] = list(item['depends_on'])
        if item.get('capability', '') != '':
            if not valid_capability(item['capability']):
                raise ValueError('执行能力编号无效。')
            row['capability'] = item['capability']
        for key in ('url', 'expected_version', 'expected_manifest_sha256', 'expected_target', 'executor_task', 'case_id',
                    'artifact_manifest'):
            if key in item and not (key == 'case_id' and item[key] == ''):
                row[key] = _text(item[key], 500)
        if not _valid_case(kind, row.get('case_id', '')):
            raise ValueError('交接用例编号无效。')
        if not _valid_source(item):
            raise ValueError('内部补验须关联另一只读派单及其正式检查。')
        row.update({key: item[key] for key in SOURCE_FIELDS if item.get(key)})
        if row.get('source_task_id'):
            _bind_internal_source(state, row, checkpoint['task_id'])
        if 'executor_task' in row and not re.fullmatch(r'[a-f0-9]{32}', row['executor_task']):
            raise ValueError('请指定有效的已登记执行任务编号。')
        if 'artifact_manifest' in row and (kind != 'deployment' or not row['artifact_manifest'].startswith('/')):
            raise ValueError('归档清单须使用部署交接的绝对路径。')
        if item.get('allow_manual') is True:
            row['allow_manual'] = True
        if 'url' in row:
            url = urlsplit(row['url'])
            if (kind != 'browser' or url.scheme not in ('http', 'https')
                    or not url.hostname or url.username or url.password
                    or url.query or url.fragment or '\\' in row['url']
                    or any(ch.isspace() or ord(ch) < 32 for ch in row['url'])):
                raise ValueError('请提供无凭据的正常浏览器入口。')
        expected = row.get('expected_manifest_sha256')
        if expected and (kind != 'deployment' or not SHA256.fullmatch(expected)):
            raise ValueError('归档候选的 SHA-256 无效。')
        if 'expected_resources' in item:
            if kind != 'deployment' or not row.get('expected_target'):
                raise ValueError('部署资源对账须绑定目标地址。')
            row['expected_resources'] = _resources(item['expected_resources'])
        if item.get('browser_proof') is True:
            if kind != 'browser' or not row.get('url'):
                raise ValueError('浏览器观察记录须绑定现场入口。')
            row['browser_proof'] = True
        rows.append(row)
    value = safe({'binding': checkpoint, 'items': rows, 'automatic': automatic, 'revision': uuid.uuid4().hex,
                  'independent_tasks': list(independent)})
    if existing.get('binding') == checkpoint and existing.get('retained_evidence'):
        value['retained_evidence'] = existing['retained_evidence']
    if existing.get('binding') == checkpoint and existing.get('fallback_history'):
        value['fallback_history'] = existing['fallback_history']
    _archive(run, existing)
    write_json(run / FILE, value, durable=True)
    return value


def _bind_internal_source(state, item, target_id):
    ident = item['source_task_id']
    tasks = (state.get('function_plan') or {}).get('tasks', [])
    accepted = (state.get('function_tasks') or {}).get('accepted', [])
    source = next((row['task'] for row in accepted if row['task']['id'] == ident), None)
    if source is None:
        source = next((task for task in tasks if task['id'] == ident), {})
    if ident == target_id or source.get('kind') != 'verification' or item['source_check_id'] not in source['check_ids']:
        raise ValueError('内部补验须关联另一只读派单及其正式检查。')
    item['source_task_sha256'] = candidate_checks.digest(source)


def _select(run, state, data, *, filename=FILE):
    value = read(run, filename)
    if (data.get('revision') != value.get('revision') or data.get('binding') != value.get('binding')
            or binding(state) != value.get('binding')):
        raise ValueError('交接版本已变化，请刷新后核对当前候选。')
    item = next((row for row in value['items'] if row['id'] == data.get('id')), None)
    if item is None:
        raise ValueError('找不到这项现场交接。')
    return value, item


def claim(run, state, data):
    value, item = _select(run, state, data)
    if item.get('receipt') or item.get('claim'):
        raise ValueError('这项交接已认领或已提交。')
    _require_dependencies(value, item)
    key = secrets.token_urlsafe(32)
    item['claim'] = {'name': safe(_text(data.get('name'), 100)),
                     'key_sha256': hashlib.sha256(key.encode()).hexdigest()}
    write_json(run / FILE, value, durable=True)
    return {**public(value), 'claim_key': key}


def bind_browser_case(run, state, data, config, *, filename=FILE):
    value, item = _select(run, state, data, filename=filename)
    case_id = data['case_id']
    previous = item.get('case_id')
    replacing = (bool(previous) and previous != case_id
                 and data.get('previous_case_id') == previous
                 and config.get('task_id') == value['binding']['task_id']
                 and config.get('candidate_tree') == value['binding']['tree']
                 and config.get('handoff_revision') == value['revision']
                 and item['id'] in config.get('handoff_ids', []))
    if (item['kind'] != 'browser' or item.get('receipt') or item.get('claim')
            or item.get('executor_task') or previous not in (None, '', case_id) and not replacing):
        raise ValueError('只可为尚未认领或提交的浏览器待办绑定用例。')
    if (item.get('url', config['url']) != config['url']
            or item.get('expected_version', config['expected_version']) != config['expected_version']):
        raise ValueError('浏览器用例的现场入口或版本与原待办不一致。')
    item.update(case_id=case_id, url=config['url'], expected_version=config['expected_version'],
                browser_proof=True)
    write_json(run / filename, value, durable=True)
    return value


def release(run, state, data):
    value, item = _select(run, state, data)
    if item.get('receipt') or not item.get('claim'):
        raise ValueError('只有尚未交回执的认领才可撤销。')
    _check_claim(item, data)
    del item['claim']
    write_json(run / FILE, value, durable=True)
    return public(value)


def dependency_error(value, item):
    if 'depends_on' in item:
        received = {row['id'] for row in value['items'] if row.get('receipt')}
        missing = [ident for ident in item['depends_on'] if ident not in received]
        return '等待同一候选的前置回执：' + '、'.join(missing) if missing else ''
    if item['kind'] == 'browser' and any(
            row['kind'] == 'deployment' and not row.get('receipt') for row in value['items']):
        return '等待同一候选的部署回执。'
    return ''


def _require_dependencies(value, item):
    error = dependency_error(value, item)
    if error:
        raise ValueError(error if 'depends_on' in item else '请先提交同一候选的部署回执，再进行浏览器取证。')


def _check_claim(item, data):
    if item.get('claim'):
        key = data.get('claim_key')
        if (not isinstance(key, str) or len(key) > 100
                or not secrets.compare_digest(hashlib.sha256(key.encode()).hexdigest(), item['claim']['key_sha256'])):
            raise ValueError('请由认领人使用原认领凭据处理交接。')


def _proof(item, data):
    value = data.get('proof')
    if 'expected_resources' in item:
        if (not isinstance(value, dict) or set(value) != {'target', 'resources'}
                or value['target'] != item['expected_target']):
            raise ValueError('请提交绑定目标的现场资源对账。')
        actual = _resources(value['resources'])
        if actual != item['expected_resources']:
            raise ValueError('现场资源存在缺失、额外文件或哈希不一致。')
        return {'target': value['target'], 'resources_verified': len(actual),
                'resources_sha256': candidate_checks.digest(actual)}
    if item.get('browser_proof'):
        if (not isinstance(value, dict) or set(value) != {'url', 'observed_at', 'session_reference'}
                or value['session_reference'] != data['receipt']['session_reference']):
            raise ValueError('请提交同一标签页的 URL、观察时间和会话引用。')
        url = urlsplit(_text(value['url'], 500))
        expected = urlsplit(item['url'])
        if expected.scheme == 'file':
            if value['url'] != item['url']:
                raise ValueError('浏览器观察地址与已登记的本地 HTML 入口不一致。')
        elif ((url.scheme, url.hostname, url.port) != (expected.scheme, expected.hostname, expected.port)
                or url.username or url.password or url.query or url.fragment or '\\' in value['url']):
            raise ValueError('浏览器观察地址与已登记入口不同源。')
        try:
            observed = datetime.fromisoformat(_text(value['observed_at'], 60))
            if observed.tzinfo is None or abs((datetime.now(timezone.utc) - observed).total_seconds()) > 86400:
                raise ValueError()
        except ValueError:
            raise ValueError('浏览器观察时间须含时区，且在最近 24 小时内。') from None
        return {'url': value['url'], 'observed_at': observed.isoformat(),
                'session_reference': value['session_reference']}
    return None


def submit(run, state, data, *, executor=None, filename=FILE):
    value, item = _select(run, state, data, filename=filename)
    if item.get('source_task_id'):
        raise ValueError('此交接项须使用所关联派单的正式检查回执。')
    fields = data.get('receipt')
    if not isinstance(fields, dict) or set(fields) != set(FIELDS[item['kind']]):
        raise ValueError('回执字段与待办要求不一致。')
    _require_dependencies(value, item)
    if executor is not None:
        if executor != item.get('executor_task') and not (
                not item.get('executor_task') and item.get('case_id') and executor == 'browser:' + item['case_id']):
            raise ValueError('回执来自未关联的执行任务。')
    else:
        _check_claim(item, data)
    receipt = safe({key: _text(fields[key]) for key in FIELDS[item['kind']]})
    if item.get('expected_version', receipt.get('version')) != receipt.get('version'):
        raise ValueError('实际版本与归档候选不一致。')
    digest = receipt.get('manifest_sha256')
    if digest is not None and (not re.fullmatch(r'[a-f0-9]{64}', digest)
                               or item.get('expected_manifest_sha256', digest) != digest):
        raise ValueError('部署清单的 SHA-256 与归档候选不一致。')
    proof = _proof(item, data)
    if proof is not None:
        receipt['proof'] = safe(proof)
    if executor is not None:
        receipt['executor_task'] = executor
        if item.get('executor_contract'):
            receipt['executor_contract'] = item['executor_contract']
    if item.get('receipt') and item['receipt'] != receipt:
        raise ValueError('这一项已提交，请核对已保存的回执。')
    item['receipt'] = receipt
    if ready(value):
        value.setdefault('resume', {'status': 'pending', 'agent_calls': (state.get('usage') or {}).get('agent_calls', 0)})
    write_json(run / filename, value, durable=True)
    return value


def update_resume(run, value, status, *, filename=FILE, **details):
    updated = {**value, 'resume': {'status': status, **details}}
    write_json(run / filename, updated, durable=True)
    return updated
