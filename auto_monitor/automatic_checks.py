"""Run Watcher checks preauthorized for a managed task's publication trees."""

import os
from pathlib import Path
import re
import shlex

from auto_monitor import check_git_tree, field_executors
from auto_monitor.directions import Directions
from auto_monitor.local_tests import command


CONFIG = 'approved-local-checks.json'


def publication_checks(workspace, run, module_id, tree, round_index):
    directory = os.environ.get(field_executors.ENV)
    if not directory:
        return []
    directory = Path(directory).resolve()
    if directory.is_relative_to(workspace):
        return []
    rows = Directions(directory).read(CONFIG, 128 * 1024).get('checks', [])
    if not isinstance(rows, list) or len(rows) > 100:
        raise ValueError('本地补验授权目录最多登记 100 项。')
    selected = {}
    for row in rows:
        if (not isinstance(row, dict) or set(row) - {'from_round'} != {
                'workspace', 'task_id', 'module_id', 'path', 'test_blob'}
                or any(not isinstance(value, str) or not value
                       for key, value in row.items() if key != 'from_round')
                or not re.fullmatch(r'[0-9a-f]{32}', row['task_id'])
                or not re.fullmatch(r'[0-9a-f]{40}|[0-9a-f]{64}', row['test_blob'])
                or not Path(row['workspace']).is_absolute()
                or type(row.get('from_round', 1)) is not int or row.get('from_round', 1) < 1):
            raise ValueError('本地补验授权须登记工作区、任务编号、模块、测试路径和原始 Git 对象。')
        if (row['task_id'] != run.name or row['module_id'] != module_id
                or round_index < row.get('from_round', 1) or Path(row['workspace']).resolve() != workspace):
            continue
        name = row['path']
        if name in selected:
            raise ValueError('本地补验授权重复登记测试路径。')
        selected[name] = row['test_blob']
    if not selected:
        return []
    if not tree:
        raise ValueError('已授权的本地补验需要 Watcher 候选 Git 树。')
    entries = check_git_tree.tree_entries(workspace, tree)
    checks = []
    for name, blob in selected.items():
        original = command(workspace, name)
        if not original or entries.get(name, (None, None))[1] != blob:
            raise ValueError(f'发布树中的测试 {name} 与自动授权登记不一致。')
        argv = [*shlex.split(original), '--git-tree', tree, '--test-blob', blob]
        if Path(name).suffix == '.py':
            argv.append('--show-cargo-output')
        checks.append({'check_id': 'test:' + name, 'git_tree': tree, 'command': shlex.join(argv)})
    return checks
