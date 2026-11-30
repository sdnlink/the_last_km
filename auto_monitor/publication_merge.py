"""Merge a dispatched delta into the published tree using an isolated index."""

from pathlib import Path
import os
import re
import subprocess
import tempfile

from auto_monitor import candidate_checks
from auto_monitor.directions import Directions
from auto_monitor.git_history import GitHistoryError

RESOLUTION = 'publication-resolution.json'
CONFLICT = 'publication-conflict.json'
REPAIR_SCHEMA = {
    'type': 'object', 'additionalProperties': False, 'required': ['files'],
    'properties': {'files': {'type': 'array', 'items': {
        'type': 'object', 'additionalProperties': False, 'required': ['path', 'content'],
        'properties': {'path': {'type': 'string'}, 'content': {'type': ['string', 'null']}},
    }}},
}


def resolution_key(binding):
    return candidate_checks.digest({key: value for key, value in binding.items() if key != 'round'})


def pending_resolution(run, candidate):
    conflict = candidate.get('publication_conflict') or {}
    if not conflict:
        return ''
    resolution = Directions(run).read(RESOLUTION, 1024 * 1024)
    patch = resolution.get('patch')
    if resolution.get('binding') != resolution_key(conflict) or not isinstance(patch, str) or not patch:
        return ''
    return candidate_checks.digest(resolution)


def matches_resolution(history, resolution, binding, original, submitted):
    if resolution.get('binding') == resolution_key(binding):
        return True
    source = resolution.get('source')
    if (not isinstance(source, dict) or set(source) != set(binding)
            or source['business_head'] != binding['business_head'] or source['paths'] != binding['paths']
            or resolution.get('binding') != resolution_key(source)
            or not all(isinstance(source[key], str) and re.fullmatch(r'[0-9a-f]{40}|[0-9a-f]{64}', source[key])
                       for key in ('assignment_base', 'candidate'))):
        return False
    from auto_monitor.publication import entries

    try:
        previous = entries(history, source['assignment_base']), entries(history, source['candidate'])
    except GitHistoryError:
        return False
    return all(old.get(name) == new.get(name) for old, new in zip(previous, (original, submitted))
               for name in map(os.fsencode, binding['paths']))


class PublicationConflict(ValueError):
    def __init__(self, binding):
        self.binding = binding
        super().__init__('派单与已发布版本有重叠改动，需集成以下文件。' + '、'.join(binding['paths']))


def _merge_blob(history, original, published, submitted):
    if not all((original, published, submitted)):
        return None
    modes = {entry.split(b' ', 1)[0] for entry in (original, published, submitted)}
    if len(modes) != 1 or modes.pop() not in (b'100644', b'100755'):
        return None
    with tempfile.TemporaryDirectory(prefix='auto-moniter-merge-') as folder:
        paths = []
        for i, entry in enumerate((published, original, submitted)):
            oid = entry.split(b'\t', 1)[0].split(b' ', 1)[1].decode()
            path = Path(folder) / str(i)
            path.write_bytes(history.git('cat-file', 'blob', oid))
            paths.append(str(path))
        merge = subprocess.run(['git', 'merge-file', '-p', *paths], capture_output=True, timeout=30)
        return merge.stdout if merge.returncode == 0 else None


def repair_patch(history, binding, proposal):
    """Convert model-proposed file contents to a patch based on the published tree."""
    if not isinstance(proposal, dict) or set(proposal) != {'files'} or not isinstance(proposal['files'], list):
        raise ValueError('模型未返回冲突文件内容。')
    files = {}
    for row in proposal['files']:
        if (not isinstance(row, dict) or set(row) != {'path', 'content'}
                or not isinstance(row['path'], str) or row['path'] in files
                or row['content'] is not None and not isinstance(row['content'], str)):
            raise ValueError('模型返回的冲突文件格式无效。')
        files[row['path']] = row['content']
    if files.keys() != set(binding['paths']):
        raise ValueError('模型必须逐个处理记录中的冲突文件。')
    from auto_monitor.publication import entries

    original = entries(history, binding['business_head'])
    candidate = entries(history, binding['candidate'])
    with tempfile.TemporaryDirectory(prefix='auto-moniter-publication-repair-') as folder:
        root = Path(folder)
        for side, source in (('published', original), ('resolved', candidate)):
            directory = root / side
            directory.mkdir()
            for name, content in files.items():
                key = os.fsencode(name)
                entry = source.get(key)
                if side == 'published' and not entry:
                    continue
                if side == 'resolved':
                    entry = entry or original.get(key)
                if not entry:
                    raise ValueError('无法核对冲突文件的原始模式。')
                mode, oid = entry.split(b'\t', 1)[0].split(b' ')
                if mode not in (b'100644', b'100755'):
                    raise ValueError('自动修复只处理普通文件。')
                dest = directory / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                if side == 'resolved' and content is not None:
                    dest.write_text(content, encoding='utf-8', newline='')
                elif key in source:
                    dest.write_bytes(history.git('--no-replace-objects', 'cat-file', 'blob', oid.decode()))
                else:
                    raise ValueError('候选删除了该文件，请返回合并后的文件内容。')
                dest.chmod(int(mode, 8) & 0o777)
        diff = subprocess.run(['git', '-C', folder, 'diff', '--no-index', '--binary', '--no-prefix',
                               '--no-ext-diff', '--no-textconv', '--', 'published', 'resolved'],
                              capture_output=True, timeout=30)
    if diff.returncode != 1 or not diff.stdout or len(diff.stdout) > 900 * 1024:
        raise ValueError('模型结果未生成可用的发布补丁。')
    return diff.stdout.decode('utf-8')


def resolve(history, env, paths, original, published, submitted, deletion, *, initial_drafts=()):
    entries = {}
    conflicts = []
    for name in sorted(paths):
        base, head, work = (contents.get(name) for contents in (original, published, submitted))
        if work == head:
            continue
        if work == base:
            if name in initial_drafts:
                entries[name] = work
            continue
        if head == base:
            entries[name] = work or deletion + name + b'\0'
        elif (merged := _merge_blob(history, base, head, work)) is not None:
            oid = history.git('hash-object', '-w', '--stdin', data=merged).strip()
            entries[name] = work.split(b' ', 1)[0] + b' ' + oid + b'\t' + name + b'\0'
        else:
            conflicts.append(name)
    if conflicts:
        binding = {
            'round': history.candidate['round'], 'assignment_base': history.candidate['assignment_base'],
            'candidate': history.candidate['commit'], 'business_head': history.business_head['commit'],
            'paths': [os.fsdecode(name) for name in conflicts],
        }
        try:
            resolution = Directions(history.run_dir).read(RESOLUTION, 1024 * 1024)
        except (OSError, ValueError) as exc:
            raise PublicationConflict(binding) from exc
        patch = resolution.get('patch')
        if (not matches_resolution(history, resolution, binding, original, submitted)
                or not isinstance(patch, str) or not patch):
            raise PublicationConflict(binding)
        try:
            history.git('-C', str(history.root), 'apply', '--cached', '--whitespace=nowarn', '-',
                        data=patch.encode(), env=env)
        except GitHistoryError as exc:
            raise PublicationConflict(binding) from exc
        changed = set(history.git('-C', str(history.root), 'diff', '--cached', '--name-only', '-z',
                                  history.business_head['commit'], env=env).split(b'\0')) - {b''}
        index = history.git('-C', str(history.root), 'ls-files', '--stage', '-z', env=env)
        modes = {path: meta.split(b' ', 1)[0] for item in index.split(b'\0') if item
                 for meta, path in [item.split(b'\t', 1)]}
        if changed != set(conflicts) or any(modes.get(path) not in (b'100644', b'100755') for path in conflicts):
            raise PublicationConflict(binding)
        history.candidate['resolution_digest'] = candidate_checks.digest(resolution)
    if entries:
        history.git('-C', str(history.root), 'update-index', '-z', '--index-info',
                    data=b''.join(entries.values()), env=env)
