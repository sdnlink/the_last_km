"""Recover acceptance timestamps only from matching recorded evidence."""
from copy import deepcopy
from datetime import datetime
import json
from pathlib import Path

ACCEPTANCE_EVENTS = {'function_accepted','protocol_assignment_accepted'}
SOURCES = {'recorded','acceptance_event','reviewer_report'}


def parse(value):
    if not isinstance(value,str):
        return None
    try:
        stamp=datetime.fromisoformat(value.replace('Z','+00:00'))
        return stamp if stamp.tzinfo is not None else None
    except ValueError:
        return None


def events(run):
    for name in ('milestones.jsonl','events.previous.jsonl','events.jsonl'):
        path=Path(run)/name
        if path.is_symlink():
            continue
        try:
            with path.open(encoding='utf-8') as stream:
                for line in stream:
                    try:
                        row=json.loads(line)
                    except (ValueError,UnicodeError):
                        continue
                    if isinstance(row,dict):
                        yield row
        except (OSError,UnicodeError):
            continue


def fill(run,state,*,recorded_events=None):
    """Enrich owned checkpoint/view data; do not write files or invent times."""
    ledger=state.get('function_tasks') or {}
    accepted=ledger.get('accepted') or []
    if not accepted or all(parse(row.get('accepted_at')) for row in accepted):
        return 0
    rows=list(events(run) if recorded_events is None else recorded_events)
    saved_rounds=state.get('rounds')
    # Finished console snapshots expose the report's round count here.
    records=list(saved_rounds) if isinstance(saved_rounds,list) else []
    records.extend(row for row in rows if row.get('event')=='round_concluded')
    accepted=deepcopy(accepted);changed=0
    history=state.get('git_history') or {}
    directory=Path(history.get('directory') or '/missing-acceptance-history')
    cwd=Path(state.get('cwd') or '/missing-acceptance-project')
    audit_allowed=any(directory.is_relative_to(cwd/name/'history')
                      for name in ('.auto-monitor','.auto-moniter'))
    for item in accepted:
        if parse(item.get('accepted_at')):
            continue
        ident=item['task']['id'];index=item['round'];tree=item['tree']
        matching=[row for row in rows if row.get('event') in ACCEPTANCE_EVENTS
            and row.get('task_id')==ident and str(row.get('round'))==str(index)
            and (not row.get('tree') or row['tree']==tree)
            and parse(row.get('accepted_at') or row.get('at'))]
        if matching:
            at=min((row.get('accepted_at') or row['at'] for row in matching),key=parse)
            source='acceptance_event'
        else:
            candidates=[row for row in records if row.get('role')=='reviewer'
                and row.get('task_id')==ident and str(row.get('index',row.get('round')))==str(index)
                and row.get('tree')==tree and row.get('task_status')=='accepted'
                and parse(row.get('concluded_at'))]
            if not candidates and audit_allowed and type(index) is int:
                path=directory/f'{index:03d}-reviewer.json'
                try:
                    if not path.is_symlink() and path.stat().st_size<=4*1024*1024:
                        record=json.loads(path.read_text()).get('result') or {}
                        if (record.get('task_id')==ident and record.get('index')==index
                                and record.get('tree')==tree and record.get('task_status')=='accepted'
                                and parse(record.get('concluded_at'))):
                            candidates.append(record)
                except (OSError,ValueError,TypeError):
                    pass
            if not candidates:
                continue
            at=max((row['concluded_at'] for row in candidates),key=parse)
            source='reviewer_report'
        item.update(accepted_at=at,accepted_at_source=source)
        changed+=1
    state['function_tasks']={**ledger,'accepted':accepted}
    return changed
