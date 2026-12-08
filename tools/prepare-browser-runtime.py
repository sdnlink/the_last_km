"""Stage the pinned offline browser at build time. No Python is shipped."""
import argparse
import hashlib
import json
import os
import platform
from pathlib import Path, PurePosixPath
import shutil
import stat
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parent.parent


def host_platform():
    system, machine = platform.system(), platform.machine().lower()
    if system == 'Windows' and machine in ('amd64', 'x86_64'):
        return 'win64'
    if system == 'Darwin':
        return 'mac-arm64' if machine in ('arm64', 'aarch64') else 'mac-x64'
    if system == 'Linux' and machine == 'x86_64':
        return 'linux64'
    raise ValueError(f'Unsupported bundled browser platform: {system}/{machine}')


def digest(path):
    value = hashlib.sha256()
    with path.open('rb') as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b''):
            value.update(chunk)
    return value.hexdigest()


def prepare(destination, selected, offline=False):
    lock = json.loads((ROOT / 'tools/browser-runtime.lock.json').read_text())
    entry = lock['platforms'][selected]
    executable = 'chrome-headless-shell.exe' if selected == 'win64' else 'chrome-headless-shell'
    destination = destination.resolve()
    manifest = {**entry, 'version': lock['version'], 'platform': selected, 'executable': executable}
    receipt = destination / 'manifest.json'
    if receipt.is_file() and json.loads(receipt.read_text()) == manifest and (destination / executable).is_file():
        return manifest
    cache = ROOT / 'target/browser-downloads'
    cache.mkdir(parents=True, exist_ok=True)
    archive = cache / f'chrome-headless-shell-{selected}-{lock["version"]}.zip'
    if not archive.is_file() or digest(archive) != entry['sha256']:
        if offline:
            raise ValueError(f'Pinned browser archive missing or checksum differs: {archive}')
        pending = archive.with_suffix('.download')
        try:
            subprocess.run(['curl', '--fail', '--location', '--retry', '2', '--connect-timeout', '20',
                            '--max-time', '300', '--output', str(pending), entry['url']], check=True)
            if digest(pending) != entry['sha256']:
                raise ValueError('Browser archive checksum differs from browser-runtime.lock.json')
            os.replace(pending, archive)
        finally:
            pending.unlink(missing_ok=True)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='browser-stage-', dir=destination.parent) as temporary:
        stage = Path(temporary) / 'browser'
        stage.mkdir()
        with zipfile.ZipFile(archive) as source:
            for item in source.infolist():
                relative = PurePosixPath(item.filename)
                if relative.parts[0] != f'chrome-headless-shell-{selected}' or '..' in relative.parts or '\\' in item.filename:
                    raise ValueError(f'Unexpected browser archive path: {item.filename}')
                mode = item.external_attr >> 16
                if stat.S_ISLNK(mode):
                    raise ValueError('Browser archive symlinks are not supported')
                target = stage.joinpath(*relative.parts[1:])
                if item.is_dir():
                    target.mkdir(parents=True, exist_ok=True)
                    continue
                target.parent.mkdir(parents=True, exist_ok=True)
                with source.open(item) as stream, target.open('wb') as output:
                    shutil.copyfileobj(stream, output)
                target.chmod((mode & 0o777) or 0o644)
        (stage / executable).chmod(0o755)
        if not (stage / 'LICENSE.headless_shell').is_file():
            raise ValueError('Browser redistribution license missing')
        (stage / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
        if destination.exists():
            shutil.rmtree(destination)
        os.replace(stage, destination)
    return manifest


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--destination', type=Path, required=True)
    parser.add_argument('--platform', choices=['linux64', 'win64', 'mac-arm64', 'mac-x64'])
    parser.add_argument('--offline', action='store_true')
    args = parser.parse_args()
    print(json.dumps(prepare(args.destination, args.platform or host_platform(), args.offline)))
