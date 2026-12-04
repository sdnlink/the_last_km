"""Persist mechanical review-loop counters; only Referee chooses recovery."""
from datetime import datetime, timezone

from auto_monitor.candidate_checks import digest

LIMIT = 10
IDENTICAL_LIMIT = 3
PLANNING_LIMIT = 3


def _key(host, stage, task_id):
    category = 'planning' if stage in ('plan', 'coverage') else stage
    return digest([len(host.requirement_cycles), category, '' if category == 'planning' else task_id])


def observe(host, state, stage, message=None, *, error='', log=''):
    if stage not in ('plan', 'coverage', 'review', 'merge_review'):
        return
    task_id = (host.function_tasks.current or {}).get('id', '')
    key = _key(host, stage, task_id)
    ledger = state.setdefault('review_guard', {'version': 1, 'entries': {}})
    if message and message['action'] == 'accept' and not error:
        ledger['entries'].pop(key, None)
        return
    rejected = bool(error) or bool(message and message['action'] in ('revise', 'dispatch'))
    if not rejected or stage == 'plan' and not error:
        return
    entry = ledger['entries'].setdefault(key, {'task_id': task_id, 'stage': stage,
        'total': 0, 'since_arbitration': 0, 'identical': 0, 'arbitrations': 0, 'history': []})
    configured = getattr(getattr(host, 'config', None), 'quality_policy', {}).get('review_limits', {})
    limits = entry.setdefault('limits', {'total': configured.get('total', LIMIT),
        'same_candidate': configured.get('same_candidate', IDENTICAL_LIMIT),
        'planning': configured.get('planning', PLANNING_LIMIT)})
    candidate = ((state.get('main_merge') or {}).get('candidate_id', '')
                 if stage == 'merge_review' else state.get('candidate_id', ''))
    requests = (message or {}).get('requests', [])
    progress = (message or {}).get('progress') or {}
    substantive = not error and progress.get('kind') in ('code', 'evidence')
    if progress and not error:
        issue = progress['issue_key']
        entry['issue_no_progress'] = (entry.get('issue_no_progress', 0)+1
            if entry.get('issue_key') == issue else 1) if not substantive else 0
        entry['issue_key'] = issue
    if substantive or not progress and entry.get('last_candidate') not in (None, candidate):
        entry['progress_generation'] = entry.get('progress_generation', 0)+1
    signature = digest([stage, candidate, error, sorted(requests)])
    if stage in ('review', 'merge_review') and not error:
        entry['same_candidate'] = (entry.get('same_candidate', 0)+1 if entry.get('last_candidate') == candidate else 1) if not substantive else 0
        entry['last_candidate'] = candidate
    entry['identical'] = (entry['identical']+1 if entry.get('signature') == signature else 1) if not substantive else 0
    entry.update(signature=signature, stage=stage, total=entry['total'] + 1,
                 since_arbitration=entry['since_arbitration'] + 1)
    row = {'at': datetime.now(timezone.utc).isoformat(), 'stage': stage,
           'round': state.get('round'), 'candidate_id': candidate, 'log': log,
           'summary': error or (message or {}).get('summary', ''), 'requests': requests, 'progress': progress}
    entry['history'] = [*entry['history'], row][-11:]
    reason = (f'同一派单未通过审查超过 {limits["total"]} 次' if entry['since_arbitration'] > limits['total'] else
              f'同一问题连续 {limits["same_candidate"]} 次没有实质进展' if not error and entry.get('issue_no_progress',0) >= limits['same_candidate'] else
              f'规划与覆盖审查连续 {limits["planning"]} 次未收敛' if not error and stage in ('plan', 'coverage') and entry['since_arbitration'] >= limits['planning'] else
              f'同一候选连续 {limits["same_candidate"]} 次收到相同问题' if not error and entry['identical'] >= limits['same_candidate'] else
              f'同一候选连续 {limits["same_candidate"]} 次未通过审查，请裁判核对实现、证据及派单范围' if not error and entry.get('same_candidate', 0) >= limits['same_candidate'] else '')
    if reason:
        state['review_arbitration_pending'] = {'key': key, 'reason': reason}


def activate(host, state):
    pending = state.pop('review_arbitration_pending', None)
    if not pending:
        return False
    entry = state['review_guard']['entries'][pending['key']]
    state['review_arbitration'] = {**pending, **entry,
        'history': list(entry['history']), 'resume_phase': state['phase'],
        'status': 'requested', 'at': datetime.now(timezone.utc).isoformat(),
        'limit': entry.get('limits', {}).get('total', LIMIT),
        'identical_limit': entry.get('limits', {}).get('same_candidate', IDENTICAL_LIMIT)}
    state.update(phase='recover', failed_stage=entry['stage'], error=pending['reason'])
    state.pop('format_error', None)
    state.pop('format_log', None)
    state['format_attempts'] = 0
    # An automatic arbitration is an independent recovery session even when
    # ordinary optional Referee recovery is disabled. Existing model and budget
    # settings apply; it grants no new execution permissions or acceptance.
    host._event('review_arbitration_requested', task_id=entry['task_id'],
                stage=entry['stage'], count=entry['since_arbitration'], reason=pending['reason'])
    return True


def resolve(state, message):
    arbitration = state.get('review_arbitration') or {}
    if arbitration.get('status') != 'requested':
        return
    if message['action'] != 'wait' and not any(text.strip() for text in message['requests']):
        raise ValueError('重复审查仲裁须在 requests 给出具体责任角色、最小操作和应返回的证据。')
    entry = state['review_guard']['entries'][arbitration['key']]
    path = [message['action'], entry.get('progress_generation', 0)]
    if (arbitration.get('stage') == 'merge_review' and entry['arbitrations'] >= 1
            and entry.get('arbitrated_candidate') == (entry.get('last_candidate') or arbitration.get('candidate_id'))
            and message['action'] in ('retry_worker', 'retry_reviewer')):
        raise ValueError('同一合并候选仲裁重试后仍失败，不能再次返回只读验证循环；请 replan 安排有权限的实现修复，或说明确切 wait 条件。')
    if message['action'] in ('retry_worker','retry_reviewer') and path in entry.get('recovery_paths', []):
        raise ValueError('同一上下文没有实质进展，不能重复相同裁判路径；请修订派单或给出确切等待条件。')
    entry['arbitrated_candidate'] = entry.get('last_candidate') or arbitration.get('candidate_id')
    entry['recovery_paths'] = [*entry.get('recovery_paths', []), path][-12:]
    entry['issue_no_progress'] = 0
    entry.update(since_arbitration=0, identical=0, same_candidate=0, signature='', arbitrations=entry['arbitrations'] + 1)
    arbitration.update(status='decided', action=message['action'], summary=message['summary'],
                       decided_at=datetime.now(timezone.utc).isoformat())


def planning_activated(host, state):
    ledger = state.get('review_guard', {}).get('entries', {})
    ledger.pop(_key(host, 'plan', ''), None)
