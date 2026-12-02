"""Bind an approved local test to immutable Git contents."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tarfile
import tempfile

if __package__:
    from . import test_observation, test_setup_revision
else:
    import test_observation
    import test_setup_revision

_OID = re.compile(r'(?:[0-9a-f]{40}|[0-9a-f]{64})\Z')

IDENTITY_INSTRUCTIONS = (
    '版本字段约定：tree / workspace_fingerprint 是 Watcher 工作区内容指纹，不是 Git 对象。'
    '执行 Git 树检查时，git_tree 必须使用正式回执中 candidate_git_tree、publication_tree 或获准选项中的真实 Git 树。'
    '不能把工作区指纹传给 git、--git-tree，不能仅凭哈希长度猜测对象类型。'
    '指纹与 Git 树可指向同一候选；保留该映射，不把版本字段混用误报为源码丢失。')

REQUEST_SCHEMA = {
    'type': 'array', 'maxItems': 3,
    'items': {'type': 'object', 'additionalProperties': False,
              'properties': {key: {'type': 'string'} for key in ('check_id', 'git_tree', 'base')},
              'required': ['check_id', 'git_tree', 'base']},
}
REQUEST_SCHEMA['items']['properties']['git_tree'].update(
    pattern=r'^(?:[0-9a-f]{40}|[0-9a-f]{64})$',
    description='Actual immutable Git tree from candidate_git_tree, publication_tree or approved git_trees; '
                'never the Watcher tree/workspace_fingerprint.')


def requests_valid(items):
    return (isinstance(items, list) and len(items) <= 3
            and all(isinstance(item, dict) and set(item) == {'check_id', 'git_tree', 'base'}
                    and all(isinstance(value, str) for value in item.values())
                    and 0 < len(item['check_id']) <= 120 and '\0' not in item['check_id']
                    and _OID.fullmatch(item['git_tree'])
                    and (item['base'] == '' or _OID.fullmatch(item['base'])) for item in items))


def registered_runner(project, command):
    from auto_monitor.local_test_runner import parser

    try:
        argv = shlex.split(command)
        runner = Path(__file__).with_name('local_test_runner.py').resolve()
        if (len(argv) < 2 or Path(argv[1]) != runner
                or not Path(argv[0]).is_absolute()
                or Path(argv[0]).resolve() != Path(sys.executable).resolve()):
            return None
        args = parser(exit_on_error=False).parse_args(argv[2:])
        return args if args.project == project else None
    except (ValueError, OSError, RuntimeError, SystemExit, argparse.ArgumentError):
        return None


def describe_check(project, command):
    """Describe recognized check inputs without executing the command."""
    args = registered_runner(project, command)
    if args:
        return {'test_path': args.path, **({'git_trees': args.git_tree} if args.git_tree else {}),
                **({'test_blob': args.test_blob} if args.test_blob else {}),
                **({'observation_points': len(args.observations)} if args.observations else {})}
    try:
        argv = shlex.split(command)
    except ValueError:
        return {}
    if argv and argv[0] == 'git':
        argv = argv[1:]
        if argv[:2] == ['-C', str(project)]:
            argv = argv[2:]
        if argv[:1] == ['--no-replace-objects']:
            argv = argv[1:]
        if argv[:3] == ['diff', '--no-ext-diff', '--no-textconv']:
            argv = ['diff', *argv[3:]]
        if argv[-1:] == ['--']:
            argv = argv[:-1]
        if len(argv) == 4 and argv[:2] == ['diff', '--check'] and all(_OID.fullmatch(x) for x in argv[2:]):
            return {'base': argv[2], 'git_trees': [argv[3]]}
    return {}


def supplemental_command(project, check, request, commands, *, setup_revision=None, observations=None):
    """Bind an existing check, preserving runner arguments and approved test contents."""
    tree, base = request['git_tree'], request['base']
    git = ['git', '-C', str(project)]
    if check == 'git diff --check' and base:
        diff = ['diff', '--check', base, tree]
        equivalent = {shlex.join([*git, *diff]), shlex.join(['git', *diff])}
        bound = shlex.join([*git, '--no-replace-objects', 'diff', '--no-ext-diff',
                            '--no-textconv', '--check', base, tree, '--'])
        return None if (equivalent | {bound}) & commands else bound
    args = registered_runner(project, check)
    if args is None or base:
        raise ValueError('候选树补验仅支持已批准的本地测试和带业务基线的差异检查。')
    names = list(dict.fromkeys([*args.expect_rust_test, *(setup_revision or {}).get('rust_tests', [])]))
    if names and args.runner != 'unittest':
        raise ValueError('嵌套 Rust 用例须由 unittest 采集。')
    args.expect_rust_test = names
    observations = observations or args.observations
    args.observations = observations
    settings = {key: value for key, value in vars(args).items() if key not in {'git_tree', 'test_blob', 'setup_revision'}}
    blob = tree_entries(project, tree, args.path)[args.path][1]
    for command in commands:
        existing = registered_runner(project, command)
        if (existing and tree in existing.git_tree and existing.test_blob in (None, blob)
                and existing.setup_revision == setup_revision
                and settings == {key: value for key, value in vars(existing).items()
                                 if key not in {'git_tree', 'test_blob', 'setup_revision'}}):
            return None
    path = project / args.path
    if path.resolve() != path:
        raise ValueError('补验测试路径须指向当前仓库内的原测试文件。')
    expected = args.test_blob or subprocess.check_output(
        [*git, 'hash-object', '--no-filters', '--', args.path], stderr=subprocess.STDOUT,
        timeout=15).decode().strip()
    if blob != expected:
        raise ValueError(f'候选 {tree} 的测试 {args.path} 与已批准检查的测试对象不一致。')
    argv = [sys.executable, str(Path(__file__).with_name('local_test_runner.py').resolve()),
            '--project', str(project), '--path', args.path, '--runner', args.runner]
    for key in ('executable', 'manifest', 'target', 'scheme'):
        if value := getattr(args, key):
            argv.extend(['--' + key, value])
    for name in args.expect_rust_test:
        argv.extend(['--expect-rust-test', name])
    if setup_revision is not None:
        argv.extend(['--setup-revision', json.dumps(setup_revision, ensure_ascii=True, sort_keys=True)])
    if observations:
        argv.extend(['--observations', json.dumps(observations, ensure_ascii=True, sort_keys=True)])
    return shlex.join([*argv, '--git-tree', tree, '--test-blob', blob])


def bind_publication_check(project, check, tree, base):
    """Bind the approved check while preserving explicitly registered historical runs."""
    scope = describe_check(project, check)
    if check == 'git diff --check' and base:
        return supplemental_command(project, check, {'git_tree': tree, 'base': base}, set())
    if tree in scope.get('git_trees', []):
        return check
    if not registered_runner(project, check):
        raise ValueError('发布树执行支持已登记的本地测试和差异检查。')
    return supplemental_command(project, check, {'git_tree': tree, 'base': ''}, set())


def tree_entries(project, tree, test=None):
    if not _OID.fullmatch(tree):
        raise ValueError('候选必须使用完整 Git 树标识。')
    if test is not None:
        test_path = Path(test)
        if test_path.is_absolute() or '..' in test_path.parts or str(test_path) != test:
            raise ValueError('专项测试须使用候选内的相对路径。')
    git = ['git', '--no-replace-objects', '-C', str(project)]
    if subprocess.check_output([*git, 'cat-file', '-t', tree], stderr=subprocess.STDOUT,
                               timeout=15).strip() != b'tree':
        raise ValueError('指定 Git 对象不是候选树。')
    entries = {}
    raw = subprocess.check_output([*git, 'ls-tree', '-r', '-z', tree], timeout=30)
    for entry in raw.split(b'\0')[:-1]:
        metadata, name = entry.split(b'\t', 1)
        mode, kind, oid = metadata.decode('ascii').split()
        if kind != 'blob' or mode not in {'100644', '100755'}:
            raise ValueError('候选含符号链接或子模块，当前检查无法验证完整源码。')
        entries[name.decode()] = (mode, oid)
    if test is not None and test not in entries:
        raise ValueError(f'候选 {tree} 缺少专项测试 {test}。')
    return entries


def materialize(project, tree, destination, entries):
    with tempfile.TemporaryFile() as archive:
        subprocess.run(['git', '--no-replace-objects', '-C', str(project), 'archive', '--format=tar', tree],
                       stdout=archive, check=True, timeout=60)
        archive.seek(0)
        with tarfile.open(fileobj=archive, mode='r:') as bundle:
            bundle.extractall(destination, filter='data')
    verify(destination, entries)


def verify(root, entries):
    for name, (mode, oid) in entries.items():
        path = root / name
        if path.resolve() != path or not path.is_file():
            raise ValueError(f'隔离副本缺少候选文件 {name}。')
        with path.open('rb') as stream:
            stat = path.stat()
            digest = hashlib.new('sha1' if len(oid) == 40 else 'sha256')
            digest.update(f'blob {stat.st_size}\0'.encode())
            for block in iter(lambda: stream.read(1024 * 1024), b''):
                digest.update(block)
        if digest.hexdigest() != oid or bool(stat.st_mode & 0o100) != (mode == '100755'):
            raise ValueError(f'隔离副本中的文件 {name} 与候选树不符。')


def bindings(args):
    if not 1 <= len(args.git_tree) <= 8 or len(set(args.git_tree)) != len(args.git_tree):
        raise ValueError('每项检查可绑定 1 到 8 棵不同的候选树。')
    if args.expect_rust_test and args.runner != 'unittest':
        raise ValueError('具名 Rust 用例须由 unittest 入口采集。')
    if args.setup_revision is not None and (len(args.git_tree) != 1 or not args.test_blob
            or not test_setup_revision.valid(args.setup_revision)
            or args.test_blob != args.setup_revision['test_blob']):
        raise ValueError('测试准备修订须绑定一棵候选树及其原测试对象。')
    if args.observations is not None and (len(args.git_tree) != 1 or not args.test_blob
            or args.setup_revision is not None or not args.observations or not test_observation.valid(args.observations)
            or not (args.runner == 'cargo' and args.path.endswith('.rs')
                    or args.runner == 'unittest' and args.path.endswith('.py'))):
        raise ValueError('本地观测须绑定单一候选树上的 Rust 测试及其原对象。')
    result = []
    for tree in args.git_tree:
        entries = tree_entries(args.project, tree, args.path)
        if args.manifest and args.manifest not in entries:
            raise ValueError(f'候选 {tree} 缺少登记的清单 {args.manifest}。')
        blob = entries[args.path][1]
        if args.test_blob and blob != args.test_blob:
            raise ValueError(f'候选 {tree} 的专项测试对象与登记值不符。')
        result.append((tree, blob, entries))
    return result


def inspect_checks(project, checks, commands=None):
    from auto_monitor.local_test_runner import parser

    runner = Path(__file__).with_name('local_test_runner.py').resolve()
    reports = []
    for index, command in enumerate(checks, 1):
        if commands is not None and command not in commands:
            continue
        try:
            argv = shlex.split(command)
        except ValueError:
            continue
        if (len(argv) < 2 or Path(argv[1]) != runner
                or not any(flag == '--git-tree' or flag.startswith('--git-tree=') for flag in argv[2:])):
            continue
        report = {'check_id': f'check:{index}'}
        try:
            args = parser(exit_on_error=False).parse_args(argv[2:])
            if args.project.resolve() != project:
                raise ValueError('候选树检查须从当前任务仓库读取 Git 对象。')
            report.update(status='ready', test=args.path, candidates=[
                {'git_tree': tree, 'test_blob': blob} for tree, blob, _ in bindings(args)])
        except (OSError, ValueError, subprocess.SubprocessError) as exc:
            report.update(status='blocked', reason=str(exc))
        except (SystemExit, argparse.ArgumentError):
            report.update(status='blocked', reason='候选树检查的参数无效。')
        reports.append(report)
    return reports


def execution_environment(root, *, database=None):
    """Record the machine and mounts available to the exact bound check process."""
    paths = {'project': root, 'temporary': root / os.environ.get('TMPDIR', tempfile.gettempdir())}
    if database is not None:
        paths['database'] = database
    record = {'captured_at': datetime.now(timezone.utc).isoformat(), 'logical_cpus': os.cpu_count(), 'paths': {}}
    try:
        cpu = Path('/proc/cpuinfo').read_text(errors='replace')
        model = re.search(r'^model name\s*:\s*(.+)$', cpu, re.M)
        if model:
            record['cpu_model'] = model[1]
        memory = Path('/proc/meminfo').read_text()
        total = re.search(r'^MemTotal:\s*(\d+) kB$', memory, re.M)
        if total:
            record['memory_bytes'] = int(total[1]) * 1024
        record['mount_namespace'] = os.readlink('/proc/self/ns/mnt')
        mounts = []
        for line in Path('/proc/self/mountinfo').read_text(errors='replace').splitlines():
            before, _, after = line.partition(' - ')
            fields, detail = before.split(), after.split()
            if len(fields) >= 6 and len(detail) >= 3:
                mount = Path(re.sub(r'\\([0-7]{3})', lambda match: chr(int(match[1], 8)), fields[4]))
                mounts.append((mount, {'mount': str(mount), 'device': fields[2], 'filesystem': detail[0],
                                       'mount_options': fields[5]}))
        mounts.reverse()
        for name, path in paths.items():
            path = path.resolve()
            matching = [(mount, info) for mount, info in mounts if path.is_relative_to(mount)]
            if matching and path.exists():
                record['paths'][name] = {'path': str(path), **max(matching, key=lambda item: len(item[0].parts))[1]}
            else:
                record['paths'][name] = {'path': str(path), 'mount_status': 'unavailable'}
    except (OSError, RuntimeError) as exc:
        record['capture_error'] = str(exc)
    return record


def environment_problems(output, trees, required_paths):
    """Validate the environment envelope for each Git tree in a required check."""
    if not trees:
        return ['检查未绑定确切的 Git 树']
    reports = {}
    for line in output.splitlines():
        if line.startswith('check_environment='):
            try:
                row = json.loads(line.split('=', 1)[1])
            except ValueError:
                continue
            if isinstance(row, dict) and isinstance(row.get('git_tree'), str):
                reports[row['git_tree']] = row
    problems = []
    for tree in trees:
        row = reports.get(tree, {})
        if (not row or row.get('capture_error') or not _OID.fullmatch(str(row.get('test_blob', '')))
                or any(not isinstance(row.get(key), str) or not row[key] for key in ('captured_at', 'cpu_model', 'mount_namespace'))
                or any(type(row.get(key)) is not int or row[key] <= 0 for key in ('logical_cpus', 'memory_bytes'))):
            problems.append(f'Git 树 {tree} 缺少完整的同次运行硬件或挂载命名空间证据')
            continue
        paths = row.get('paths')
        for name in required_paths:
            path = paths.get(name) if isinstance(paths, dict) else None
            if (not isinstance(path, dict) or any(not isinstance(path.get(key), str) or not path[key]
                    for key in ('path', 'mount', 'device', 'filesystem', 'mount_options'))
                    or not Path(path['path']).is_absolute() or not Path(path['mount']).is_absolute()
                    or not Path(path['path']).is_relative_to(path['mount'])):
                problems.append(f'Git 树 {tree} 缺少 {name} 的实际路径和挂载证据')
    return problems


def run_bound(args, runner):
    try:
        candidates = bindings(args)
        flags = ['--path', args.path, '--runner', args.runner]
        for field in ('executable', 'manifest', 'target', 'scheme'):
            if value := getattr(args, field):
                flags.extend(['--' + field, value])
        for name in args.expect_rust_test:
            flags.extend(['--expect-rust-test', name])
        if args.runner == 'unittest':
            flags.append('--record-cargo-root')
            if args.show_cargo_output or args.observations or os.environ.get('AUTO_MONITER_CAPTURE_DATABASE') == '1':
                flags.append('--show-cargo-output')
        status = 0
        for tree, blob, entries in candidates:
            with tempfile.TemporaryDirectory(prefix='auto-moniter-check-tree-') as location:
                root = Path(location).resolve()
                materialize(args.project, tree, root, entries)
                print(f'git_tree={tree} test_blob={blob} project_root={root}', flush=True)
                environment = execution_environment(root)
                if args.setup_revision is not None:
                    path = root / args.path
                    source = test_setup_revision.revised_source(path.read_bytes(), args.setup_revision, blob)
                    revised_blob = test_setup_revision.object_id(source, blob)
                    path.write_bytes(source)
                    entries[args.path] = (entries[args.path][0], revised_blob)
                    print(f'test_setup_blob={revised_blob}', flush=True)
                argv = [sys.executable, str(runner), '--project', str(root), *flags]
                if args.observations:
                    path = root / args.path
                    source = test_observation.instrument(path.read_bytes(), args.observations)
                    observed_blob = test_setup_revision.object_id(source, blob)
                    path.write_bytes(source)
                    entries[args.path] = (entries[args.path][0], observed_blob)
                    print(f'test_observation_blob={observed_blob}', flush=True)
                result_code = _run_bound_test(argv, root, len(args.observations or ()), environment)
                print('check_environment=' + json.dumps({'git_tree': tree, 'test_blob': blob, **environment}), flush=True)
                verify(root, entries)
                print(f'git_tree={tree} exit_code={result_code} source_verified=true', flush=True)
                status = status or int(result_code != 0)
        return status
    except (OSError, ValueError, subprocess.SubprocessError, tarfile.TarError) as exc:
        print(f'无法执行候选树检查。{exc}', file=sys.stderr, flush=True)
        return 1


def _run_bound_test(argv, root, count, environment):
    observed = set()
    env = {**os.environ, 'RUST_TEST_NOCAPTURE': '1'} if count else None
    with subprocess.Popen(argv, cwd=root, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT if count else None,
                          text=True, errors='replace') as process:
        for line in process.stdout:
            print(line, end='', flush=True)
            if match := re.match(r'watcher_observation=(\d+) ', line):
                observed.add(int(match[1]))
            if line.startswith('watcher_database_path=') and 'database' not in environment['paths']:
                try:
                    name = json.loads(line.split('=', 1)[1])
                    if isinstance(name, str) and 0 < len(name) <= 4096 and '\0' not in name and Path(name).is_absolute():
                        captured = execution_environment(root, database=Path(name))
                        if captured.get('mount_namespace') == environment.get('mount_namespace'):
                            mount = captured['paths'].get('database')
                            if mount and 'filesystem' in mount:
                                environment['paths']['database'] = mount
                except ValueError:
                    pass
        code = process.wait()
    missing = sorted(set(range(1, count + 1)) - observed)
    if missing:
        print('观测日志缺少执行结果，序号为 ' + '、'.join(map(str, missing)), flush=True)
    return code or int(bool(missing))
