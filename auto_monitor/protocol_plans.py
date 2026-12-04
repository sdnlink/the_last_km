"""Preserve reviewer drafts and normalize declared dependency ordering only."""
from copy import deepcopy


def draft(state, *, revision=None):
    revision = state.get('input_revision') if revision is None else revision
    values = [value for value in (state.get('plan_draft'), state.get('proposal'))
              if value and value.get('input_revision') == revision]
    if not values:
        return {}
    value = deepcopy(values[0])
    seen = {row['id'] for row in value.get('plan', [])} | set(value.get('retired_task_ids', []))
    for fallback in values[1:]:
        for row in fallback.get('plan', []):
            if row['id'] not in seen:
                value.setdefault('plan', []).append(deepcopy(row))
                seen.add(row['id'])
    return value


def remember(state, message):
    previous = draft(state)
    known = {row['id']: row for row in previous.get('plan', []) if len(row) > 1}
    value = deepcopy(message)
    # A draft is context, never an approved assignment. Expand its references
    # while the prior definition is available so a later repair can reuse it.
    value['plan'] = [deepcopy(known.get(row['id'], row)) if len(row) == 1 else row
                     for row in value['plan']]
    # A malformed/partial repair is not a decision to discard the other draft
    # contracts. Keep their definitions available until explicit retirement or
    # activation; only the submitted plan can authorize execution.
    mentioned = {row['id'] for row in value['plan']} | set(value.get('retired_task_ids', []))
    value['plan'].extend(deepcopy(row) for ident, row in known.items() if ident not in mentioned)
    state['plan_draft'] = value


def order(tasks, accepted):
    """Stable topological ordering; preserve every contract and explicit edge."""
    declared = {row['id'] for row in tasks}
    for row in tasks:
        missing = set(row['depends_on']) - accepted - declared
        if missing:
            raise ValueError(f'{row["id"]}.depends_on 包含未声明编号 {sorted(missing)}；'
                             '补齐前置派单，或引用 accepted 中的编号。')
    pending, ordered, ready = list(tasks), [], set(accepted)
    while pending:
        # Select one at a time to preserve the submitted order of otherwise
        # independent tasks, including retained assignments and delivery rows.
        row = next((row for row in pending if set(row['depends_on']) <= ready), None)
        if row is None:
            raise ValueError('派单 depends_on 存在循环依赖：' + '、'.join(row['id'] for row in pending))
        ordered.append(row)
        pending.remove(row)
        ready.add(row['id'])
    return ordered
