"""Share project build caches and reclaim regenerable data at idle boundaries."""
from pathlib import Path
import shutil
from functools import lru_cache


@lru_cache(maxsize=64)
def _tool_version(binary, size, modified, cwd, settings, environment):
    import os
    import subprocess
    try:
        result = subprocess.run([binary, '--version'], capture_output=True, text=True, timeout=5,
                                cwd=cwd, env={**os.environ, **dict(environment), 'RUSTUP_AUTO_INSTALL':'0'})
        return (result.stdout or result.stderr).strip()[:1000]
    except (OSError, subprocess.TimeoutExpired):
        return 'unavailable'


def build_key(cwd, *, environment=None, platform_kind='native'):
    """Stable across rounds; changes only with the actual build configuration."""
    import os
    import platform
    import hashlib
    import json
    env = dict(os.environ) if environment is None else {**os.environ, **environment}
    project = Path(cwd).resolve()
    rust = any((root/'Cargo.toml').is_file() for root in (project, *project.parents)) or any(
        (project/name).is_file() for name in
        ('src-tauri/Cargo.toml', 'rust-toolchain', 'rust-toolchain.toml', '.cargo/config', '.cargo/config.toml'))
    inputs = {}
    config_names = ('rust-toolchain', 'rust-toolchain.toml', '.cargo/config', '.cargo/config.toml') if rust else ()
    for name in config_names:
        path = Path(cwd)/name
        if path.is_file():
            inputs[name] = hashlib.sha256(path.read_bytes()).hexdigest()
    # Cargo merges configuration from ancestor directories and CARGO_HOME.
    # These inputs can change compiler flags, targets and dependency sources
    # even when the project's own configuration stays unchanged.
    cargo_home = Path(env.get('CARGO_HOME') or Path.home()/'.cargo').expanduser()
    if not cargo_home.is_absolute():
        cargo_home = project/cargo_home
    config_roots = [*(parent/'.cargo' for parent in project.parents), cargo_home] if rust else []
    for root in config_roots:
        for name in ('config', 'config.toml'):
            path = root/name
            if path.is_file():
                inputs[str(path)] = hashlib.sha256(path.read_bytes()).hexdigest()
    tools = {}
    rustup_settings = Path(env.get('RUSTUP_HOME', str(Path.home()/'.rustup')))/'settings.toml'
    settings = hashlib.sha256(rustup_settings.read_bytes()).hexdigest() if rust and rustup_settings.is_file() else ''
    if rust:
        inputs['rustup-settings'] = settings
    version_environment = tuple((name, env.get(name, '')) for name in
        ('PATH','RUSTUP_HOME','CARGO_HOME','RUSTUP_TOOLCHAIN'))
    native = rust or any((project/name).is_file() for name in ('CMakeLists.txt', 'Makefile', 'makefile', 'meson.build'))
    tool_names = ('cargo', 'rustc', 'cc') if rust else ('cc',) if native else ()
    for name in tool_names:
        found = shutil.which(name, path=env.get('PATH'))
        if found:
            path = Path(found).resolve()
            info = path.stat()
            # Preserve unset homes rather than injecting an empty override.
            actual_environment = tuple((key,value) for key,value in version_environment
                if value or key in env)
            version = _tool_version(found, info.st_size, info.st_mtime_ns, str(Path(cwd).resolve()), settings, actual_environment)
            tools[name] = [str(path), info.st_size, info.st_mtime_ns, version]
    environment_keys = ('CC', 'CXX', 'CFLAGS', 'LDFLAGS') if native else ()
    if rust:
        environment_keys += ('RUSTUP_TOOLCHAIN', 'RUSTFLAGS', 'CARGO_BUILD_TARGET')
    value = {'platform':platform.system(), 'machine':platform.machine(), 'tools':tools,
             'kind':platform_kind,
             'configuration':inputs, 'environment':{key:env.get(key, '') for key in environment_keys}}
    if platform_kind == 'container':
        value['image'] = env.get('AUTO_MONITOR_BUILD_IMAGE','')
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()[:24]

from auto_monitor.quota import tree_bytes
from auto_monitor.directions import Directions
from auto_monitor.paths import PROJECT_STATE
from auto_monitor.storage import write_json

LOCATION_FILE = 'worker-cache-location.json'
LAYOUT_FILE = 'build-cache-layout.json'
ORIGIN_FILE = 'build-origin.json'


def legacy_environment_matches(cache, key, kind='native'):
    import json
    path = cache/ORIGIN_FILE
    if path.is_symlink():
        raise ValueError('编译缓存环境记录不能通过符号链接读取。')
    if not path.exists():
        return True
    saved = json.loads(path.read_text())
    if not isinstance(saved, dict) or saved.get('version') != 1:
        raise ValueError('编译缓存环境记录格式无效。')
    keys = saved.get('keys')
    if isinstance(keys, dict):
        return keys.get(kind) == key
    if not isinstance(saved.get('key'), str):
        raise ValueError('编译缓存环境记录格式无效。')
    return saved['key'] == key


def directory(cwd, run):
    """Keep build caches in the project; read only this run's migration binding."""
    return project_directory(cwd, run, Path(PROJECT_STATE)/'worker-cache', LOCATION_FILE)


def project_directory(cwd, run, relative, location_file):
    """Validate a project-local runtime directory and its migration binding."""
    cwd = Path(cwd).resolve()
    base = cwd / relative
    saved = Directions(run).read(location_file)
    if saved and (saved.get('version') != 1 or not isinstance(saved.get('path'), str)):
        raise ValueError('Worker 目录绑定格式无效。')
    path = Path(saved['path']) if saved else base
    if saved and (saved.get('version') != 1 or not path.is_absolute()
                  or not path.is_relative_to(base) or '..' in path.parts):
        raise ValueError(f'Worker 目录绑定须位于当前项目的 {relative} 内。')
    for ancestor in (path, *path.parents):
        if ancestor == cwd:
            break
        if ancestor.is_symlink():
            raise ValueError('项目 Worker 目录不能通过符号链接指向其他位置。')
    return path


def prepare(cwd, run):
    """Migrate an idle run's old cache without deleting data or invalidating old paths."""
    return migrate_directory(run, 'worker-cache', directory(cwd, run), LOCATION_FILE)


def migrate_directory(run, legacy_name, destination, location_file):
    """Move idle runtime data, keeping historical absolute references usable."""
    import tempfile

    legacy = Path(run) / legacy_name
    if legacy.is_dir() and not legacy.is_symlink():
        destination.parent.mkdir(parents=True, exist_ok=True)
        if destination.exists():
            parent = destination / 'migrated'
            if parent.is_symlink():
                raise ValueError('迁移目录不能通过符号链接指向其他位置。')
            parent.mkdir(exist_ok=True)
            destination = Path(tempfile.mkdtemp(prefix=Path(run).name+'-', dir=parent)) / 'cache'
        write_json(Path(run)/location_file, {'version':1, 'path':str(destination)}, durable=True)
        shutil.move(str(legacy), str(destination))
        legacy.symlink_to(destination, target_is_directory=True)
    else:
        destination.mkdir(parents=True, exist_ok=True)
        if not legacy.exists() and not legacy.is_symlink() and Directions(run).read(location_file):
            legacy.symlink_to(destination, target_is_directory=True)
    return destination


def cargo_target(cwd, run):
    cache = directory(cwd, run)
    key = build_key(cwd)
    if (not (cache/'target').exists() and (cache/'cargo-target').is_dir()
            and legacy_environment_matches(cache, key)):
        target = cache/'cargo-target'
    else:
        target = cache/'profiles'/key/'target'
    for path in (target, *target.parents):
        if path == cache:
            break
        if path.is_symlink():
            raise ValueError('编译缓存不能通过符号链接访问。')
    return target


def build_layout(cwd, run):
    """Stable project targets: invocation/round IDs never enter their paths."""
    cache = directory(cwd, run)
    saved = Directions(run).read(LAYOUT_FILE)
    if saved and (set(saved) != {'version','container_target'} or saved['version'] != 1
                  or not isinstance(saved['container_target'],str)):
        raise ValueError('共享构建缓存配置格式无效。')
    key = build_key(cwd, platform_kind='container')
    container = (Path(saved['container_target']) if saved and legacy_environment_matches(cache, key, 'container')
                 else cache/'profiles'/key/'container-target')
    if (not container.is_absolute() or not container.is_relative_to(cache) or container == cache
            or '..' in container.parts):
        raise ValueError('容器构建缓存必须位于项目共享缓存目录内。')
    for path in (container, *container.parents):
        if path == cache:
            break
        if path.is_symlink():
            raise ValueError('容器构建缓存不能通过符号链接访问。')
    native = cargo_target(cwd,run)
    if container.is_relative_to(native) or native.is_relative_to(container):
        raise ValueError('宿主与容器须使用独立的构建缓存。')
    return {'native_target':str(native), 'container_target':str(container)}


def mark_used(cwd, run):
    """Remember actual Worker use without mutating cache on read-only queries."""
    cache = directory(cwd, run)
    cache.mkdir(parents=True, exist_ok=True)
    origin = cache/ORIGIN_FILE
    if origin.is_symlink():
        raise ValueError('编译缓存环境记录不能通过符号链接读取。')
    if not origin.exists():
        write_json(origin, {'version':1,'keys':{'native':build_key(cwd),
                   'container':build_key(cwd,platform_kind='container')}}, durable=True)
    marker = cache/'.last-used'
    if marker.is_symlink():
        raise ValueError('编译缓存使用记录不能是符号链接。')
    marker.touch()


def evidence_paths(state, records=()):
    messages = [state.get('worker_report') or {}]
    messages.extend(row.get('watcher_result', {}).get('protocol', {})
                    for row in (state.get('routing') or {}).get('records', []))
    messages.extend(getattr(row, 'watcher_result', {}).get('protocol', {}) for row in records)
    paths = set()
    for message in messages:
        for result in message.get('execution_results', []):
            for name in [result.get('stdout'), result.get('stderr'), *result.get('artifacts', [])]:
                if isinstance(name, str) and Path(name).is_absolute():
                    paths.add(Path(name))
        for name in message.get('evidence', []):
            if isinstance(name, str) and Path(name).is_absolute():
                paths.add(Path(name))
    return paths


def trim_incremental(run, size, limit, *, protected=()):
    """Keep binaries, dependency objects, logs and all declared evidence intact."""
    cache = run / 'worker-cache'
    removed = []
    if size < limit * 4 // 5 or cache.is_symlink() or not cache.is_dir():
        return size, removed
    for target_name in ('target', 'cargo-target'):
        target = cache / target_name
        if target.is_symlink() or not target.is_dir():
            continue
        # Cargo can put profiles directly below target or below a target triple.
        profiles = [target]
        profiles.extend(path for path in target.iterdir()
                        if path.is_dir() and not path.is_symlink() and path.name not in ('debug', 'release'))
        for parent in profiles:
            for profile_name in ('debug', 'release'):
                profile = parent / profile_name
                incremental = profile / 'incremental'
                if (profile.is_symlink() or incremental.is_symlink() or not incremental.is_dir()
                        or any(path == incremental or path.is_relative_to(incremental) for path in protected)):
                    continue
                reclaimed = tree_bytes(incremental)
                if not reclaimed:
                    continue
                shutil.rmtree(incremental)
                removed.append(str(incremental.relative_to(run)))
                size = max(0, size - reclaimed)
                if size < limit * 4 // 5:
                    return size, removed
    return size, removed


def ready_to_resume(run, state):
    """Check/trim an idle checkpoint without racing a newly launched Watcher."""
    from auto_monitor.directions import Directions
    from auto_monitor.workspace import LockError, file_lock

    limit = (state.get('usage') or {}).get('max_run_bytes', 0)
    if not limit:
        return True
    try:
        with file_lock(run / 'supervisor.lock'):
            size = tree_bytes(run)
            journal = Directions(run).read('protocol-pipeline.json', 16*1024*1024)
            if state.get('pipeline_mode') == 'protocol':
                size, _ = trim_incremental(run, size, limit, protected=evidence_paths(journal))
            return size < limit
    except LockError:
        return False
