"""Project-wide conclusion history assembled from saved results and milestone events."""

import json
import re
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path

from auto_monitor.events import CONCLUSION_EVENTS
from console.activity import json_lines, parse_time
from console.diagnostics import present_summary

EVENT_STAGES = {
    'round_concluded': ('working', 'worker', ''),
    'requirements_reviewed': ('refining_requirements', 'reviewer', '需求梳理已结束。'),
    'requirement_coverage_reviewed': ('refining_requirements', 'reviewer', '已复核需求覆盖范围。'),
    'acceptance_checks_concluded': ('validating', 'watcher', ''),
    'approved_local_commit': ('publishing', 'watcher', '已保存审核通过的提交。'),
    'function_accepted': ('publishing', 'watcher', 'Watcher 已登记派单验收。'),
    'protocol_assignment_accepted': ('publishing', 'watcher', 'Watcher 已登记派单验收。'),
    'run_finished': ('closing_agents', 'watcher', '已保存本次运行结论。'),
    'referee_decision': ('refereeing', 'referee', '已安排恢复路径。'),
    'referee_rejected': ('refereeing', 'referee', '恢复决策未通过执行校验。'),
}

HANDOFF_STATUS = {('worker', 'done'): 'candidate_submitted', ('reviewer', 'accepted'): 'review_passed'}


def milestone_events(run: Path):
    for name in ('events.previous.jsonl', 'events.jsonl'):
        yield from (row for row in json_lines(run / name)
                    if row.get('event') in CONCLUSION_EVENTS or row.get('event') == 'reviewer_usage')
    path = run / 'milestones.jsonl'
    try:
        if not path.is_symlink():
            with path.open('rb') as stream:
                for line in stream:
                    try:
                        row = json.loads(line)
                    except (ValueError, UnicodeError):
                        continue
                    if isinstance(row, dict) and row.get('event') in CONCLUSION_EVENTS:
                        yield row
    except OSError:
        pass


def _coverage_summary(run, receipt):
    if not re.fullmatch(r'\d+-requirement-coverage\.json', receipt or ''):
        return ''
    path = run / receipt
    try:
        if not path.is_symlink() and path.stat().st_size <= 512 * 1024:
            result = json.loads(path.read_bytes())
            return result.get('summary', '') if isinstance(result, dict) else ''
    except (OSError, ValueError):
        pass
    return ''


def _round_log_time(run, output_path, role, index):
    name = Path(output_path or '').name
    if not str(index).isdecimal() or not re.fullmatch(r'\d+-' + role + r'(?:-[a-z0-9-]+)?\.log', name):
        return ''
    path = run / name
    try:
        if not path.is_symlink() and path.is_file():
            return datetime.fromtimestamp(path.stat().st_mtime, timezone.utc).isoformat()
    except (OSError, OverflowError, ValueError):
        pass
    return ''


def stage_history(run, state, conclusions, acceptance, *, events=None):
    stages = defaultdict(list)

    def add(stage, role, summary, *, round=None, cycle=None, status='', at='', commit='', checks=None,
            task_id='', tree='', checks_digest=''):
        stages[stage].append({'role': role, 'summary': present_summary(summary), 'round': round, 'cycle': cycle,
                              'status': status, 'at': at, 'commit': commit, 'checks': checks, 'task_id': task_id,
                              'tree': tree, 'checks_digest': checks_digest})

    rows = {(row.get('at'), row['event'], row.get('role'), row.get('round')): row
            for row in (milestone_events(run) if events is None else events)}
    events = [row for row in rows.values() if row['event'] in EVENT_STAGES]
    reviewer_times = defaultdict(list)
    for row in rows.values():
        if row['event'] == 'reviewer_usage' and parse_time(row.get('at')):
            reviewer_times[str(row.get('round'))].append(row['at'])

    def review_time(index):
        times = reviewer_times.get(str(index), [])
        return times[0] if len(times) == 1 else ''
    recorded_checks = {(row.get('round'), row.get('passed'), row.get('total'), row.get('status'))
                       for row in events if row['event'] == 'acceptance_checks_concluded'}
    saved_commits = {row.get('commit') for row in events if row['event'] == 'approved_local_commit'}
    saved_cycles = {str(row['cycle']) for row in events if row['event'] == 'requirements_reviewed'
                    and row.get('cycle')}
    briefs = [cycle.get('requirements_review') for cycle in (state.get('requirement_cycles') or [])]
    briefs.append(state.get('requirements_review'))
    for brief in briefs:
        if brief and brief.get('summary') and str(brief.get('cycle')) not in saved_cycles:
            add('refining_requirements', 'reviewer', brief['summary'], cycle=brief.get('cycle'),
                status=brief.get('status', ''), at=brief.get('at', ''))

    records = state.get('rounds')
    if not isinstance(records, list):
        records = state.get('records') or []
    log_sources = defaultdict(list)
    for record in records:
        log_sources[(record.get('role'), record.get('index'))].append(record.get('output_path'))
    check_rounds = set()
    recorded_rounds = {(item['role'], str(item.get('index'))) for item in conclusions}

    def check_result(index, receipt, task_id=''):
        checks = receipt.get('checks') or []
        if not checks:
            return
        passed = sum(check.get('status') == 'passed' for check in checks)
        check_rounds.add(str(index))
        status = 'passed' if receipt.get('passed', receipt.get('complete')) else 'failed'
        if (str(index), str(passed), str(len(checks)), status) in recorded_checks:
            return
        add('validating', 'watcher', '', round=index, task_id=task_id,
            status=status, at=max((check.get('at') or '' for check in checks), default=''),
            tree=receipt.get('context', {}).get('tree', receipt.get('tree', '')), checks_digest=receipt.get('digest', ''),
            checks={'passed': passed, 'total': len(checks), 'source_changed': bool(receipt.get('source_changed'))})

    for item in conclusions:
        if item.get('summary'):
            stage = 'working' if item['role'] == 'worker' else 'reviewing'
            role, index = item['role'], item.get('index')
            at = item.get('concluded_at') or ''
            paths = log_sources.get((role, index), [])
            if not at and len(paths) == 1:
                at = _round_log_time(run, paths[0], role, index)
                if not at and role == 'reviewer':
                    at = review_time(index)
            if at and not item.get('concluded_at'):
                item['concluded_at'] = at
            status = HANDOFF_STATUS.get((role, item.get('task_status')), item.get('status'))
            add(stage, item['role'], item['summary'], round=item.get('index'), status=status,
                task_id=item.get('task_id'), tree=item.get('tree', ''), at=at)
        checkpoint = item.get('git_checkpoint') or {}
        business = checkpoint.get('business_commit') or {}
        commit = business.get('commit')
        if commit and commit not in saved_commits:
            saved_commits.add(commit)
            add('publishing', 'watcher', '已保存审核通过的业务提交。', round=item.get('index'),
                commit=commit, task_id=item.get('task_id'))
    last_business = (state.get('git_history') or {}).get('last_business_commit') or {}
    if last_business.get('commit') and last_business['commit'] not in saved_commits:
        add('publishing', 'watcher', '已保存审核通过的业务提交。', round=last_business.get('round'),
            commit=last_business['commit'])
    for item in records:
        receipt = (item.get('watcher_result') or {}).get('candidate_checks')
        if receipt:
            check_result(item.get('index'), receipt, item.get('task_id'))
    if acceptance.get('complete') and str(acceptance.get('round')) not in check_rounds and not any(
            row['event'] == 'acceptance_checks_concluded' and row.get('round') == str(acceptance.get('round'))
            for row in events):
        check_result(acceptance.get('round'), acceptance)

    for row in events:
        name = row['event']
        stage, role, fallback = EVENT_STAGES[name]
        if name == 'requirements_reviewed' and not row.get('summary'):
            # Older event lines have status only. The saved brief above carries the conclusion.
            continue
        if name == 'round_concluded':
            role = row.get('role')
            if role not in {'worker', 'reviewer'} or (role, str(row.get('round'))) in recorded_rounds:
                continue
            stage = 'working' if role == 'worker' else 'reviewing'
            if role == 'reviewer' and row.get('watcher_status') == 'rejected':
                row = {**row, 'summary': 'watcher 未接受本轮审计更新，请核对系统处理结果。'}
        checks = None
        if name == 'acceptance_checks_concluded':
            checks = {'passed': row.get('passed'), 'total': row.get('total'),
                      'source_changed': row.get('source_changed') == 'True'}
        summary = row.get('summary') or row.get('reason')
        if not summary and name == 'requirement_coverage_reviewed':
            summary = _coverage_summary(run, row.get('receipt'))
        at = row.get('at')
        status = row.get('status') or {
            'referee_rejected': 'rejected', 'function_accepted': 'delivery_accepted',
            'protocol_assignment_accepted':'delivery_accepted'}.get(name, '')
        if name == 'round_concluded':
            # An older row's event time reflects pruning, after the conclusion.
            at = row.get('concluded_at') or (review_time(row.get('round')) if role == 'reviewer' else '')
            status = HANDOFF_STATUS.get((role, row.get('task_status')), status)
        add(stage, role, summary or fallback, round=row.get('round'),
            cycle=row.get('cycle'), status=status,
            at=at, commit=row.get('commit'), checks=checks, task_id=row.get('task_id'),
            tree=row.get('tree'), checks_digest=row.get('checks_digest'))
    if not stages['closing_agents'] and state.get('summary') and state.get('stop_reason'):
        add('closing_agents', 'watcher', state['summary'], status=state.get('status'), at=state.get('updated_at'))
    decision = (state.get('referee') or {}).get('decision') or {}
    if not stages['refereeing'] and decision.get('summary'):
        add('refereeing', 'referee', decision['summary'])
    oldest = datetime.min.replace(tzinfo=timezone.utc)
    for items in stages.values():
        items.sort(key=lambda item: parse_time(item['at']) or oldest, reverse=True)
    return dict(stages)


def dispatch_times(events):
    times = {}
    for row in events:
        kind, at = row['event'], row.get('at')
        if not parse_time(at):
            continue
        if kind in ('function_accepted','protocol_assignment_accepted'):
            at=row.get('accepted_at') if parse_time(row.get('accepted_at')) else at
            key = ('accepted', row.get('task_id'), str(row.get('round')))
            if key not in times or parse_time(at)<parse_time(times[key]):
                times[key]=at
            continue
        elif kind == 'function_assigned':
            key = ('active', row.get('task_id'))
        elif kind == 'requirements_reviewed':
            key = ('review', row.get('cycle'), row.get('status'), row.get('summary', ''))
        else:
            continue
        if at > times.get(key, ''):
            times[key] = at
    return times
