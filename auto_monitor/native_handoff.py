# AM-CONTRACT ENTRY-06: 使用同一绑定事务接收 JSON 文件或翻译后的配置。 验收 ENTRY1。
# AM-CONTRACT COMP-01: 解析明确指定的原生程序或从 PATH 查找，不启动角色。 验收 COMPAT1。
# AM-CONTRACT COMP-02: 以结构化参数请求绑定的原生数据目录和任务。 验收 COMPAT2。
# AM-CONTRACT COMP-03: 只读校验运行目录映射、版本和任务编号。 验收 COMPAT2。
# AM-CONTRACT COMP-04: 用稳定运行标识创建或续接，绑定成功后才启动。 验收 COMPAT1。
# AM-CONTRACT COMP-05: 只把状态、监视、暂停、停止和继续转给原生控制器。 验收 COMPAT2。
# AM-CONTRACT COMP-06: 识别待迁移的 Python 检查点，拒绝仍由旧执行器占用的运行。 验收 COMPAT3。
"""Process and checkpoint adapter for the native task controller."""
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

from auto_monitor.paths import default_run_dir, private_directory
from auto_monitor.storage import write_json

BINDING = 'native-task.json'


def default_data_dir():
    root = os.environ.get('AUTO_MONITOR_DATA_DIR')
    if root:
        return Path(root).expanduser() / 'native'
    if sys.platform == 'win32':
        local = os.environ.get('LOCALAPPDATA')
        if not local:
            raise ValueError('无法确定数据目录，请指定 --native-data-dir 或 --data-dir')
        home = Path(local)
    elif sys.platform == 'darwin':
        home = Path.home() / 'Library' / 'Application Support'
    else:
        home = Path(os.environ.get('XDG_DATA_HOME') or (Path.home() / '.local' / 'share'))
    return home / 'auto-monitor' / 'native'


def binary(name):
    key = 'AUTO_MONITOR_NATIVE_' + name.rsplit('-', 1)[-1].upper()
    override = os.environ.get(key)
    path = shutil.which(override or name)
    if path is None and not override:
        source = Path(__file__).resolve().parent.parent
        if (source / 'crates' / name / 'Cargo.toml').is_file():
            executable = name + ('.exe' if os.name == 'nt' else '')
            for profile in ('release', 'debug'):
                path = shutil.which(str(source / 'target' / profile / executable))
                if path:
                    break
    if path is None:
        raise ValueError(f'无法找到 {name}，请安装原生程序或设置 {key} 指向可执行文件')
    return str(Path(path).absolute())


def task_command(binding, action, *options, capture=False):
    cmd = [binary('auto-monitor-cli'), 'tasks', action]
    if binding.get('data_dir'):
        cmd.extend(('--data-dir', binding['data_dir']))
    if binding.get('task'):
        cmd.extend(('--task', binding['task']))
    cmd.extend(options)
    result = subprocess.run(cmd, text=True, capture_output=capture)
    if not capture:
        return result.returncode
    if result.returncode != 0:
        raise ValueError(result.stderr.split('Usage:', 1)[0].strip() or '原生任务请求失败')
    return json.loads(result.stdout)


def read_binding(run_dir):
    try:
        with (run_dir.expanduser() / BINDING).open(encoding='utf-8') as stream:
            saved = json.load(stream)
    except FileNotFoundError:
        return None
    if (not isinstance(saved, dict) or saved.get('version') != 1
            or not isinstance(saved.get('data_dir'), str) or not Path(saved['data_dir']).is_absolute()
            or not isinstance(saved.get('task'), str) or not re.fullmatch(r'task-[1-9][0-9]*', saved['task'])):
        raise ValueError('原生任务映射无效，请保留运行目录并核对 native-task.json')
    return saved


@contextmanager
def python_legacy_dir(run_dir):
    if not (run_dir / 'state.json').is_file():
        yield False
        return
    import fcntl

    with ExitStack() as files:
        for name in ('guardian.lock', 'supervisor.lock'):
            try:
                lock = files.enter_context((run_dir / name).open('rb'))
            except FileNotFoundError:
                continue
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise ValueError('旧 Python 控制器仍持有此任务，请停止旧任务后再迁移') from error
        yield True


def run(args, document=None):
    if args.resume and not args.run_dir:
        raise ValueError('--resume requires --run-dir')
    run_dir = (args.run_dir or default_run_dir(args.cwd)).expanduser().resolve()
    existing = read_binding(run_dir)
    if existing:
        if args.native_task or not args.resume:
            raise ValueError('运行目录已绑定原生任务，请用 --resume 继续，配置修订请使用原生任务操作')
        return control(existing, 'continue')
    if document is None:
        if not args.native_task:
            raise ValueError('旧运行目录需要原生角色和项目配置')
        document = json.loads(args.native_task.expanduser().read_text(encoding='utf-8'))
    binary('auto-monitor-cli')
    if not isinstance(document, dict):
        raise ValueError('原生任务配置须为 JSON 对象')
    data_dir = (args.native_data_dir or default_data_dir()).expanduser().resolve()
    if data_dir == run_dir or data_dir.is_relative_to(run_dir):
        raise ValueError('兼容运行目录和原生任务数据目录需要分别指定')
    if not run_dir.exists():
        private_directory(run_dir)
    with python_legacy_dir(run_dir) as legacy:
        if legacy != args.resume:
            raise ValueError('迁移旧检查点须使用 --resume；新任务使用空的 --run-dir')
        with tempfile.TemporaryDirectory(prefix='auto-monitor-native-input-') as request_dir:
            path = Path(request_dir) / 'request.json'
            write_json(path, {'run_dir': str(run_dir), 'legacy': legacy, 'input': document}, mode=0o600)
            task = task_command({'data_dir': str(data_dir)}, 'compatibility-create',
                                '--file', str(path), capture=True)
        binding = {'version': 1, 'task': task['id'], 'data_dir': str(data_dir)}
        write_json(run_dir / BINDING, binding, durable=True, mode=0o600)
    return control(binding, 'continue')


def control(binding, action, *, once=False, interval=None):
    if action in ('status', 'watch'):
        cmd = [binary('auto-monitor-cli'), action, '--data-dir', binding['data_dir'],
               '--task', binding['task']]
        if action == 'watch':
            if once:
                cmd.extend(('--iterations', '1'))
            if interval is not None:
                milliseconds = round(interval * 1000)
                if not 100 <= milliseconds <= 60000:
                    raise ValueError('原生巡检间隔须为 0.1–60 秒')
                cmd.extend(('--interval-ms', str(milliseconds)))
        return subprocess.run(cmd).returncode
    return task_command(binding, action)
