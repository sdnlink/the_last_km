"""Probe controller check isolation before spending role or rework budgets."""
import errno
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile
import uuid

from auto_monitor.providers import ProviderError


def problem(host):
    """Return an actionable environment error; cache only a successful probe."""
    binary = shutil.which('bwrap')
    if not binary:
        return '控制器检查需要 Bubblewrap，请安装后使用 --resume 继续。'
    try:
        cache = host.run_dir / 'controller-cache'
        if cache.is_symlink() or cache.exists() and not cache.is_dir():
            raise ValueError('控制器编译缓存不能是符号链接或普通文件。')
        info = Path(binary).stat()
        identity = (binary, info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns)
        if getattr(host, '_controller_sandbox_identity', None) == identity:
            return ''
        with tempfile.TemporaryDirectory(prefix='.controller-probe-', dir=host.run_dir) as directory:
            scratch = Path(directory)
            targets = [host.run_dir / ('.controller-probe-' + uuid.uuid4().hex),
                       host.config.cwd / ('.controller-probe-' + uuid.uuid4().hex)]
            code = ('import errno\nfrom pathlib import Path\n'
                    f'Path({str(scratch / "writable")!r}).write_text("probe")\n'
                    f'for name in {[str(path) for path in targets]!r}:\n'
                    '    try:\n        Path(name).write_text("probe")\n'
                    f'    except OSError as error:\n        assert error.errno == {errno.EROFS}, error\n'
                    '    else:\n        raise RuntimeError("controller/source write boundary failed")\n')
            from auto_monitor.controller_checks import _command
            try:
                prepared = _command(host, shlex.join([sys.executable, '-I', '-c', code]),
                                    host.config.cwd, scratch, {})
                result = subprocess.run(prepared.argv, capture_output=True, text=True, timeout=10)
            finally:
                for target in targets:
                    target.unlink(missing_ok=True)
            if result.returncode:
                return '控制器检查沙箱不可用，请修复后使用 --resume 继续：' + (result.stderr or result.stdout)[-2000:]
        host._controller_sandbox_identity = identity
        return ''
    except (OSError, ValueError, ProviderError, subprocess.TimeoutExpired) as exc:
        return '控制器检查环境准备失败，请修复后使用 --resume 继续：' + str(exc)
