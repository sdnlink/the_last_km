"""Validate recorded assignment prerequisite fields without executing them."""
import re
from pathlib import Path

_CHECK = re.compile(r'check:[1-9][0-9]{0,3}')


_OID = re.compile(r'[a-f0-9]{40}|[a-f0-9]{64}')


SCHEMA = {'type': 'object', 'additionalProperties': False, 'properties': {
    'workspace': {'type': 'string', 'enum': ['task_workspace', 'project_worktree']},
    'tests': {'type': 'array', 'maxItems': 20, 'items': {'type': 'object', 'additionalProperties': False,
        'properties': {key: {'type': 'string'} for key in ('check_id', 'path', 'blob')},
        'required': ['check_id', 'path', 'blob']}},
}, 'required': ['workspace', 'tests']}


def validate(value, task):
    if (not isinstance(value, dict) or set(value) != {'workspace', 'tests'}
            or value['workspace'] not in ('task_workspace', 'project_worktree')
            or not isinstance(value['tests'], list) or len(value['tests']) > 20):
        raise ValueError('派前条件须指定工作区类型和已获准的发布树专项。')
    seen = set()
    for row in value['tests']:
        if (not isinstance(row, dict) or set(row) != {'check_id', 'path', 'blob'}
                or any(not isinstance(item, str) or not item or len(item) > 512 or '\0' in item for item in row.values())
                or not _CHECK.fullmatch(row['check_id']) or row['check_id'] in seen
                or row['check_id'] not in task.get('publication_check_ids', []) or not _OID.fullmatch(row['blob'])):
            raise ValueError('派前专项须引用当前派单互不重复的固定发布树检查及原测试对象。')
        path = Path(row['path'])
        if path.is_absolute() or str(path) != row['path'] or '..' in path.parts or not path.parts:
            raise ValueError('派前专项须使用项目内的测试文件路径。')
        seen.add(row['check_id'])
