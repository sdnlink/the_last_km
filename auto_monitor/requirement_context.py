"""Retain requirement-review analysis for scoped continuation, never approval."""
import hashlib
import json
import os
import re
import stat
import tempfile
from pathlib import Path

from auto_monitor import requirements_review
from auto_monitor.redaction import safe
from auto_monitor.run_storage import open_log
from auto_monitor.storage import write_json
from auto_monitor.workspace import snapshot_fingerprint

MAX_CONTEXT_BYTES = 16 * 1024 * 1024
MAX_SNAPSHOT_FILES = 50000


def reference_tasks(approved_plan, draft_rows):
    saved = {task['id']: task for task in (approved_plan or {}).get('tasks', [])}
    saved.update({row['id']: row for row in draft_rows
                  if isinstance(row, dict) and len(row) > 1 and isinstance(row.get('id'), str)})
    return saved


def resolve_next_task(response, approved_plan=None, *, draft_rows=()):
    """Expand the wire reference for existing validators and checkpoint readers."""
    if not isinstance(response, dict) or 'next_task_id' not in response:
        return response
    response = dict(response)
    ident = response.pop('next_task_id')
    backlog = response.get('function_plan')
    if 'next_task' in response or not isinstance(backlog, list):
        raise ValueError('完整方案只接受派单编号引用和一份派单列表。')
    saved = reference_tasks(approved_plan, draft_rows)
    expanded = []
    for row in backlog:
        if isinstance(row, dict) and set(row) == {'id'}:
            if not isinstance(row['id'], str) or row['id'] not in saved:
                raise ValueError(f'沿用派单须引用批准台账或本轮已保存草案中的原编号。'
                                 f'请为新派单 {row["id"]!r} 提供完整字段。')
            row = saved[row['id']]
        expanded.append(row)
    response['function_plan'] = backlog = expanded
    if response.get('status') == 'needs_input' and ident is None and not backlog:
        response['next_task'] = None
    elif (response.get('status') == 'ready' and isinstance(ident, str) and backlog
            and isinstance(backlog[0], dict) and backlog[0].get('id') == ident):
        response['next_task'] = backlog[0]
    else:
        raise ValueError('下一派单编号必须与计划首项一致。等待输入时将编号留空，派单列表填空数组。')
    return response


def parsed_response(value):
    value = resolve_next_task(value)
    if not isinstance(value, dict):
        raise ValueError('Requirement response must be an object')
    fields = set(requirements_review.SCHEMA['required'])
    planned = fields | {'next_task', 'modules', 'function_plan'}
    if set(value) not in (fields, fields | {'next_task', 'modules'}, planned, planned | {'blocked_verification_id'}):
        raise ValueError('Not a requirement-review response')
    if value.get('blocked_verification_id') is not None:
        from auto_monitor.function_tasks import identifier

        if value.get('status') != 'needs_input' or not identifier(value['blocked_verification_id']):
            raise ValueError('受阻只读派单须引用有效的已批准派单编号。')
    requirements_review.parse(json.dumps({k:value[k] for k in fields}), context_only=True)
    return value


def read(path, limit=MAX_CONTEXT_BYTES):
    def open_artifact(name, flags):
        return os.open(name, flags | os.O_NOFOLLOW | os.O_NONBLOCK)

    with open(path, 'rb', opener=open_artifact) as handle:
        info = os.fstat(handle.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_size > limit:
            raise ValueError('Invalid requirement context artifact')
        data = handle.read(limit + 1)
    if len(data) > limit:
        raise ValueError('Invalid requirement context artifact')
    value = json.loads(data.decode('utf-8'))
    # JSON escapes can introduce lone surrogates even in a UTF-8 file.
    json.dumps(value, ensure_ascii=False).encode('utf-8')
    return value


def _preserve_directory(path):
    try:
        mode = path.lstat().st_mode
    except FileNotFoundError:
        return
    if not stat.S_ISDIR(mode):
        return

    # Keep the damaged artifact in the run directory for diagnosis and
    # leave the canonical path available for the refreshed review.
    backup = Path(tempfile.mkdtemp(prefix=f'.{path.name}.invalid-', dir=path.parent))
    try:
        path.rename(backup / path.name)
    except OSError:
        backup.rmdir()
        raise


def write_response(path, text):
    """Publish the new review without opening an invalid legacy response for writing."""
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode='w', encoding='utf-8', prefix=f'.{path.name}-',
                                         dir=path.parent, delete=False) as handle:
            temporary = Path(handle.name)
            handle.write(text)
        _preserve_directory(path)
        temporary.replace(path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def checks_digest(checks):
    return hashlib.sha256(json.dumps(checks, ensure_ascii=False).encode()).hexdigest()


def matches_ready_inputs(run, cwd, requirement, brief, tree, checks, directions):
    """Require the saved analysis to identify this exact ready brief and its inputs."""
    digest = checks_digest(checks)
    if brief.get('reviewed_checks_sha256', digest) != digest:
        return False
    original = requirements_review.requirement_hash(requirement)

    # The context is saved before the ready checkpoint and also records the
    # reviewed tree for briefs written before source binding was enforced.
    try:
        saved = read(run/'requirement-review-context.json')
    except (OSError, ValueError, RecursionError):
        return False
    return (isinstance(saved, dict) and saved.get('version') == 1
            and saved.get('cwd') == str(cwd)
            and saved.get('original_sha256') == brief.get('original_sha256') == original
            and saved.get('cycle') == brief['cycle']
            and saved.get('tree') == tree
            and saved.get('checks') == digest
            and saved.get('direction_ids') == [item['id'] for item in directions]
            and saved.get('response') == safe({key: brief[key] for key in requirements_review.SCHEMA['required']}))


def save(run, cwd, requirement, cycle, response, snapshot, checks, directions):
    response = parsed_response(response)
    value = {'version':1, 'original_sha256':requirements_review.requirement_hash(requirement),
             'cycle':cycle, 'cwd':str(cwd), 'response':response,
             'tree':snapshot_fingerprint(cwd, snapshot),
             'files':{str(Path(name).relative_to(cwd)):token for name,token in snapshot.items()}
                     if len(snapshot) <= MAX_SNAPSHOT_FILES else None,
             'checks':checks_digest(checks),
             'direction_ids':[item['id'] for item in directions]}
    # Commands may contain credentials; only their hash is needed for change
    # detection. The current approved commands already appear in the prompt.
    value = safe(value)
    if len(json.dumps(value,ensure_ascii=False).encode()) > MAX_CONTEXT_BYTES:
        value['files'] = None
    path = run / 'requirement-review-context.json'
    _preserve_directory(path)
    write_json(path, value, durable=True)


def load(run, cwd, requirement, cycle, snapshot, checks, directions, *, previous=None, output_file=''):
    """Return prior findings plus explicit input changes, without dispatching them."""
    previous = previous or {}
    try:
        saved = read(run/'requirement-review-context.json')
        if (not isinstance(saved,dict) or saved.get('version') != 1
                or saved.get('original_sha256') != requirements_review.requirement_hash(requirement)
                or saved.get('cycle') != cycle or saved.get('cwd') != str(cwd)):
            return None
        parsed_response(saved.get('response'))
        files = saved.get('files')
        if files is not None and (not isinstance(files,dict) or any(
                not isinstance(name,str) or not isinstance(token,str) for name,token in files.items())):
            return None
        if (not isinstance(saved.get('direction_ids'),list)
                or any(not isinstance(ident,str) for ident in saved['direction_ids'])):
            return None
        current = {str(Path(name).relative_to(cwd)):token for name,token in snapshot.items()}
        changed = (sorted(name for name in files.keys() | current.keys()
                          if files.get(name) != current.get(name)) if files is not None else None)
        unchanged = saved.get('tree') == snapshot_fingerprint(cwd,snapshot)
        context = {'previous_response':saved['response'], 'workspace_changed':not unchanged,
                   'changed_files':changed[:100] if changed is not None else None,
                   'changed_file_count':len(changed) if changed is not None else None,
                   'checks_changed':saved.get('checks') != checks_digest(checks),
                   'directions_changed':saved['direction_ids'] != [item['id'] for item in directions],
                   'new_direction_ids':[item['id'] for item in directions if item['id'] not in saved.get('direction_ids',[])],
                   'source':'saved requirement analysis'}
        draft_rows = saved['response'].get('function_plan')
        if isinstance(draft_rows, list) and unchanged and not context['checks_changed'] and not context['directions_changed']:
            context['matching_draft'] = draft_rows
    except FileNotFoundError:
        # Older runs retain the complete reviewer response even when a bad
        # assignment prevented reviewed-requirement.json from being saved.
        name = previous.get('output_file') or output_file
        if (previous.get('cycle',cycle) != cycle or not isinstance(name,str)
                or not re.fullmatch(r'\d+-reviewer(?:-repair-\d+)?-text\.md',name)):
            return None
        try:
            with open_log(run / name) as (stream, _, _):
                data = stream.read(1024 * 1024 + 1)
            if len(data) > 1024 * 1024:
                return None
            response = parsed_response(json.loads(data.decode('utf-8')))
            json.dumps(response, ensure_ascii=False).encode('utf-8')
        except (OSError,ValueError,TypeError,RecursionError):
            return None
        context = {'previous_response':response, 'workspace_changed':True,
                   'changed_files':None, 'changed_file_count':None, 'checks_changed':True,
                   'new_direction_ids':[item['id'] for item in directions],
                   'source':'legacy reviewer artifact; prior input snapshot unavailable'}
    except (OSError,ValueError,TypeError,KeyError,RecursionError):
        return None
    name = previous.get('output_file')
    if (previous.get('status') == 'failed' and isinstance(name,str)
            and re.fullmatch(r'\d+-reviewer(?:-repair-\d+)?-text\.md',name)):
        try:
            latest = parsed_response(read(run/name, 1024*1024))
            if latest != context['previous_response']:
                context['previous_response'] = latest
                context['source'] = 'latest rejected reviewer artifact with retained input context'
        except (OSError,ValueError,TypeError,RecursionError):
            pass
    context['previous_status'] = previous.get('status','unknown')
    context['rejection'] = previous.get('summary','') if previous.get('status') == 'failed' else ''
    context['approval'] = 'Context only. Validate the revised plan; this cache grants no acceptance or implementation permission.'
    return context
