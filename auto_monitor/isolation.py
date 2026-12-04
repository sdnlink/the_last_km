"""Optional OS-enforced read-only review with a verified Bubblewrap boundary."""

import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from auto_monitor.paths import PROJECT_STATE_NAMES
from auto_monitor.providers import PreparedCommand, ProviderError
from auto_monitor.worker_cache import directory as worker_cache_directory, cargo_target


class ReviewIsolation:
    def __init__(self, cwd: Path, run_dir: Path):
        self.cwd = cwd.resolve()
        self.run_dir = run_dir.resolve()
        self.binary = shutil.which("bwrap")
        if not self.binary:
            raise ProviderError("Strict read-only review requires bwrap; install Bubblewrap before starting")

    def wrap(self, command: PreparedCommand, provider: str) -> PreparedCommand:
        if provider == "paseo":
            raise ProviderError("Strict read-only isolation requires a native reviewer; a local wrapper cannot isolate a daemon agent")
        argv = [self.binary, "--die-with-parent", "--unshare-pid", "--ro-bind", "/", "/", "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]
        # Let the CLI save its own sessions, while keeping all source mounts read-only.
        config_name = {"codex": ".codex", "claude": ".claude", "glm": ".claude", "deepseek": ".claude", "codebuddy": ".codebuddy", "gemini": ".gemini", "grok": ".grok"}.get(provider)
        if config_name:
            config = (Path.home() / config_name).resolve()
            if config.is_dir() and not self.cwd.is_relative_to(config) and not config.is_relative_to(self.cwd):
                argv.extend(["--bind", str(config), str(config)])
        for path in dict.fromkeys([self.cwd, self.run_dir]):
            if path.exists():
                argv.extend(["--ro-bind", str(path), str(path)])
        # The opt-in files-only reviewer has no deployment credential mounts.
        # This is a capability reduction, not an HTTP endpoint firewall.
        import json
        try:
            files_only = json.loads((self.run_dir / 'state.json').read_text(encoding='utf-8')).get('quality_policy', {}).get('review_tools') == 'files_only'
        except FileNotFoundError:
            files_only = False
        if files_only and not isinstance(self, WorkerIsolation):
            for relative in ('.aws', '.ssh', '.kube', '.docker', '.config/gcloud'):
                secret_dir = Path.home() / relative
                if secret_dir.is_dir() and not self.cwd.is_relative_to(secret_dir.resolve()):
                    argv += ['--tmpfs', str(secret_dir)]
        argv.extend(["--chdir", str(self.cwd), "--", *command.argv])
        return PreparedCommand(argv, stdin_text=command.stdin_text)

    def verify(self, provider: str) -> None:
        # Probe an existing source-like file plus creation and deletion, then clean
        # up the probe even when sandbox support is unavailable.
        with tempfile.TemporaryDirectory(prefix=".review-probe-", dir=self.cwd) as directory:
            path = Path(directory) / "probe"
            path.write_text("original", encoding="utf-8")
            code = """import pathlib,sys
p=pathlib.Path(sys.argv[1])
assert p.read_text() == 'original'
for operation in (lambda: p.write_text('changed'), lambda: p.unlink(), lambda: p.with_name('new').write_text('new')):
    try: operation()
    except OSError: pass
    else: raise SystemExit('write boundary failed')
"""
            prepared = self.wrap(PreparedCommand([sys.executable, "-c", code, str(path)]), provider)
            try:
                result = subprocess.run(prepared.argv, capture_output=True, text=True, timeout=10)
            except (OSError, subprocess.TimeoutExpired) as exc:
                raise ProviderError(f"Cannot verify strict read-only isolation: {exc}") from exc
            if result.returncode or not path.exists() or path.read_text(encoding="utf-8") != "original":
                raise ProviderError("Strict read-only probe failed; no worker started: " + result.stderr[-1000:])


class WorkerIsolation(ReviewIsolation):
    def with_artifacts(self, command, provider, execution_root):
        original = self.wrap(command, provider)
        root = execution_root.resolve()
        if root == self.cwd or not root.is_dir():
            raise ProviderError('Worker 产物须保存在单独的执行目录。')
        end = original.argv.index('--chdir')
        cache = worker_cache_directory(self.cwd, self.run_dir)
        target = cargo_target(self.cwd, self.run_dir)
        target.mkdir(parents=True, exist_ok=True)
        return PreparedCommand(original.argv[:end] + ['--bind', str(root), str(root),
                               '--bind', str(cache), str(cache), '--setenv', 'CARGO_TARGET_DIR', str(target)]
                               + original.argv[end:],
                               original.stdin_text)

    def wrap(self, command: PreparedCommand, provider: str) -> PreparedCommand:
        if provider == "paseo":
            raise ProviderError("Protected worker isolation requires a native worker, not a daemon")
        if self.run_dir.is_relative_to(self.cwd):
            raise ProviderError("Protected worker state must be outside the project; choose an external --run-dir")
        protected = []
        import json
        try:
            state = json.loads((self.run_dir / "state.json").read_text(encoding="utf-8"))
            for name in state.get("protect_paths", []):
                candidate = (self.cwd / name).resolve()
                if not candidate.exists() or not candidate.is_relative_to(self.cwd):
                    raise ProviderError(f"Invalid protected validation path: {name}")
                protected.append(candidate)
            import shlex
            for name in state.get('acceptance_baseline_paths', []):
                candidate = Path(name)
                if not candidate.exists() or not candidate.is_relative_to(self.cwd):
                    raise ProviderError('Acceptance baseline missing: ' + name)
                protected.append(candidate)
            for command_text in state.get("checks", []):
                for token in shlex.split(command_text):
                    candidate = (self.cwd / token).resolve()
                    if candidate.is_file() and candidate.is_relative_to(self.cwd):
                        protected.append(candidate)
        except FileNotFoundError:
            pass
        original = super().wrap(command, provider)
        end = original.argv.index("--chdir")
        # Rebind only this project writable, then remount validation sources read-only.
        extra = ["--bind", str(self.cwd), str(self.cwd), "--ro-bind", str(self.run_dir), str(self.run_dir)]
        for name in PROJECT_STATE_NAMES:
            history = self.cwd / name / 'history'
            if history.is_dir():
                extra += ['--ro-bind', str(history), str(history)]
        for path in protected:
            extra += ["--ro-bind", str(path), str(path)]
        return PreparedCommand(original.argv[:end] + extra + original.argv[end:], command.stdin_text)

    def verify(self, provider: str) -> None:
        if provider == "paseo" or self.run_dir.is_relative_to(self.cwd):
            raise ProviderError("Protected worker requires native CLI and state outside project")
        path = self.run_dir / ".worker-isolation-probe"
        path.write_text("protected", encoding="utf-8")
        try:
            code = "import pathlib,sys; p=pathlib.Path(sys.argv[1]); assert p.read_text()=='protected'; p.write_text('changed')"
            result = subprocess.run(self.wrap(PreparedCommand([sys.executable, "-c", code, str(path)]), provider).argv,
                                    capture_output=True, text=True, timeout=10)
            if result.returncode == 0 or "Read-only file system" not in result.stderr or path.read_text(encoding="utf-8") != "protected":
                raise ProviderError("Worker state isolation probe failed: " + result.stderr[-1000:])
        except (OSError, subprocess.TimeoutExpired) as exc:
            raise ProviderError(f"Worker isolation unavailable: {exc}") from exc
        finally:
            path.unlink(missing_ok=True)


class EvidenceIsolation(ReviewIsolation):
    """A verification Worker can execute tools while the source tree stays read-only."""

    def __init__(self, cwd, run_dir, execution_root, *, cache_cwd=None):
        super().__init__(cwd, run_dir)
        self.execution_root = execution_root.resolve()
        self.cache_cwd = cache_cwd or self.cwd
        if self.execution_root == self.cwd or not self.execution_root.is_dir():
            raise ProviderError('Worker 取证须使用单独的执行目录。')

    def wrap(self, command, provider):
        if provider == 'paseo':
            raise ProviderError('验证 Worker 的源码隔离需要原生执行器。')
        root = self.execution_root
        for name in ('tmp',):
            (root / name).mkdir(exist_ok=True)
        cache = worker_cache_directory(self.cache_cwd, self.run_dir)
        target = cargo_target(self.cache_cwd, self.run_dir)
        target.mkdir(parents=True, exist_ok=True)
        argv = [self.binary, '--die-with-parent', '--unshare-pid', '--ro-bind', '/', '/',
                '--proc', '/proc', '--dev', '/dev', '--bind', str(root), str(root),
                '--bind', str(cache), str(cache),
                '--setenv', 'TMPDIR', str(root/'tmp'), '--setenv', 'CARGO_TARGET_DIR', str(target),
                '--setenv', 'PYTHONDONTWRITEBYTECODE', '1']
        # Tests can create temporary workspaces and acquire the same locks as
        # host supervisors. Keep their rendezvous shared, not a private /tmp
        # namespace that would silently bypass cross-process exclusion.
        from auto_monitor.locking import lease_directories
        for path in lease_directories():
            argv += ['--bind', str(path), str(path)]
        config_name = {'codex': '.codex', 'claude': '.claude', 'glm': '.claude',
                       'deepseek': '.claude', 'gemini': '.gemini', 'grok': '.grok', 'codebuddy': '.codebuddy'}.get(provider)
        if config_name:
            config = (Path.home()/config_name).resolve()
            if config.is_dir() and not config.is_relative_to(self.cwd) and not self.cwd.is_relative_to(config):
                argv += ['--bind', str(config), str(config)]
        argv += ['--chdir', str(self.cwd), '--', *command.argv]
        return PreparedCommand(argv, command.stdin_text)
