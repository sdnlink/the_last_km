"""Register and run candidate-bound browser scripts against a local Git export."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

if not __package__:
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from auto_monitor import browser_execution, candidate_checks, check_git_tree, field_handoff
from auto_monitor.directions import Directions
from auto_monitor.storage import write_json
from auto_monitor.workspace import workspace_fingerprint


def register(data_dir, run, case_id, script, entry, item_ids):
    data_dir.mkdir(parents=True, mode=0o700, exist_ok=True)
    with Directions(data_dir).lock():
        return _register(data_dir, run, case_id, script, entry, item_ids)


def _register(data_dir, run, case_id, script, entry, item_ids):
    if not browser_execution.CASE_ID.fullmatch(case_id):
        raise ValueError('浏览器用例编号无效。')
    state = Directions(run).read('state.json', 32 * 1024 * 1024)
    handoff = field_handoff.read(run)
    binding = field_handoff.binding(state)
    if state.get('status') != 'action_required' or handoff.get('binding') != binding:
        raise ValueError('只可登记当前候选正在等待的浏览器交接。')
    selected = [item for item in handoff['items'] if item['id'] in item_ids]
    if (len(selected) != len(item_ids) or not item_ids or len(set(item_ids)) != len(item_ids)
            or any(item['kind'] != 'browser' or any(item.get(key) for key in
                   ('claim', 'receipt', 'executor_task', 'source_task_id')) for item in selected)):
        raise ValueError('请选择尚未认领、提交或关联执行任务的浏览器待办。')
    worker = next(row for row in reversed(state['rounds'])
                  if row['role'] == 'worker' and row['index'] == binding['round'])
    receipt = worker['watcher_result']['candidate_checks']
    context = receipt['context']
    if (not receipt.get('passed') or not candidate_checks.valid(receipt, run, context)
            or receipt['digest'] != binding['checks_digest']):
        raise ValueError('当前候选的正式检查回执无效。')
    tree = context['publication_tree']
    workspace = Path(state['cwd']).resolve()
    if workspace_fingerprint(workspace, ignore_dir=run) != binding['tree']:
        raise ValueError('工作区已变化，请重新核对当前候选。')
    relative = Path(entry)
    if (relative.is_absolute() or '..' in relative.parts or str(relative) != entry
            or relative.suffix.lower() not in {'.html', '.htm'}):
        raise ValueError('浏览器入口须为项目内 HTML 文件的相对路径。')
    entries = check_git_tree.tree_entries(workspace, tree)
    if entry not in entries:
        raise ValueError('发布树缺少浏览器入口。')
    directory = data_dir / 'local-browser-cases' / case_id / tree
    if directory.resolve().is_relative_to(workspace):
        raise ValueError('浏览器执行目录须位于项目之外。')
    registry_path = data_dir / browser_execution.CONFIG
    registry = Directions(data_dir).read(browser_execution.CONFIG)
    existing = registry.get('cases', [])
    if any(row.get('case_id') == case_id and row.get('workspace') == str(workspace) for row in existing):
        raise ValueError('用例已登记，请核对其原配置和执行结果。')
    directory.mkdir(parents=True, mode=0o700, exist_ok=True)
    snapshot = directory / 'source'
    if not snapshot.exists():
        with TemporaryDirectory(prefix='.export-', dir=directory) as temporary:
            staging = Path(temporary) / 'source'
            staging.mkdir(mode=0o700)
            check_git_tree.materialize(workspace, tree, staging, entries)
            staging.rename(snapshot)
    check_git_tree.verify(snapshot, entries)
    runner = directory / 'check.mjs'
    shutil.copyfile(script, runner)
    settings = directory / 'settings.json'
    url = (snapshot / relative).as_uri()
    config = {'workspace': str(workspace), 'case_id': case_id,
              'task_id': binding['task_id'], 'candidate_tree': binding['tree'],
              'url': url, 'expected_version': tree, 'handoff_ids': item_ids,
              'handoff_revision': handoff['revision'], 'reuse_on_reopen': True,
              'reopen_observation_digests': [candidate_checks.digest(
                  {key: item.get(key) for key in field_handoff.REQUEST_FIELDS}) for item in selected],
              'argv': [sys.executable, str(Path(__file__).resolve()), str(settings)]}
    write_json(settings, {'workspace': str(workspace), 'run': str(run), 'binding': binding,
                         'case_id': case_id, 'entry': entry, 'item_ids': item_ids,
                         'publication_tree': tree, 'script_sha256': hashlib.sha256(runner.read_bytes()).hexdigest()},
               durable=True, mode=0o600)
    # Validate through the same loader used by the collector before activating.
    draft = directory / browser_execution.CONFIG
    write_json(draft, {'cases': [config]}, mode=0o600)
    browser_execution.cases(draft, workspace)
    write_json(registry_path, {**registry, 'cases': [*existing, config]}, durable=True, mode=0o600)
    return config


def execute(path, request):
    info = path.lstat()
    if path.is_symlink() or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise ValueError('本地浏览器执行配置须为当前用户的私有文件。')
    settings = Directions(path.parent).read(path.name)
    handoff = field_handoff.read(Path(settings['run']))
    snapshot = path.parent / 'source'
    url = (snapshot / settings['entry']).as_uri()
    if (request['binding'] != settings['binding'] or request['binding'] != handoff.get('binding')
            or request['revision'] != handoff.get('revision')
            or request['case_id'] != settings['case_id'] or request['url'] != url
            or request['expected_version'] != settings['publication_tree']
            or request.get('item_ids') != settings['item_ids']):
        raise ValueError('浏览器请求与当前登记的候选或交接不一致。')
    script = path.parent / 'check.mjs'
    if hashlib.sha256(script.read_bytes()).hexdigest() != settings['script_sha256']:
        raise ValueError('浏览器操作脚本已变化，须重新核对执行范围。')
    entries = check_git_tree.tree_entries(Path(settings['workspace']), settings['publication_tree'])
    check_git_tree.verify(snapshot, entries)
    result = subprocess.run(['node', str(script), str(snapshot)], capture_output=True, text=True, timeout=180)
    # Keep the actual browser diagnostics even when assertions fail.
    sys.stderr.write(result.stderr)
    check_git_tree.verify(snapshot, entries)
    if result.returncode:
        sys.stderr.write(result.stdout)
        raise ValueError(f'本地浏览器操作未通过，退出码 {result.returncode}。')
    rows = [json.loads(line) for line in result.stdout.splitlines() if line.strip()]
    if (not rows or len(rows) != len(settings['item_ids'])
            or {row['id'] for row in rows} != set(settings['item_ids'])
            or any(row['entry'] != url or not row.get('session') or not row.get('at')
                   or not isinstance(row.get('result'), str) or not row['result'].strip() for row in rows)
            or len({row['session'] for row in rows}) != 1):
        raise ValueError('浏览器原始观察须覆盖全部登记待办，并绑定同一入口和会话。')
    return {'receipt': {'version': settings['publication_tree'], 'session_reference': rows[0]['session'],
                        'result': ' '.join(row['result'] for row in rows)},
            'proof': {'url': url, 'session_reference': rows[0]['session'], 'observed_at': rows[-1]['at']},
            'observations': {row['id']: row for row in rows}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('settings', nargs='?', type=Path)
    parser.add_argument('--data-dir', type=Path)
    parser.add_argument('--run-dir', type=Path)
    parser.add_argument('--case-id')
    parser.add_argument('--script', type=Path)
    parser.add_argument('--entry')
    parser.add_argument('--item', action='append')
    args = parser.parse_args()
    if args.settings:
        print(json.dumps(execute(args.settings, json.load(sys.stdin)), ensure_ascii=False))
    elif all((args.data_dir, args.run_dir, args.case_id, args.script, args.entry, args.item)):
        config = register(args.data_dir.resolve(), args.run_dir.resolve(), args.case_id,
                          args.script.resolve(), args.entry, args.item)
        print(json.dumps({'case_id': config['case_id'], 'candidate_tree': config['candidate_tree']}, ensure_ascii=False))
    else:
        parser.error('登记用例需要数据目录、运行目录、用例编号、操作脚本、HTML 入口和待办编号。')


if __name__ == '__main__':
    main()
