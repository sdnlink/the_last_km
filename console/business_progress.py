"""Read-only business delivery projection from accepted assignments and evidence."""


def project(state):
    ledger = state.get('function_tasks') or {}
    accepted = {row['task']['id']:row for row in ledger.get('accepted', []) if row.get('task')}
    planned = (state.get('function_plan') or {}).get('tasks', [])
    current = ledger.get('current') or {}
    definitions = {key:row['task'] for key,row in accepted.items()}
    definitions.update({row['id']:row for row in planned})
    if current:
        definitions[current['id']] = current
    records = state.get('rounds', [])
    if not isinstance(records, list):
        records = state.get('records') or []
    output = []
    for ident, task in definitions.items():
        delivery = accepted.get(ident)
        matches = [row for row in records if (row.get('watcher_result', {}).get('protocol') or {}).get('task_id') == ident]
        checks, commits = [], []
        for row in matches:
            if delivery and (row.get('index') != delivery.get('round') or row.get('tree') != delivery.get('tree')):
                continue
            report = row.get('watcher_result', {}).get('protocol', {})
            checks.extend(report.get('execution_results', []))
            commit = (row.get('git_checkpoint', {}).get('business_commit') or {}).get('commit')
            if commit and commit not in commits:
                commits.append(commit)
        evidence = delivery.get('evidence', []) if delivery else []
        # Show the latest result for each operation; full historical attempts
        # remain available in task conclusions and raw logs.
        checks = list({row.get('check_id'):row for row in checks}.values())
        # Acceptance is necessary, but not sufficient to claim verified code
        # delivery: a real business commit and passed operation must accompany it.
        covered = {row.get('check_id') for row in checks}
        usable = bool(delivery and commits and evidence and checks
            and set(task.get('check_ids', [])) <= covered and all(
                row.get('status') == 'passed' and row.get('exit_code') == 0 for row in checks))
        status = 'available' if usable else 'partial' if delivery or matches else 'unimplemented'
        output.append({'id':ident, 'title':task.get('objective', ident), 'status':status,
            'accepted_at':delivery.get('accepted_at') if delivery else None,
            'commits':commits, 'evidence':evidence,
            'checks':[{key:row.get(key) for key in ('check_id','command','status','exit_code','artifacts')} for row in checks],
            'current':current.get('id') == ident})
    return output
