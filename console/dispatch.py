"""Read-only paginated view of the watcher's approved function plan."""

from collections import Counter

from auto_monitor.function_plan import restore, waiting
from auto_monitor.function_tasks import FunctionTasks
from auto_monitor.function_gate import requirement_criteria
from auto_monitor.redaction import safe
from auto_monitor.plan_changes import plan_revision


def page(state, number=1, size=10, status='all', *, times=None):
    if type(number) is not int or number < 1 or type(size) is not int or not 1 <= size <= 100:
        raise ValueError('派单页码必须大于 0，每页数量必须为 1–100')
    if status not in {'all', 'accepted', 'active', 'waiting'}:
        raise ValueError('派单状态筛选无效')
    ledger = FunctionTasks(state.get('function_tasks'))
    times = times or {}
    plan = restore(state.get('function_plan'))
    enabled = bool(state.get('function_dispatch'))
    cycles = state.get('requirement_cycles') or []
    ready = bool(plan and plan['cycle'] == len(cycles) + 1)
    criteria = {}
    for module in state.get('modules') or []:
        criteria.update({f"{module['id']}:{index}":text for index, text in enumerate(module.get('acceptance', []), 1)})
    for cycle in cycles:
        criteria.update(requirement_criteria(cycle['requirements_review']))
    criteria.update(requirement_criteria(state.get('requirements_review') or {}))
    rows = [{'task':item['task'], 'status':'accepted', 'accepted_round':item['round'],
             'at':item.get('accepted_at') or times.get(('accepted', item['task']['id'], str(item['round']))),
             'time_source':item.get('accepted_at_source',''),
             'tree':item['tree'], 'evidence':item['evidence'], 'verification':item.get('verification', {})}
            for item in ledger.accepted]
    for row, item in zip(rows, ledger.accepted):
        if 'protocol_approval' in item:
            row['protocol_approval'] = item['protocol_approval']
    if ledger.current:
        rows.append({'task':ledger.current, 'status':'active', 'run_status':state.get('status'),
                     'at':times.get(('active', ledger.current['id']))})
    if ready:
        brief = state.get('requirements_review') or {}
        at = brief.get('at') if brief.get('status') == 'ready' and brief.get('cycle') == plan['cycle'] else None
        rows.extend({'task':task, 'status':'waiting', 'at':at} for task in waiting(plan, ledger))
    accepted = {item['task']['id'] for item in ledger.accepted}
    changes = []
    revalidation = {}
    for record in reversed(state.get('plan_changes') or []):
        proposal = record['proposal']
        follow_up = (proposal.get('assignment') or {}).get('id')
        if follow_up and follow_up not in accepted and record['status'] == 'applied':
            affected = set(proposal['affected_task_ids'])
            if proposal['kind'] == 'evidence_gap':
                affected.add(record['source_task_id'])
            for ident in affected & accepted:
                revalidation.setdefault(ident, []).append({
                    'task_id': follow_up, 'criterion_id': proposal['criterion_id'],
                })
        changes.append({'status': record['status'], 'summary': proposal['summary'], 'kind': proposal['kind'],
                        'source_task_id': record['source_task_id'], 'round': record['round'], 'at': record['at'],
                        'criterion_id': proposal['criterion_id'], 'reason': record['reason'], 'quote': proposal['quote'],
                        'affected_task_ids': proposal['affected_task_ids'],
                        'follow_up': follow_up, 'follow_up_accepted': follow_up in accepted})
    for index, row in enumerate(rows, 1):
        row['position'] = index
        row['criteria'] = [{'id':key, 'text':criteria.get(key, '')} for key in row['task'].get('criterion_ids', [])]
        if affected := revalidation.get(row['task']['id']):
            row['revalidation'] = affected
    counts = {key:0 for key in ('accepted', 'active', 'waiting')}
    counts.update(Counter(row['status'] for row in rows))
    counts['all'] = len(rows)
    filtered = rows if status == 'all' else [row for row in rows if row['status'] == status]
    if status == 'accepted':
        filtered.reverse()
    total = len(filtered)
    pages = max(1, (total + size - 1) // size)
    number = min(number, pages)
    start = (number - 1) * size
    review_status = (state.get('requirements_review') or {}).get('status')
    planning = ('disabled' if not enabled else 'not_generated' if not ready else
                'needs_review' if review_status in {'reviewing', 'failed', 'needs_input'}
                or state.get('pipeline_mode') != 'protocol' and state.get('planning_rejection') else 'ready')
    return safe({'items':filtered[start:start + size], 'page':number, 'pages':pages, 'page_size':size,
                 'total':total, 'start':start, 'end':min(start + size, total), 'counts':counts,
                 'filter':status, 'plan_state':planning, 'complete':ready,
                 'plan_revision': plan_revision(plan), 'dispatch_binding': state.get('dispatch_binding') or {},
                 'plan_changes': changes[:20], 'plan_change_count': len(changes),
                 'full_plan_enabled':bool(state.get('full_function_plan')),
                 'cycle':plan['cycle'] if ready else None})
