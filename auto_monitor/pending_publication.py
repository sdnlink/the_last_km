"""Resume a published assignment before activating unrelated source work."""
from copy import deepcopy

from auto_monitor.workspace import workspace_fingerprint


def snapshot(task, worker, reviewer):
    from auto_monitor.supervisor_models import RunReport
    return deepcopy({'task': task,
                     'records': RunReport('', 0, '', '', [worker, reviewer]).to_dict()['records']})


def resume(host, state, records):
    pending = state.get('pending_publication') or {}
    merge = state.get('main_merge') or {}
    # Planning may save amended future work, but source execution must not
    # replace an unfinished delivery. Explicit implementation repair is routed
    # by Reviewer, not inferred by Watcher from the business requirements.
    if (not pending or pending.get('repair_required') or state.get('merge_repair_proposal')
            or state['phase'] not in ('execute', 'checking', 'review', 'publish', 'merge_execute', 'merge_checking', 'merge_review', 'merge_publish')):
        return False
    ident, index = pending['task_id'], pending['round']
    bound = ((host.function_tasks.current or {}).get('id') == ident
             and state.get('round') == index and state.get('candidate_id') == pending['candidate_id']
             and state.get('reviewer_report') == pending['reviewer_report'])
    if (state['phase'].startswith('merge_') and bound and merge.get('task_id') == ident
            and merge.get('source_commit') == pending['source_commit']):
        return False
    history = host.git_history
    if not history or pending['source_commit'] != history.business_head['commit']:
        raise ValueError('待合并提交与任务业务 HEAD 不一致，请保留候选核对发布记录。')
    accepted = {row['task']['id'] for row in host.function_tasks.accepted}
    if ident in accepted:
        raise ValueError('待合并派单已经登记接收，发布检查点不一致。')
    task = pending.get('task') or next((row for row in (host.function_plan or {}).get('tasks', [])
                                      if row['id'] == ident), None)
    if not task and (host.function_tasks.current or {}).get('id') == ident:
        task = host.function_tasks.current
    if not task:
        raise ValueError('待合并派单缺少原合同，不能用后续派单代替。')
    if task['id'] != ident:
        raise ValueError('待合并派单的原合同编号与发布检查点不一致。')
    from auto_monitor.supervisor_checkpoint import _record_from_state
    required, originals = [], {}
    for role in ('worker', 'reviewer'):
        original = next((row for row in reversed(records) if row.index == index and row.role == role
                         and row.verdict.task_id == ident
                         and (role != 'reviewer' or row.watcher_result.get('protocol') == pending['reviewer_report'])), None)
        if original is None:
            saved = next((row for row in pending.get('records', []) if row['role'] == role), None)
            if not saved:
                raise ValueError('待合并派单缺少原 Worker/Reviewer 记录，不能重新派发冒充原审核。')
            original = _record_from_state(saved)
            required.append(original)
        if original.index != index or original.verdict.task_id != ident or original.tree != pending['candidate_id']:
            raise ValueError('待合并派单的原始记录与候选绑定不一致。')
        if role == 'reviewer' and original.watcher_result.get('protocol') != pending['reviewer_report']:
            raise ValueError('待合并派单的原审核结论与发布检查点不一致。')
        originals[role] = original
    if workspace_fingerprint(host.config.cwd, ignore_dir=host.run_dir) != pending['candidate_id']:
        raise ValueError('待合并后工作区出现新的修改，请先保留并核对当前候选，不能自动接收。')
    phase = ('merge_review' if merge.get('worker_report') else 'merge_execute') if (
        merge.get('source_commit') == pending['source_commit'] and merge.get('status') != 'merged') else 'publish'
    if phase.startswith('merge_'):
        if merge.get('task_id') != ident:
            raise ValueError('合并候选的派单编号与待发布记录不一致。')
        from auto_monitor.protocol_pipeline import _input_revision
        revision = _input_revision(host)
        if (merge.get('worker_report') or {}).get('input_revision') != revision:
            phase = 'merge_execute'
    # Validate everything before modifying the routing checkpoint. Backfill
    # old checkpoints once, so subsequent history pruning cannot lose approval.
    pending.update(snapshot(task, originals['worker'], originals['reviewer']))
    records.extend(required)
    if (state['phase'] == 'publish' and (host.function_tasks.current or {}) == task
            and state.get('round') == index and state.get('candidate_id') == pending['candidate_id']
            and state.get('reviewer_report') == pending['reviewer_report']):
        return bool(required)
    host.function_tasks.current = deepcopy(task)
    state.update(round=index, candidate_id=pending['candidate_id'], phase=phase,
                 worker_report=deepcopy(originals['worker'].watcher_result['protocol']), worker_report_round=index,
                 reviewer_report=deepcopy(pending['reviewer_report']))
    if phase.startswith('merge_'):
        state['execution_root'] = merge['execution_root']
    state.pop('captured_turn', None)
    for key in ('format_error', 'format_log', 'failed_stage', 'retry_stage', 'retry_log', 'execution_retry'):
        state.pop(key, None)
    state.update(requests=['先续接已提交派单的原分支合并，复用精确候选上的有效结果；'
                           '合并登记后再启动已保存的后续派单。'], format_attempts=0)
    host._event('pending_publication_resumed', task_id=ident, round=index, phase=state['phase'],
                commit=pending['source_commit'])
    return True
