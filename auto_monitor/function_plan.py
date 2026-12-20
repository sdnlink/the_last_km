"""A reviewer-authored backlog; only the active assignment authorizes execution."""

import copy
import json

from auto_monitor import function_tasks


def restore(value):
    if value is None:
        return None
    if (not isinstance(value, dict) or set(value) != {'version', 'cycle', 'tasks'} or value['version'] != 1
            or type(value['cycle']) is not int or value['cycle'] < 1
            or not isinstance(value['tasks'], list) or not 1 <= len(value['tasks']) <= function_tasks.MAX_PLAN_TASKS
            or len(json.dumps(value, ensure_ascii=False).encode()) > 2 * 1024 * 1024):
        raise ValueError('Invalid saved complete function plan')
    tasks = [function_tasks.validate(item) for item in value['tasks']]
    if len({task['id'] for task in tasks}) != len(tasks):
        raise ValueError('Saved complete function plan repeats assignment IDs')
    return {**value, 'tasks': tasks}


def waiting(plan, ledger):
    if plan is None:
        return []
    claimed = {item['task']['id'] for item in ledger.accepted}
    if ledger.current:
        claimed.add(ledger.current['id'])
    return [copy.deepcopy(task) for task in plan['tasks'] if task['id'] not in claimed]
