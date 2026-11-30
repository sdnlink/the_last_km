"""Verify machine-readable dispatch prerequisites before a Worker can write."""

from pathlib import Path
import re
import subprocess

from auto_monitor import candidate_checks, check_git_tree
from auto_monitor.directions import Directions

FILE = 'dispatch-preflight-wait.json'
REGISTERED_FILE = 'dispatch-preconditions.json'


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


def _git(root, *args):
    return subprocess.check_output(['git', '--no-replace-objects', '-C', str(root), *args],
                                   stderr=subprocess.DEVNULL, timeout=15).decode().strip()


def requirements_for(task, run):
    from auto_monitor.function_tasks import identity

    if not task or task.get('kind') == 'verification':
        return []
    declared = task.get('dispatch_requirements')
    registered = Directions(run).read(REGISTERED_FILE).get(task['id']) or {}
    if registered and registered.get('task_identity') == candidate_checks.digest(identity(task)):
        value = registered['requirements']
        validate(value, task)
        return [declared, value] if declared else [value]
    return [declared] if declared else []


def problems(task, root, run, checks, *, project=None):
    requirements = requirements_for(task, run)
    if not requirements:
        return []
    from auto_monitor.project_workspace import ProjectWorkspace, contains
    from auto_monitor.function_tasks import writable_files

    errors = []
    if any(item['workspace'] == 'project_worktree' for item in requirements):
        try:
            approved = project or ProjectWorkspace.open(root, run)
            if (not approved or approved.scope and any(not contains(approved.scope, name)
                                                      for name in writable_files(task))):
                raise ValueError('工作区未覆盖派单范围。')
        except (OSError, ValueError, subprocess.SubprocessError):
            errors.append('尚未登记覆盖本派单写入范围的独立 Git 工作区。')
    tests = [row for item in requirements for row in item['tests']]
    if not tests:
        return errors
    try:
        git_root = Path(_git(root, 'rev-parse', '--show-toplevel')).resolve()
        prefix = Path(root).relative_to(git_root)
    except (OSError, ValueError, subprocess.SubprocessError):
        return [*errors, '尚未取得可绑定发布树检查的 Git 基线。']
    for row in tests:
        index = int(row['check_id'].split(':')[1]) - 1
        command = checks[index] if index < len(checks) else ''
        args = check_git_tree.registered_runner(root, command) if command else None
        path = root / row['path']
        try:
            if (not args or args.path != row['path'] or args.test_blob not in (None, row['blob'])
                    or args.setup_revision is not None or path.resolve() != path
                    or _git(git_root, 'rev-parse', 'HEAD:' + (prefix / row['path']).as_posix()) != row['blob']
                    or _git(root, 'hash-object', '--no-filters', '--', row['path']) != row['blob']):
                raise ValueError('测试对象或执行入口不一致。')
        except (OSError, RuntimeError, ValueError, subprocess.SubprocessError):
            errors.append(f'{row["check_id"]} 尚未绑定 {row["path"]} 及原测试对象 {row["blob"]}。')
    return list(dict.fromkeys(errors))


def binding(task, directions):
    return candidate_checks.digest([task, list(directions)])


def waiting(run, state):
    """Match the exact unfinished assignment, allowing its inputs to be repaired."""
    task = (state.get('function_tasks') or {}).get('current') or {}
    directions = Directions(run)
    record = directions.read(FILE)
    return (state.get('status') == 'action_required' and bool(requirements_for(task, run))
            and record.get('binding') == binding(task, [row['id'] for row in directions.messages()])
            and record.get('summary') == state.get('summary'))
