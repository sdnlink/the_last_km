"""Archive missing linked-worktree registrations without losing Git objects."""
import hashlib
import os
from pathlib import Path
import re
import tempfile
import uuid
from datetime import datetime, timezone

from auto_monitor.project_workspace import git
from auto_monitor.storage import write_json
from auto_monitor.workspace import file_lock


def missing(directory):
    """Permission errors, dangling links and locked worktrees are not absence."""
    if (directory/'locked').exists() or (directory/'locked').is_symlink():
        return None
    pointer=directory/'gitdir'
    if pointer.is_symlink() or not pointer.is_file():
        return None
    value=pointer.read_text().strip()
    target=Path(value)
    if not target.is_absolute() or target.name!='.git':
        return None
    try:
        target.parent.lstat()
    except FileNotFoundError:
        return target.parent
    return None


def snapshot(directory):
    rows={}
    for path in directory.rglob('*'):
        if path.is_symlink():
            raise ValueError('旧工作区登记含符号链接，保留现场并跳过自动归档：'+str(directory))
        if path.is_file():
            if path.stat().st_size>8*1024*1024:
                raise ValueError('旧工作区登记超过自动归档上限：'+str(directory))
            rows[str(path.relative_to(directory))]=hashlib.sha256(path.read_bytes()).hexdigest()
    return rows


def archive_missing(root, common):
    """Only move registrations whose entire checkout is missing; keep branches."""
    folder=Path(common)/'worktrees'
    if not folder.is_dir() or folder.is_symlink():
        return []
    recovered=[]
    with file_lock(Path(common)/'auto-moniter-worktree-recovery.lock'):
        for entry in sorted(folder.iterdir()):
            if entry.is_symlink() or not entry.is_dir():
                continue
            absent=missing(entry)
            if absent is None:
                continue
            before=snapshot(entry)
            key=uuid.uuid4().hex
            archive=Path(common)/'auto-moniter-worktree-archives'
            if archive.is_symlink():
                raise ValueError('旧工作区归档目录不能是符号链接')
            archive=archive/key
            archive.mkdir(parents=True,mode=0o700)
            # Pin detached HEAD, ORIG_HEAD and reflog commits before unregistering.
            commits=set()
            for name in ('HEAD','ORIG_HEAD','logs/HEAD'):
                path=entry/name
                if not path.is_file():
                    continue
                text=path.read_text()
                if name=='HEAD' and text.startswith('ref: '):
                    value=git(root,'rev-parse','--verify',text[5:].strip()+'^{commit}')
                    commits.add(value)
                else:
                    for line in text.splitlines():
                        for value in line.split()[:2 if name=='logs/HEAD' else 1]:
                            if re.fullmatch(r'[0-9a-f]{40}|[0-9a-f]{64}',value) and set(value)!={'0'}:
                                git(root,'cat-file','-e',value+'^{commit}')
                                commits.add(value)
            index_commit=''
            if (entry/'index').is_file():
                # A private index preserves staged blobs too, including files
                # that have never appeared in any commit.
                with tempfile.TemporaryDirectory(prefix='auto-moniter-worktree-index-') as temp:
                    index=Path(temp)/'index';index.write_bytes((entry/'index').read_bytes())
                    tree=git(root,'write-tree',env={'GIT_INDEX_FILE':str(index)})
                parents=['-p',sorted(commits)[0]] if commits else []
                index_commit=git(root,'-c','user.name=auto-moniter','-c','user.email=auto-moniter@localhost',
                    '-c','commit.gpgSign=false','commit-tree',tree,*parents,
                    data='保留失效工作区登记中的暂存内容\n'.encode())
                commits.add(index_commit)
            refs=[]
            for commit in sorted(commits):
                ref='refs/auto-moniter-worktree-archives/'+key+'/'+commit
                git(root,'update-ref',ref,commit,'0'*len(commit));refs.append(ref)
            receipt={'at':datetime.now(timezone.utc).isoformat(),'worktree':str(absent),
                'registration':str(entry),'refs':refs,'index_commit':index_commit,
                'files':before,'status':'prepared'}
            write_json(archive/'receipt.json',receipt,durable=True)
            if missing(entry)!=absent or snapshot(entry)!=before:
                raise ValueError('旧工作区登记已变化，保留现场并停止本次归档')
            os.rename(entry,archive/'metadata')
            receipt['status']='archived'
            write_json(archive/'receipt.json',receipt,durable=True)
            recovered.append(receipt)
    return recovered
