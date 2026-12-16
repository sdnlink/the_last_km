# AM-CONTRACT F27: 输入host、当前state及可选Reviewer接收消息；返回原提交检查结果或准备批准列表；当前派单为verification时，先核对当前版本、仓库和accepted中implementation记录；缺失或错误绑定在发布及接收写入前抛ValueError；不修改源码、账本或预算，合法状态沿原check继续；验收：FIX3
# AM-CONTRACT F4: 输入剩余任务、accepted编号、准备批准、输入版本及implementation记录；成功返回None；须四阶段有序、最后只读验证，验证前有本轮实施或版本绑定且已接收的实施记录；旧版本和无关历史编号不得替代实施；拒绝抛ValueError；不改输入；验收：FIX2,FIX3
# AM-CONTRACT F5: 输入源码根目录与相对路径；返回新头部契约策略的源码摘要；仅只读已验证路径，缺失、越界、符号链接、非法UTF8或布局拒绝；不再过滤正文中的注释状字符串；验收：FIX1
# AM-CONTRACT F6: 输入根目录、派单、accepted、准备批准和版本；返回契约阶段逐文件摘要，其他阶段空映射；前置批准或实施目标不符则拒绝；只读源码，不改保存基线；验收：FIX1
# AM-CONTRACT F7: 输入根目录、派单、批准、版本、首次基线及实际变更路径；准备阶段返回待审核产物绑定行，其他阶段返回None；契约阶段要求固定头部实际标记及完整原文摘要不变；实现/验证保留已审核标记；不合格抛ValueError；无状态写入；验收：FIX1
# AM-CONTRACT F8: 输入host和当前检查点state；成功返回None；只为新派单/版本保存首次摘要、源码快照及source_policy=2；同一轮不重采；旧策略契约基线拒绝并要求恢复重规划；前置检查失败不推进，不改源码；验收：FIX1
# AM-CONTRACT F22: 输入implementation任务、当前输入版本及Reviewer接收消息；返回main仓库的task_id/input_revision/spec_version/candidate/Reviewer绑定字典；版本、角色、候选或任务不符抛ValueError；纯函数，调用方负责事务和重入；验收：FIX3
"""Mandatory, independently reviewed development stages for every code task."""
import hashlib
import json
from pathlib import Path

from auto_monitor import source_contracts

CONTRACT = json.loads(Path(__file__).with_name('development_sequence_contract.json').read_text())
PREPARATION = CONTRACT['preparation_stages']
STAGES = CONTRACT['stages']
INSTRUCTIONS = CONTRACT['instructions']
MAX_BYTES = 2 * 1024 * 1024


class SubmissionError(ValueError):
    """A valid role report contains an invalid artifact, requiring writable rework."""


def _require(condition, message):
    if not condition:
        raise ValueError('开发阶段门禁：' + message)


def _text(value):
    return isinstance(value, str) and bool(value.strip()) and len(value) <= 16000 and '\0' not in value


def _ids(value):
    return (isinstance(value, list) and 0 < len(value) <= 200
            and all(_text(item) and len(item) <= 512 for item in value) and len(set(value)) == len(value))


def _relative(name):
    _require(isinstance(name, str) and 0 < len(name) <= 512 and '\\' not in name and ':' not in name
             and all(part not in ('', '.', '..', '.git') for part in name.split('/'))
             and not name.startswith('/') and not any(ord(c) < 32 for c in name), '产物和源码须为规范项目相对路径')
    return name


def fields(task):
    stage = task.get('development_stage')
    _require(stage in STAGES, '每份代码派单须明确 development_stage；旧任务请保留候选并重新规划')
    artifact = task.get('development_artifact')
    _require(isinstance(artifact, str), '须填写 development_artifact，实施和验证填空字符串')
    _require((stage == 'verification') == (task.get('kind') == 'verification'), 'verification 必须是只读验证派单')
    if stage in PREPARATION:
        _relative(artifact)
        _require(artifact.endswith('.json') and task.get('file') == artifact
                 and task.get('delivery_scope') == 'function' and not task.get('test_files'),
                 '准备派单的 file 须为当前 JSON 产物，范围为 function，不能修改验收测试')
    else:
        _require(artifact == '', '实施和验证不能另行声明准备产物')
    return stage


def _current(approvals, revision):
    return [row for row in approvals if row.get('input_revision') == revision]


def validate_plan(tasks, accepted, approvals, revision, implementations=()):
    """Reject missing/reordered stages and missing explicit predecessor edges."""
    _require(bool(tasks) and tasks[-1].get('development_stage') == 'verification', '计划最后一项 development_stage 必须是只读 verification')
    completed = _current(approvals, revision)
    prefix = [row['stage'] for row in completed]
    _require(prefix == PREPARATION[:len(prefix)], '已保存批准的阶段顺序无效，须人工核对')
    _require(all(row['task_id'] in accepted for row in completed), '准备阶段批准没有对应的已接收派单')
    cursor = len(prefix)
    previous = completed[-1]['task_id'] if completed else None
    artifacts = {row['artifact'] for row in completed}
    criteria = set().union(*(set(row.get('criterion_ids', [])) for row in tasks))
    if completed:
        criteria.update(completed[0]['document']['criterion_ids'])
    implemented = False
    for task in tasks:
        stage = fields(task)
        if cursor < len(PREPARATION):
            _require(set(task.get('criterion_ids', [])) == criteria, '每个准备阶段须覆盖本轮全部编号需求')
            _require(stage == PREPARATION[cursor], f'必须先安排 {PREPARATION[cursor]}，不能进入 {stage}')
            _require(task['development_artifact'] not in artifacts, '每个准备阶段须使用不同的产物路径')
            artifacts.add(task['development_artifact'])
            _require(previous is None or previous in task['depends_on'], '准备阶段须显式依赖上个已评审阶段')
            previous = task['id']
            cursor += 1
        else:
            _require(stage not in PREPARATION, '准备阶段不能重复或混入实施；修改需求后按新版重规划')
            _require(previous in task['depends_on'], '实施和验证须显式依赖 function_contracts 派单')
            if stage == 'implementation':
                implemented = True
            else:
                _require(implemented or any(row.get('input_revision') == revision and row.get('spec_version') == revision
                         and row.get('repository') == 'main' and row.get('task_id') in accepted
                         and _text(row.get('candidate_id')) and row.get('review', {}).get('action') == 'accept'
                         and row['review'].get('task_id') == row['task_id']
                         and row['review'].get('input_revision') == revision
                         and row['review'].get('candidate_id') == row['candidate_id'] for row in implementations),
                         '不能在任何实施派单之前验收')
    _require(cursor == len(PREPARATION), '计划缺少文档、框架、伪代码或函数契约阶段')
    _require(any(task.get('development_stage') == 'verification' for task in tasks), '计划须保留最终只读验证派单')


def _read(root, name):
    path = root / _relative(name)
    _require(path.resolve() == path and path.is_file() and path.stat().st_size <= MAX_BYTES,
             '产物或源码缺失、超过 2 MiB、符号链接或越界：' + name)
    return path.read_bytes()


def _code(root, name):
    return source_contracts.inspect_contracts(_read(root, name), name)[0]


def _predecessors(root, task, accepted, approvals, revision):
    stage = fields(task)
    count = PREPARATION.index(stage) if stage in PREPARATION else len(PREPARATION)
    current = _current(approvals, revision)
    _require([row['stage'] for row in current[:count]] == PREPARATION[:count], '前置阶段尚未逐项审核通过')
    for row in current[:count]:
        _require(row['task_id'] in accepted, '前置阶段尚未登记接收')
        _require(hashlib.sha256(_read(root, row['artifact'])).hexdigest() == row['sha256'],
                 '已审核产物发生变化，须重新规划并评审：' + row['artifact'])
    return stage, current[:count]


def before(root, task, accepted, approvals, revision):
    """Verify reviewed predecessors and capture comment-only source baseline."""
    stage, prior = _predecessors(root, task, accepted, approvals, revision)
    if stage == 'function_contracts':
        functions = prior[1]['document']['functions']
        return {name: _code(root, name) for name in {row['file'] for row in functions}}
    if stage == 'implementation':
        targets = [(row['file'], row['symbol']) for row in task.get('targets', [])] or [(task['file'], task['symbol'])]
        inventory = {(row['file'], row['symbol']) for row in prior[3]['document']['functions']}
        _require(all(target in inventory for target in targets), '实现函数不在已审核的框架及伪代码清单中')
    return {}


def _artifact(root, task):
    raw = _read(root, task['development_artifact'])
    value = json.loads(raw)
    _require(isinstance(value, dict) and set(value) == {'version', 'stage', 'criterion_ids', 'content', 'functions'}
             and type(value['version']) is int and value['version'] == 1
             and value['stage'] == task['development_stage'] and _ids(value['criterion_ids'])
             and _text(value['content']) and isinstance(value['functions'], list) and len(value['functions']) <= 200,
             '阶段产物字段、版本或内容无效')
    _require(set(value['criterion_ids']) == set(task['criterion_ids']), '阶段产物须逐项覆盖派单验收编号')
    return value, hashlib.sha256(raw).hexdigest()


def _inventory(value, stage):
    functions = value['functions']
    if stage == 'design_document':
        _require(not functions, '文档阶段只确定需求和设计，函数清单在框架阶段冻结')
        return
    _require(bool(functions), '框架之后须列出所有涉及的函数')
    seen = set()
    covered = set()
    targets = set()
    for row in functions:
        _require(isinstance(row, dict) and set(row) == {'id', 'file', 'symbol', 'signature', 'criterion_ids', 'steps', 'comment'},
                 '每个函数须有唯一编号、源码位置、签名、验收映射、步骤和注释')
        _require(all(_text(row[key]) for key in ('id', 'file', 'symbol', 'signature'))
                 and len(row['id']) <= 128 and row['id'] not in seen
                 and (row['file'], row['symbol']) not in targets, '函数编号、位置或签名无效或重复')
        _relative(row['file'])
        seen.add(row['id'])
        targets.add((row['file'], row['symbol']))
        _require(_ids(row['criterion_ids']) and set(row['criterion_ids']) <= set(value['criterion_ids']), '函数引用了未知验收编号')
        covered.update(row['criterion_ids'])
        _require(isinstance(row['steps'], list) and len(row['steps']) <= 200
                 and all(_text(step) for step in row['steps']) and isinstance(row['comment'], str), '函数步骤或注释格式无效')
        _require((not row['steps']) if stage == 'scaffold' else bool(row['steps']), '伪代码必须在框架通过后逐函数补齐')
        _require(_text(row['comment']) if stage == 'function_contracts' else row['comment'] == '', '函数注释必须在伪代码通过后逐函数补齐')
    _require(covered == set(value['criterion_ids']), '函数清单没有覆盖所有已编号需求')


def submission(root, task, accepted, approvals, revision, baseline, changed):
    """Validate artifact schema, immutable inventory and allowed stage changes."""
    stage, prior = _predecessors(root, task, accepted, approvals, revision)
    if stage not in PREPARATION:
        inventory = {(row['file'], row['symbol']) for row in prior[3]['document']['functions']}
        targets = [(row['file'], row['symbol']) for row in task.get('targets', [])] or [(task['file'], task['symbol'])]
        _require(stage == 'verification' or all(target in inventory for target in targets), '实现函数不在已审核的框架及伪代码清单中')
        for row in prior[3]['document']['functions']:
            raw = _read(root, row['file'])
            source = raw.decode('utf-8')
            if prior[3].get('source_policy') == 2:
                marker = source_contracts.marker(raw, row['file'], row['id'], row['comment'])
                present = marker in source_contracts.inspect_contracts(raw, row['file'])[1]
            else:
                prefix = '#' if Path(row['file']).suffix in ('.py', '.pyi', '.rb', '.sh') else '//'
                marker = f'{prefix} AM-CONTRACT {row["id"]}: {row["comment"]}'
                present = any(line.strip() == marker for line in source.splitlines())
            _require(row['signature'] in source and present,
                     '实现或验证不能删除已审核的函数签名和契约注释：' + row['id'])
        return None
    value, checksum = _artifact(root, task)
    _inventory(value, stage)
    if stage in ('pseudocode', 'function_contracts'):
        identity = lambda rows: [{key: item[key] for key in ('id', 'file', 'symbol', 'signature', 'criterion_ids')} for item in rows]
        _require(identity(value['functions']) == identity(prior[1]['document']['functions']), '框架通过后不得静默增删函数、签名或需求映射')
    if stage == 'function_contracts':
        _require([row['steps'] for row in value['functions']] == [row['steps'] for row in prior[2]['document']['functions']], '函数注释阶段不得改写已审核伪代码')
    allowed = {task['development_artifact']}
    if stage in ('scaffold', 'function_contracts'):
        allowed.update(row['file'] for row in value['functions'])
        for row in value['functions']:
            source = _read(root, row['file']).decode('utf-8')
            _require(row['signature'] in source, '真实代码骨架缺少声明的函数签名：' + row['id'])
            if stage == 'function_contracts':
                raw = _read(root, row['file'])
                marker = source_contracts.marker(raw, row['file'], row['id'], row['comment'])
                _require(marker in source_contracts.inspect_contracts(raw, row['file'])[1], '源码缺少对应函数的完整契约注释：' + row['id'])
                _require(baseline.get(row['file']) == _code(root, row['file']), '函数契约阶段只允许修改单行注释，不能提前实施业务')
    _require(set(changed) <= allowed, '当前准备阶段修改了不允许的文件：' + ', '.join(sorted(set(changed) - allowed)))
    return {'stage': stage, 'task_id': task['id'], 'input_revision': revision,
            'artifact': task['development_artifact'], 'sha256': checksum, 'document': value, 'source_policy': 2}


def accept(root, task, accepted, approvals, revision, baseline, changed, review):
    """Return an idempotent approval after actual candidate-bound acceptance."""
    _require(review.get('action') == 'accept' and review.get('task_id') == task['id']
             and review.get('input_revision') == revision and _text(review.get('candidate_id')), '只有当前 Reviewer 接收结论能批准开发阶段')
    row = submission(root, task, accepted, approvals, revision, baseline, changed)
    if row is None:
        return list(approvals)
    row['review'] = review
    existing = [entry for entry in _current(approvals, revision) if entry['stage'] == row['stage']]
    _require(not existing or existing == [row], '同一输入版本的阶段已经被另一份产物批准')
    return list(approvals) if existing else [*approvals, row]


def _arguments(host, state):
    return (host.config.cwd, host.function_tasks.current,
            {row['task']['id'] for row in host.function_tasks.accepted},
            state.get('development_approvals', []), state['input_revision'])


def prepare(host, state):
    """Capture the actual pre-Worker baseline once per assignment and revision."""
    if host.config.task_type != 'code':
        return
    root, task, accepted, approvals, revision = _arguments(host, state)
    if task.get('development_stage') == 'verification':
        validate_plan([task], accepted, approvals, revision, state.get('development_implementations', []))
    baseline = state.get('development_baseline', {})
    if (task.get('development_stage') == 'function_contracts' and baseline.get('task_id') == task['id']
            and baseline.get('input_revision') == revision):
        _require(baseline.get('source_policy') == 2, '旧函数契约基线不能自动重采，请保留候选并恢复重规划')
    source = before(root, task, accepted, approvals, revision)
    if baseline.get('task_id') != task['id'] or baseline.get('input_revision') != revision:
        from auto_monitor.workspace import file_snapshot
        state['development_baseline'] = {'task_id': task['id'], 'input_revision': revision,
                                         'source': source, 'snapshot': file_snapshot(root, ignore_dir=host.run_dir), 'source_policy': 2}


def check(host, state, review=None):
    """Use the same enforcement at submission, publication and acceptance."""
    if host.config.task_type != 'code':
        return None
    from auto_monitor.workspace import file_snapshot
    root, task, accepted, approvals, revision = _arguments(host, state)
    if task.get('development_stage') == 'verification':
        validate_plan([task], accepted, approvals, revision, state.get('development_implementations', []))
    baseline = state.get('development_baseline', {})
    snapshot = baseline.get('snapshot', state.get('source_snapshot', {}))
    actual = file_snapshot(root, ignore_dir=host.run_dir)
    changed = [str(Path(name).relative_to(root)) for name in set(snapshot) | set(actual)
               if snapshot.get(name) != actual.get(name)]
    _require(baseline.get('task_id') == task['id'] and baseline.get('input_revision') == revision,
             '缺少当前阶段的轮前基线，不能以恢复或旧报告跳过')
    if review is not None:
        return accept(root, task, accepted, approvals, revision, baseline['source'], changed, review)
    try:
        return submission(root, task, accepted, approvals, revision, baseline['source'], changed)
    except (ValueError, OSError, UnicodeError) as exc:
        raise SubmissionError(str(exc)) from exc


def context(host, state):
    return {'version': 1, 'required': host.config.task_type == 'code', 'instructions': INSTRUCTIONS,
            'stages': STAGES, 'current': (host.function_tasks.current or {}).get('development_stage'),
            'approvals': state.get('development_approvals', [])}


def implementation_receipt(task, revision, review):
    _require(task.get('development_stage') == 'implementation' and review.get('action') == 'accept'
             and review.get('task_id') == task['id'] and review.get('input_revision') == revision
             and _text(review.get('candidate_id')), '实施接收记录必须绑定当前任务、版本和 Reviewer 候选')
    return {'task_id': task['id'], 'input_revision': revision, 'spec_version': revision,
            'repository': 'main', 'candidate_id': review['candidate_id'], 'review': review}
