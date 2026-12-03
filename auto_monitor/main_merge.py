"""Prepare an exact local merge candidate; advance main only after role approval."""
import os
import subprocess
import tempfile
from pathlib import Path
from datetime import datetime, timezone

from auto_monitor.locking import workspace_lease
from auto_monitor.storage import write_json
from auto_monitor.workspace import file_lock, file_snapshot, LockError

TARGET = 'refs/heads/main'


class MergeInputsChanged(ValueError):
    pass


class MainWorkspaceBusy(MergeInputsChanged):
    pass


def target_worktree(cwd):
    for block in git(cwd,'worktree','list','--porcelain').split('\n\n'):
        lines=block.splitlines()
        if 'branch '+TARGET in lines:
            return Path(next(line[9:] for line in lines if line.startswith('worktree ')))
    return None


def ready(cwd,plan):
    """Read-only wake condition; actual publication always repeats its checks."""
    if git(cwd,'rev-parse','--verify',TARGET,check=False)!=plan.get('target_before'):
        return True
    target=target_worktree(cwd)
    if target is None:
        return True
    try:
        with workspace_lease(target,read_only=True):
            return not (git(target,'diff','--name-only') or git(target,'diff','--cached','--name-only')
                        or git(target,'rev-parse','-q','--verify','MERGE_HEAD',check=False))
    except LockError:
        return False


def git(cwd, *args, check=True):
    result = subprocess.run(['git', '-C', str(cwd), '-c', 'core.hooksPath=/dev/null',
        '-c', 'commit.gpgSign=false', '-c', 'user.name=auto-moniter',
        '-c', 'user.email=auto-moniter@localhost', *args], capture_output=True, timeout=60,
        env={**os.environ, 'GIT_OPTIONAL_LOCKS':'0', 'GIT_TERMINAL_PROMPT':'0'})
    if check and result.returncode:
        raise ValueError(result.stderr.decode(errors='replace').strip() or 'Git 合并操作失败。')
    return result.stdout.decode(errors='surrogateescape').strip() if not result.returncode else ''


def prepare(cwd, run, artifacts, source_commit):
    cwd, run, artifacts = Path(cwd), Path(run), Path(artifacts)
    target = git(cwd, 'rev-parse', '--verify', TARGET, check=False)
    if target and git(cwd, 'merge-base', target, source_commit) == source_commit:
        return {'status':'merged', 'source_commit':source_commit, 'target_before':target,
                'commit':target, 'target_ref':TARGET, 'already_contained':True}
    folder = Path(tempfile.mkdtemp(prefix='main-merge-', dir=artifacts))
    worktree = folder/'source'
    repository = Path(git(cwd,'rev-parse','--show-toplevel'))
    git(cwd, 'worktree', 'add', '--detach', str(worktree), target or source_commit)
    # A detached, isolated worktree creates the merge commit, never main.
    try:
        git(worktree, 'merge', '--no-edit', '--no-ff', '-m', '合并已审核的任务提交到 main', source_commit)
    except ValueError as exc:
        conflicts = git(worktree, 'diff', '--name-only', '--diff-filter=U', check=False)
        write_json(folder/'conflict.json', {'source_commit':source_commit, 'target_before':target,
            'files':conflicts.splitlines(), 'error':str(exc)}, durable=True)
        git(worktree, 'merge', '--abort', check=False)
        raise MergeInputsChanged('main 合并存在冲突，请由 Worker 集成后重新提交：'+conflicts+'；'+str(exc)
                                 +'；冲突现场：'+str(folder/'conflict.json')) from exc
    source = worktree/cwd.relative_to(repository)
    commit = git(source, 'rev-parse', 'HEAD')
    plan = {'status':'pending', 'at':datetime.now(timezone.utc).isoformat(), 'target_ref':TARGET, 'target_before':target,
        'source_commit':source_commit, 'commit':commit, 'tree':git(source, 'rev-parse', 'HEAD^{tree}'),
        'source_directory':str(source), 'execution_root':str(folder/'evidence'),
        'source_snapshot':file_snapshot(source)}
    Path(plan['execution_root']).mkdir()
    write_json(folder/'merge-plan.json', plan, durable=True)
    return plan


def apply(cwd, run, plan, *, boundary):
    """Compare-and-swap a verified result; preserve checked-out main's edits."""
    cwd, run = Path(cwd), Path(run)
    common = Path(git(cwd, 'rev-parse', '--git-common-dir'))
    common = common if common.is_absolute() else cwd/common
    with file_lock(common/'auto-moniter-main-merge.lock'):
        current = git(cwd, 'rev-parse', '--verify', TARGET, check=False)
        if current == plan['commit']:
            return {**plan, 'status':'merged'}
        if current != plan['target_before']:
            raise MergeInputsChanged('main 已更新，须基于新版本重新准备合并并验证。')
        source = Path(plan['source_directory'])
        if (git(source, 'rev-parse', 'HEAD') != plan['commit']
                or file_snapshot(source) != plan['source_snapshot']):
            raise MergeInputsChanged('待合并源码发生变化，须重新准备并验证。')
        target = target_worktree(cwd)
        def update():
            if boundary() is False:
                raise MergeInputsChanged('停止指令、预算或输入版本已变化，合并结果保留。')
            if target:
                if (git(target, 'rev-parse', 'HEAD') != current
                        or git(target, 'diff', '--name-only')
                        or git(target, 'diff', '--cached', '--name-only')
                        or git(target, 'rev-parse', '-q', '--verify', 'MERGE_HEAD', check=False)):
                    raise MainWorkspaceBusy('main 工作区存在未提交修改或合并，请保留现场，清理后再合并。')
                git(target, 'merge', '--ff-only', plan['commit'])
            else:
                git(cwd, 'update-ref', TARGET, plan['commit'], current or '0'*len(plan['commit']))
        if target:
            with workspace_lease(target):
                update()
        else:
            update()
        result={**plan,'status':'merged','merged_at':datetime.now(timezone.utc).isoformat()}
        write_json(run/'main-merge-result.json', result, durable=True)
        return result
