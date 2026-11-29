"""Provision one isolated observation task from an explicitly approved template."""

from pathlib import Path
import shlex
import subprocess
from tempfile import TemporaryDirectory

from auto_moniter import candidate_checks, check_git_tree
from auto_moniter.directions import Directions
from auto_moniter.locking import workspaces_overlap
from auto_moniter.paths import state_root
from console.settings import DEFAULTS


def _git(root, *args):
    return subprocess.check_output(['git', '--no-replace-objects', '-C', str(root), *args],
                                   stderr=subprocess.STDOUT, timeout=60).decode().strip()


def _checks(source, target, commands):
    result = []
    for command in commands:
        if command == 'git diff --check':
            result.append(command)
            continue
        args = check_git_tree.registered_runner(source, command)
        if (not args or args.git_tree or any(Path(name).is_absolute() or '..' in Path(name).parts
                for name in (args.path, args.manifest) if name)):
            raise ValueError('复用模板的执行检查须使用未绑定其他候选的本地测试入口。')
        parts = shlex.split(command)
        for index, token in enumerate(parts[2:], 2):
            if token == '--project':
                parts[index + 1] = str(target)
                break
            if token.startswith('--project='):
                parts[index] = '--project=' + str(target)
                break
        rebound = shlex.join(parts)
        if not check_git_tree.registered_runner(target, rebound):
            raise ValueError('模板检查入口无法绑定到新建补验工作区。')
        result.append(rebound)
    if not any(command != 'git diff --check' for command in result):
        raise ValueError('复用模板至少需要一项本地验收测试。')
    return result


def template_identity(parent, handoff, item, entry):
    origin = {'task': entry['task_id'], 'tree': entry['template_tree'], 'parent': parent['id'],
              'handoff': handoff['revision'], 'binding': handoff['binding'], 'item': item['id'],
              'capability': entry['capability'], 'resource': entry['resource']}
    return candidate_checks.digest(origin)[:32], origin


def candidate_input(parent, handoff, child):
    binding = handoff['binding']
    run = Path(parent['run_dir'])
    state = Directions(run).read('state.json', 32 * 1024 * 1024)
    worker = next((row for row in reversed(state.get('rounds', [])) if row.get('role') == 'worker'
                   and row.get('index') == binding['round'] and row.get('tree') == binding['tree']), {})
    receipt = worker.get('watcher_result', {}).get('candidate_checks') or {}
    context = receipt.get('context') or {}
    task = context.get('task')
    if (not receipt.get('passed') or receipt.get('digest') != binding['checks_digest']
            or not task or candidate_checks.digest(task) != binding['task_sha256']
            or not candidate_checks.valid(receipt, run, context)):
        raise ValueError('原派单的候选或检查回执已变化，暂不能启动补验任务。')
    return {'workspace': str(Path(parent['cwd']).resolve()), 'assignment': task,
            'publication_tree': context.get('publication_tree', ''), 'template_tree': child['evidence_template']['tree']}


def verify_workspace(cwd, tree):
    if (cwd.resolve() != cwd or Path(_git(cwd, 'rev-parse', '--show-toplevel')).resolve() != cwd
            or _git(cwd, 'rev-parse', 'HEAD^{tree}') != tree
            or _git(cwd, 'status', '--porcelain', '--untracked-files=all', '--ignored')):
        raise ValueError('补验工作区已变化，请核对已保存的执行目录。')


def provision(store, parent, ident, origin, item):
    """Use the approved tree and original task limits for every new receipt."""
    from console.tasks import timestamp

    existing = store._catalog().get(ident)
    if existing:
        if existing.get('evidence_template') != origin:
            raise ValueError('补验任务已绑定其他模板或候选。')
        return existing
    template = store._get(origin['task'])
    source = Path(template['cwd']).resolve()
    tree = origin['tree']
    if (not template.get('managed') or template['id'] == parent['id']
            or template.get('task_type', 'code') != 'code' or template.get('workflow') != 'review-first'
            or template.get('verification_mode') != 'executable' or template.get('parallel_project')
            or template.get('task_dependencies') or template.get('modules') or template.get('acceptance_plan')
            or template.get('evidence_template')
            or template.get('function_dispatch') or template.get('full_function_plan')
            or template.get('worker_isolation') != 'strict' or template.get('review_isolation') != 'strict'
            or 'paseo' in (template.get('provider'), template.get('reviewer'))
            or workspaces_overlap(Path(parent['cwd']), source)
            or Path(_git(source, 'rev-parse', '--show-toplevel')).resolve() != source):
        raise ValueError('复用模板须为独立工作区中登记的本地代码任务，并启用 Worker 和 Reviewer 隔离。')
    directory = store.data_dir / 'evidence-workspaces'
    if workspaces_overlap(Path(parent['cwd']), directory):
        directory = state_root() / 'evidence-workspaces' / candidate_checks.digest(str(store.data_dir))[:20]
    target, run = directory / ident, store.runs_dir / ident
    if directory.resolve() != directory or workspaces_overlap(Path(parent['cwd']), target):
        raise ValueError('补验工作区须位于原项目目录之外。')
    checks = _checks(source, target, template.get('checks', []))
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    if not target.exists() and not target.is_symlink():
        with TemporaryDirectory(prefix='.evidence-', dir=directory) as temporary:
            scratch = Path(temporary) / 'work'
            scratch.mkdir(mode=0o700)
            entries = check_git_tree.tree_entries(source, tree)
            if any('.git' in {part.casefold() for part in Path(name).parts} for name in entries):
                raise ValueError('执行模板不可包含 Git 工作区元数据。')
            check_git_tree.materialize(source, tree, scratch, entries)
            _git(scratch, 'init', '-q', *(['--object-format=sha256'] if len(tree) == 64 else []))
            _git(scratch, 'add', '-f', '--all', '--', '.')
            if _git(scratch, 'write-tree') != tree:
                raise ValueError('复用工作区内容与批准模板不一致。')
            _git(scratch, '-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false',
                 '-c', 'user.name=Auto Monitor', '-c', 'user.email=auto-monitor@localhost',
                 'commit', '-qm', '保存补验工作区的批准模板')
            scratch.rename(target)
    verify_workspace(target, tree)
    keys = {*DEFAULTS, 'provider', 'reviewer', 'workflow', 'task_type', 'model', 'reviewer_model',
            'requirement', 'acceptance', 'verification_mode', 'max_runtime_minutes', 'max_runtime_seconds',
            'max_agent_calls', 'max_rounds', 'review_every', 'protect_paths', 'quality_policy', 'referee', 'referee_model'}
    child = {key: template[key] for key in keys if key in template}
    child.update(id=ident, managed=True, cwd=str(target), run_dir=str(run), status='queued',
                 title=('补验 · ' + item['title'])[:160], created_at=timestamp(), checks=checks, evidence_template=origin)
    store._save(child)
    return child
