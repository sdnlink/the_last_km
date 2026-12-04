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


def duplicate_candidates(tasks):
    """Find exact contract overlaps for Reviewer inspection; never auto-merge."""
    from collections import defaultdict
    fields = ('objective', 'edit_files', 'verification')
    signatures = defaultdict(list)
    seen = set()
    for row in tasks:
        scope = sorted(set([row['file']] if row.get('file') else [])
                       | set(row.get('edit_files', [])) | set(row.get('test_files', []))
                       | {target['file'] for target in row.get('targets', [])})
        if not row.get('objective') or not row.get('verification') or not scope or row['id'] in seen:
            continue
        seen.add(row['id'])
        signature = []
        for field in fields:
            value = scope if field == 'edit_files' else row.get(field, '')
            if isinstance(value, list):
                # Source paths remain case sensitive on supported filesystems.
                normalized = tuple(value) if field == 'edit_files' else tuple(sorted(' '.join(str(item).casefold().split()) for item in value))
            else:
                normalized = ' '.join(str(value).casefold().split())
            signature.append(normalized)
        signatures[tuple(signature)].append(row)
    findings = []
    for rows in signatures.values():
        if len(rows) < 2:
            continue
        for index, left in enumerate(rows):
            for right in rows[index + 1:]:
                findings.append({'task_ids': [left['id'], right['id']],
                    'matching_fields': list(fields),
                    'evidence': 'objective、edit_files、verification 规范化后完全相同；请 Reviewer 核对并决定合并或说明差异。'})
    return findings
