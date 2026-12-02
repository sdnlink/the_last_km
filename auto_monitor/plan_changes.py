"""Validate small, attributable changes to a saved dispatch plan."""

from copy import deepcopy
import json
import re

from auto_monitor import candidate_checks, function_tasks

KINDS = {'coverage_gap', 'evidence_gap', 'dependency', 'scope_change', 'discovered_requirement'}
FIELDS = {'kind', 'base_revision', 'summary', 'criterion_id', 'source_id', 'quote',
          'affected_task_ids', 'assignment', 'prerequisite_id'}
DISCOVERY_FIELDS = {'observed', 'evidence_log', 'expected'}
MAX_PROPOSALS = 8
MAX_HISTORY = 128
STATUSES = {'pending', 'applied', 'rejected', 'stale', 'needs_referee', 'awaiting_user', 'queued'}


def valid(items):
    return (isinstance(items, list) and len(items) <= MAX_PROPOSALS and all(
        isinstance(row, dict) and FIELDS <= row.keys() <= FIELDS | DISCOVERY_FIELDS
        and isinstance(row['kind'], str) and row['kind'] in KINDS
        and all(isinstance(row.get(key, ''), str) and len(row.get(key, '')) <= 1000 and '\0' not in row.get(key, '')
                for key in DISCOVERY_FIELDS)
        and all(isinstance(row[key], str) and len(row[key]) <= 1000 and '\0' not in row[key]
                for key in FIELDS - {'assignment', 'affected_task_ids'})
        and re.fullmatch(r'[a-f0-9]{64}', row['base_revision'])
        and row['summary'].strip() and isinstance(row['affected_task_ids'], list)
        and len(row['affected_task_ids']) <= 20
        and all(function_tasks.identifier(ident) for ident in row['affected_task_ids'])
        and len(set(row['affected_task_ids'])) == len(row['affected_task_ids'])
        and (row['assignment'] is None or isinstance(row['assignment'], dict)
             and len(json.dumps(row['assignment'], ensure_ascii=False).encode('utf-8', 'surrogatepass')) <= 16_000)
        for row in items))


def restore(rows):
    if (not isinstance(rows, list) or len(rows) > MAX_HISTORY
            or any(not isinstance(row, dict) or not valid([row.get('proposal')])
                   or row.get('status') not in STATUSES or not isinstance(row.get('id'), str)
                   or type(row.get('cycle')) is not int or not isinstance(row.get('source_task_id'), str)
                   or type(row.get('round')) is not int or not isinstance(row.get('binding'), dict)
                   or 'required_for_final' in row and type(row['required_for_final']) is not bool
                   or not isinstance(row.get('at'), str) or not isinstance(row.get('reason'), str)
                   for row in rows)):
        raise ValueError('保存的需求变更记录格式有误。')
    return deepcopy(rows)


def plan_revision(plan):
    return candidate_checks.digest(plan) if plan else ''
