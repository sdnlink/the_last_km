"""Independent, read-only coverage review before a requirement plan is accepted."""
import hashlib
import json
import re


_COMPLEX_SCOPE = re.compile(
    r'跨(?:页面?|角色|仓库|服务|模块)|前后端|多角色|数据迁移|逐页|全(?:部|站|量).{0,8}(?:页面|筛选|路由|功能)'
    r'|\bcross[- ](?:page|role|repository|service|module)\b'
    r'|\b(?:multi[- ]role|data migration|all (?:pages|filters|routes))\b'
    r'|\bfront[- ]?end\b.{0,30}\bback[- ]?end\b',
    re.IGNORECASE,
)

SCHEMA = {
    'type': 'object', 'additionalProperties': False,
    'properties': {
        'status': {'type': 'string', 'enum': ['pass', 'revise']},
        'summary': {'type': 'string'},
        'findings': {
            'type': 'array',
            'items': {
                'type': 'object', 'additionalProperties': False,
                'properties': {
                    'source_id': {'type': 'string'},
                    'quote': {'type': 'string'},
                    'gap': {'type': 'string'},
                },
                'required': ['source_id', 'quote', 'gap'],
            },
        },
    },
    'required': ['status', 'summary', 'findings'],
}

QUEUE_DISPATCH_SCHEMA = {
    **SCHEMA,
    'properties': {
        **SCHEMA['properties'],
        'independent_task_ids': {'type': 'array', 'maxItems': 200, 'items': {'type': 'string'}},
        'affected_tasks': {
            'type': 'array',
            'items': {
                'type': 'object', 'additionalProperties': False,
                'properties': {
                    'task_ids': {'type': 'array', 'items': {'type': 'string'}},
                    'evidence_needed': {'type': 'string'},
                    'owner': {'type': 'string'},
                },
                'required': ['task_ids', 'evidence_needed', 'owner'],
            },
        },
    },
    'required': [*SCHEMA['required'], 'independent_task_ids', 'affected_tasks'],
}

_COVERAGE_FIELDS = frozenset(SCHEMA['required'])
_QUEUE_FIELDS = frozenset(QUEUE_DISPATCH_SCHEMA['required'])
_LEGACY_FIELDS = _COVERAGE_FIELDS | {'independent_next_task', 'affected_tasks'}


def approved_task_digests(approval):
    if not approval:
        return {}
    if 'approved_tasks' in approval:
        return approval['approved_tasks']
    return {approval['task_id']: approval['task_sha256']}


def independent_tasks(review, plan, accepted):
    """Return the reviewed functions whose prerequisites can be delivered independently."""
    if review['status'] != 'revise' or not review.get('affected_tasks'):
        return {}
    items = review['affected_tasks']
    if any(not row['task_ids'] for row in items):
        return {}
    affected = {ident for item in items for ident in item['task_ids']}
    backlog = plan.get('function_plan') or []
    planned = {task['id'] for task in backlog}
    approved = set(review['independent_task_ids'])
    if not affected <= planned or not approved <= planned:
        return {}
    available = {item['task']['id'] for item in accepted}
    ready = {}
    for task in backlog:
        ident = task['id']
        if (ident in approved and ident not in affected and task['delivery_scope'] == 'function'
                and set(task['depends_on']) <= available):
            ready[ident] = digest(task)
            available.add(ident)
    return ready


def requires_review(sources, modules, workspace_bindings):
    return (sum(module['status'] != 'accepted' for module in modules) >= 3 or bool(workspace_bindings)
            or any(_COMPLEX_SCOPE.search(text) for text in sources.values()))


def digest(value):
    encoded = json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(',', ':')).encode()
    return hashlib.sha256(encoded).hexdigest()


def prompt(sources, plan, *, modules, checks, accepted, scoped_dispatch=False):
    return (
        '独立复核需求覆盖范围。你处于独立只读会话，没有参与原方案制定。'
        '先从用户原文、验收要求和追加要求列出必须覆盖的条款，再逐项对照待复核方案。'
        '必要时只读核对相关页面、角色、接口、依赖和已有检查。重点查找漏项、冲突、'
        '缺少可观察验收结果、跨页或跨角色交接的缺口。仅报告当前授权范围内的实质缺项。'
        '后发的明确要求优先，保留未受影响的约束和已验收事项。'
        '若用户调整验证环境、候选版本、执行方或证据方式，逐项核对受影响的待办及前置关系。'
        '检查旧环境要求是否仍适用，并核对新证据是否对应用户授权的环境与候选。'
        '如果没有实际环境，将未完成的验证作为交付约束登记，仍可先执行独立工作。'
        '复核按派单实际依赖判断放行条件。后续派单的构建产物、现场回执或执行配置可按其依赖登记为待办，'
        '只在这些条件属于当前首项的实际前置时阻止独立放行。'
        '每个缺项必须从下方「用户要求和受保护的验收来源」选择 source_id，填写逐字引用 quote 和具体 gap。'
        '裁判建议、待复核方案和源码只用于理解背景，不能作为 source_id。'
        '存在实质缺项时返回 revise，否则返回 pass 和空 findings。'
        '你只能给出复核结论，不得编辑文件、改写方案、执行部署或自行派单。\n\n'
        '用户要求和受保护的验收来源：\n' + json.dumps(sources, ensure_ascii=False)
        + '\n\n待复核方案：\n' + json.dumps(plan, ensure_ascii=False)
        + '\n\n固定模块、已批准的检查和已验收派单：\n'
        + json.dumps({'modules': modules, 'checks': checks, 'accepted': accepted}, ensure_ascii=False)
        + ('\n对 revise 的每条缺项，在 affected_tasks 按相同顺序填写受影响的正式派单编号、'
           '需要补齐的证据和责任方。涉及整份方案时，task_ids 填空数组。'
           '将已逐项核对原文覆盖、检查输入和前置依赖的独立功能派单编号写入 independent_task_ids。'
           '这些派单须独立于所有缺项，前置须已验收或也在这组派单内。'
           '任何缺项无法定位时填空数组。pass 时两个字段都填空数组。'
           if scoped_dispatch else '')
    )


class InvalidSource(ValueError):
    def __init__(self, findings):
        super().__init__('需求覆盖缺项须附可核对的用户原文')
        self.findings = findings


def source_repair_prompt(error, previous):
    return (
        '\n\n请在同一份方案上只修正以下缺项的引用，并重新提交完整复核结论。'
        '逐项判断所述问题是否属于用户授权范围。属于时填写上面列出的来源编号及逐字引用，'
        '无法从用户要求或验收条件推导时撤回该项。保留其他已经有有效引用的意见。'
        '不要修改方案、增加新缺项或把裁判建议当成用户要求。'
        '\n引用错误的缺项序号（从 1 开始）：' + json.dumps(error.findings)
        + '\n上次结论：\n' + previous
    )


def parse(text, sources):
    try:
        result = json.loads(text)
    except json.JSONDecodeError as exc:
        raise ValueError('需求覆盖复核未返回有效的 JSON 结论') from exc
    return _validate(result, sources)


def parse_receipt(record, sources):
    """Read the report embedded in a receipt with checkpoint metadata."""
    if 'independent_task_ids' in record:
        fields = _QUEUE_FIELDS
    elif 'independent_next_task' in record:
        fields = _LEGACY_FIELDS
    else:
        fields = _COVERAGE_FIELDS
    return _validate({key: record[key] for key in fields}, sources)


def _validate(result, sources):
    if (not isinstance(result, dict) or set(result) not in (_COVERAGE_FIELDS, _QUEUE_FIELDS, _LEGACY_FIELDS)
            or result['status'] not in ('pass', 'revise')
            or not isinstance(result['summary'], str) or not result['summary'].strip()
            or len(result['summary']) > 2000):
        raise ValueError('需求覆盖复核结论格式有误')
    findings = result['findings']
    if (not isinstance(findings, list) or len(findings) > 24
            or (result['status'] == 'revise') != bool(findings)):
        raise ValueError('需求覆盖复核结论与缺项清单不一致')
    invalid_sources = []
    for index, item in enumerate(findings, 1):
        if (not isinstance(item, dict) or set(item) != {'source_id', 'quote', 'gap'}
                or any(not isinstance(value, str) or not value.strip() or len(value) > 1000
                       for value in item.values())):
            raise ValueError('需求覆盖缺项格式有误')
        if item['quote'] not in sources.get(item['source_id'], ''):
            invalid_sources.append(index)
    if invalid_sources:
        raise InvalidSource(invalid_sources)
    if 'affected_tasks' in result:
        if 'independent_next_task' in result:
            result = result.copy()
            ident = result.pop('independent_next_task')
            if not isinstance(ident, str):
                raise ValueError('需求覆盖复核的独立派单编号填写有误')
            result['independent_task_ids'] = [ident] if ident else []
        ids = result['independent_task_ids']
        affected = result['affected_tasks']
        if (not isinstance(ids, list) or len(ids) > 200
                or any(not isinstance(ident, str) or not ident.strip() or len(ident) > 120 for ident in ids)
                or len(set(ids)) != len(ids)
                or not isinstance(affected, list) or len(affected) != len(findings)
                or any(not isinstance(row, dict) or set(row) != {'task_ids', 'evidence_needed', 'owner'}
                       or not isinstance(row['task_ids'], list) or len(row['task_ids']) > 200
                       or any(not isinstance(key, str) or not key.strip() or len(key) > 120
                              for key in row['task_ids'])
                       or any(not isinstance(row[key], str) or not row[key].strip() or len(row[key]) > 1000
                              for key in ('evidence_needed', 'owner')) for row in affected)
                or ids and (not affected or any(not row['task_ids'] for row in affected))):
            raise ValueError('需求覆盖复核的派单、证据或责任方填写有误')
    return result
