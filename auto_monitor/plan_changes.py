"""Validate small, attributable changes to a saved dispatch plan."""

from copy import deepcopy
import json
import re

from auto_monitor import candidate_checks, function_tasks

KINDS = {'coverage_gap', 'evidence_gap', 'dependency', 'scope_change', 'discovered_requirement'}
FIELDS = {'kind', 'base_revision', 'summary', 'criterion_id', 'source_id', 'quote',
          'affected_task_ids', 'assignment', 'prerequisite_id'}
DISCOVERY_FIELDS = {'observed', 'evidence_log', 'expected'}
MAX_PROPOSALS = 8
MAX_HISTORY = 128
STATUSES = {'pending', 'applied', 'rejected', 'stale', 'needs_referee', 'awaiting_user', 'queued'}


def schema(assignment_schema):
    properties = {key: {'type': 'string'} for key in (FIELDS | DISCOVERY_FIELDS) - {'assignment', 'affected_task_ids', 'kind'}}
    properties.update(kind={'type': 'string', 'enum': sorted(KINDS)}, assignment=deepcopy(assignment_schema),
                      affected_task_ids={'type': 'array', 'maxItems': 20, 'items': {'type': 'string'}})
    return {'type': 'array', 'maxItems': MAX_PROPOSALS, 'items': {
        'type': 'object', 'additionalProperties': False, 'properties': properties, 'required': sorted(FIELDS | DISCOVERY_FIELDS)}}


def valid(items):
    return (isinstance(items, list) and len(items) <= MAX_PROPOSALS and all(
        isinstance(row, dict) and FIELDS <= row.keys() <= FIELDS | DISCOVERY_FIELDS
        and isinstance(row['kind'], str) and row['kind'] in KINDS
        and all(isinstance(row.get(key, ''), str) and len(row.get(key, '')) <= 1000 and '\0' not in row.get(key, '')
                for key in DISCOVERY_FIELDS)
        and all(isinstance(row[key], str) and len(row[key]) <= 1000 and '\0' not in row[key]
                for key in FIELDS - {'assignment', 'affected_task_ids'})
        and re.fullmatch(r'[a-f0-9]{64}', row['base_revision'])
        and row['summary'].strip() and isinstance(row['affected_task_ids'], list)
        and len(row['affected_task_ids']) <= 20
        and all(function_tasks.identifier(ident) for ident in row['affected_task_ids'])
        and len(set(row['affected_task_ids'])) == len(row['affected_task_ids'])
        and (row['assignment'] is None or isinstance(row['assignment'], dict)
             and len(json.dumps(row['assignment'], ensure_ascii=False).encode('utf-8', 'surrogatepass')) <= 16_000)
        for row in items))


def report_problem(items):
    """Explain a malformed proposal so a report repair can change the exact field."""
    if valid(items):
        return ''
    if not isinstance(items, list) or len(items) > MAX_PROPOSALS:
        return 'plan_changes 须为最多 8 项的数组。'
    for index, row in enumerate(items, 1):
        if valid([row]):
            continue
        prefix = f'plan_changes 第 {index} 项：'
        if not isinstance(row, dict):
            return prefix + '须提供变更对象。'
        if not FIELDS <= row.keys() <= FIELDS | DISCOVERY_FIELDS:
            return prefix + '字段缺失或包含未知字段。'
        if not isinstance(row['base_revision'], str) or not re.fullmatch(r'[a-f0-9]{64}', row['base_revision']):
            return prefix + 'base_revision 须引用当前派单计划的 64 位摘要，不能填写 Git tree。'
        return prefix + '类型、编号、文本长度或 assignment 不符合变更结构，请按 schema 修正。'
    return 'plan_changes 结构无效。'


def plan_revision(plan):
    return candidate_checks.digest(plan) if plan else ''


def restore(rows):
    if (not isinstance(rows, list) or len(rows) > MAX_HISTORY
            or any(not isinstance(row, dict) or not valid([row.get('proposal')])
                   or row.get('status') not in STATUSES or not isinstance(row.get('id'), str)
                   or type(row.get('cycle')) is not int or not isinstance(row.get('source_task_id'), str)
                   or type(row.get('round')) is not int or not isinstance(row.get('binding'), dict)
                   or 'required_for_final' in row and type(row['required_for_final']) is not bool
                   or not isinstance(row.get('at'), str) or not isinstance(row.get('reason'), str)
                   for row in rows)):
        raise ValueError('保存的需求变更记录格式有误。')
    return deepcopy(rows)


def validate(proposal, *, plan, ledger, criteria, sources):
    kind = proposal['kind']
    assignment = proposal['assignment']
    affected = set(proposal['affected_task_ids'])
    accepted = {row['task']['id'] for row in ledger.accepted}
    tasks = {row['id']: row for row in plan['tasks']}
    if not affected <= accepted | tasks.keys():
        raise ValueError('变更影响范围引用了不存在的派单。')
    if kind == 'scope_change':
        if assignment is not None or proposal['prerequisite_id']:
            raise ValueError('新增需求请先记录范围，请用户确认后再编入派单。')
        return 'awaiting_user'
    criterion = proposal['criterion_id']
    if criterion not in criteria:
        raise ValueError('变更须关联现有验收条目。')
    source, quote = proposal['source_id'], proposal['quote']
    if kind in {'coverage_gap', 'discovered_requirement'} or source or quote:
        if not quote.strip() or quote not in sources.get(source, ''):
            raise ValueError('需求漏项须引用可核对的用户原文。')
    if kind == 'discovered_requirement':
        if (assignment is not None or proposal['prerequisite_id'] or not all(proposal.get(key, '').strip() for key in DISCOVERY_FIELDS)
                or not re.fullmatch(r'\d+-check-\d+(?:-attempt-\d+)?\.log', proposal['evidence_log'])):
            raise ValueError('追加发现须提交实际现象、正式检查日志和预期结果。')
        return 'queued'
    if kind == 'dependency':
        depends = proposal['prerequisite_id']
        if (assignment is not None or not affected or affected & accepted
                or depends not in accepted | tasks.keys() or depends in affected):
            raise ValueError('依赖调整须连接尚未验收的派单和另一项现有派单。')
        if any(criterion not in tasks[ident]['criterion_ids'] for ident in affected):
            raise ValueError('待调整依赖的派单须包含所引用的验收条目。')
        return 'pending'
    if assignment is None or proposal['prerequisite_id']:
        raise ValueError('补齐需求或证据须提交一项完整派单。')
    task = function_tasks.validate(assignment)
    if (task['id'] in accepted | tasks.keys() or task['delivery_scope'] != 'function'
            or criterion not in task['criterion_ids'] or kind == 'evidence_gap' and task.get('kind') != 'verification'):
        raise ValueError('补项须使用新编号、关联原验收条目；补证只允许只读派单。')
    return 'pending'


def change_backlog(backlog, ledger, proposal, *, source_task_id, final_task_id=None):
    """Preserve existing task order and add only the declared requirement or dependency."""
    tasks = deepcopy(backlog)
    positions = {task['id']: index for index, task in enumerate(tasks)}
    accepted = {row['task']['id'] for row in ledger.accepted}
    affected = set(proposal['affected_task_ids']) & positions.keys()
    if proposal['kind'] == 'dependency':
        prerequisite = proposal['prerequisite_id']
        if not affected:
            raise ValueError('依赖调整不再影响待派发项。')
        if prerequisite not in accepted and any(positions.get(prerequisite, len(tasks)) >= positions[key] for key in affected):
            return None
        for task in tasks:
            if task['id'] in affected and prerequisite not in task['depends_on']:
                task['depends_on'].append(prerequisite)
        return tasks
    addition = function_tasks.validate(proposal['assignment'])
    if addition['id'] in positions.keys() | accepted:
        raise ValueError('补项编号已被使用。')
    if (source_task_id in accepted and proposal['kind'] == 'evidence_gap'
            and source_task_id not in addition['depends_on']):
        addition['depends_on'].append(source_task_id)
    if final_task_id and final_task_id in addition['depends_on']:
        raise ValueError('补项不能依赖正在等待它的终验。')
    for existing in tasks:
        if existing['delivery_scope'] != 'function' or existing.get('kind') != addition.get('kind'):
            continue
        if (function_tasks.targets(existing) == function_tasks.targets(addition)
                and all(existing.get(key, []) == addition.get(key, []) for key in (
                    'module_id', 'objective', 'inputs', 'outputs', 'boundaries', 'verification', 'criterion_ids',
                    'check_ids', 'publication_check_ids', 'publication_source_task', 'test_files', 'review_test',
                    'edit_files', 'dispatch_requirements', 'depends_on'))):
            raise ValueError(f'相同补项已登记为 {existing["id"]}，请沿用原派单。')
    affected.add(tasks[-1]['id'])
    position = min(positions[key] for key in affected)
    for task in tasks:
        if task['id'] in affected:
            task['depends_on'].append(addition['id'])
    tasks.insert(position, addition)
    return tasks


def merge_registered_follow_ups(saved, proposed, accepted, registered):
    """Carry approved follow-ups and their prerequisite contracts into a revised queue."""
    previous = {task['id']: task for task in saved}
    retained = set(registered)
    pending = list(registered)
    while pending:
        ident = pending.pop()
        for dependency in previous[ident]['depends_on']:
            if dependency not in accepted and dependency in previous and dependency not in retained:
                retained.add(dependency)
                pending.append(dependency)

    terminal = proposed[-1]['id']
    order = [task['id'] for task in proposed]
    revised = {task['id']: deepcopy(previous[task['id']] if task['id'] in retained else task)
               for task in proposed}
    anchor = terminal
    for ident in reversed(previous):
        if ident in retained and ident not in revised:
            revised[ident] = deepcopy(previous[ident])
            order.insert(order.index(anchor), ident)
        if ident in revised:
            anchor = ident
    for ident, task in revised.items():
        required = [key for key in previous.get(ident, {}).get('depends_on', []) if key in registered]
        if ident == terminal:
            required.extend(key for key in previous if key in registered)
        task['depends_on'] = list(dict.fromkeys([*task['depends_on'], *required]))

    # Preserve the proposed order wherever the restored dependencies permit it.
    ready = set(accepted)
    ordered = []
    while revised:
        ident = next((key for key in order if (key != terminal or len(order) == 1)
                      and set(revised[key]['depends_on']) <= ready), None)
        if ident is None:
            raise ValueError('恢复已登记补项后，剩余派单存在缺失或循环依赖。' + '、'.join(revised))
        ordered.append(revised.pop(ident))
        order.remove(ident)
        ready.add(ident)
    return ordered, retained


def retain_regression_paths(before, after, accepted_local, accepted_remote, *, is_remote, only=None):
    """Keep existing regression IDs pointing to the same files after insertion."""
    def catalogs(tasks):
        local, remote = list(accepted_local), list(accepted_remote)
        for task in tasks:
            foreign = is_remote(task)
            paths = [*local, *remote] if foreign else local
            yield task['id'], list(dict.fromkeys(paths))
            (remote if foreign else local).extend(task['test_files'])

    old, new = dict(catalogs(before)), dict(catalogs(after))
    for task in after:
        if task['id'] not in old or only is not None and task['id'] not in only:
            continue
        previous, current = old[task['id']], new[task['id']]
        if previous == current:
            continue
        mapped = {}
        for key in task['check_ids']:
            if not key.startswith('regression:'):
                continue
            index = int(key.split(':', 1)[1]) - 1
            if not 0 <= index < len(previous) or previous[index] not in current:
                raise ValueError(f'派单 {task["id"]} 的原回归检查 {key} 无法保留。')
            mapped[key] = f'regression:{current.index(previous[index]) + 1}'
        for field in ('check_ids', 'publication_check_ids'):
            if field in task:
                task[field] = [mapped.get(key, key) for key in task[field]]
        task['verification'] = [re.sub(r'(?<![A-Za-z0-9_:-])regression:[0-9]+(?![A-Za-z0-9_:-])',
                                     lambda match: mapped.get(match[0], match[0]), text)
                                for text in task['verification']]


def bind_dependency_tests(tasks, accepted_local, accepted_remote, *, is_remote):
    """Resolve a read-only task's auto:N only when one pending prerequisite owns the test."""
    planned = {task['id']: task for task in tasks}
    local, remote = list(accepted_local), list(accepted_remote)
    for task in tasks:
        foreign = is_remote(task)
        paths = list(dict.fromkeys([*local, *remote] if foreign else local))
        producers = [planned[key] for key in task['depends_on']
                     if key in planned and planned[key].get('test_files')]
        if task.get('kind') == 'verification' and not task['test_files'] and len(producers) == 1:
            mapped = {}
            for key in task['check_ids']:
                if not re.fullmatch(r'auto:[1-9][0-9]*', key):
                    continue
                index = int(key.split(':')[1]) - 1
                tests = producers[0]['test_files']
                if index < len(tests) and tests[index] in paths:
                    mapped[key] = f'regression:{paths.index(tests[index]) + 1}'
            for field in ('check_ids', 'publication_check_ids'):
                if field in task:
                    task[field] = list(dict.fromkeys(mapped.get(key, key) for key in task[field]))
            task['verification'] = [re.sub(r'(?<![A-Za-z0-9_:-])auto:[0-9]+(?![A-Za-z0-9_:-])',
                                         lambda match: mapped.get(match[0], match[0]), text)
                                    for text in task['verification']]
        (remote if foreign else local).extend(task['test_files'])
