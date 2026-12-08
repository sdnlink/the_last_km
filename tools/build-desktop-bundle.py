"""Create a native executable with a relocatable, private GUI runtime payload."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile

MAGIC = b'AUTO_MONITOR_NATIVE_V1'


def build(distribution, bootstrap, output):
    distribution = distribution.resolve()
    browser = distribution / 'browser'
    if not (browser / 'manifest.json').is_file() or not (browser / 'chrome-headless-shell').is_file():
        raise ValueError('Bundled headless browser missing; run tools/prepare-browser-runtime.py first')
    runtime = distribution / 'runtime'
    prefix = str(runtime).encode()
    entries = [str(runtime)]
    for path in sorted(runtime.rglob('*')):
        if path.is_symlink() or not path.is_file():
            continue
        data = path.read_bytes()
        if prefix in data:
            mode = 'B' if data.startswith(b'\x7fELF') else 'T'
            entries.append(mode + ' ' + str(path.relative_to(distribution)))
    (distribution / '.runtime-relocation').write_text('\n'.join(entries)+'\n')
    with tempfile.TemporaryDirectory(prefix='auto-monitor-bundle-', dir=output.parent) as temporary:
        payload = Path(temporary) / 'payload.tar.gz'
        subprocess.run(['tar', '--sort=name', '--mtime=@0', '--owner=0', '--group=0', '--numeric-owner',
                        '-czf', str(payload), '-C', str(distribution), 'auto-monitor-desktop',
                        'libexec', 'runtime', 'browser', '.runtime-relocation', 'build-environment.txt'], check=True)
        digest = hashlib.sha256()
        with payload.open('rb') as stream:
            for chunk in iter(lambda: stream.read(1024*1024), b''):
                digest.update(chunk)
        pending = Path(temporary) / 'native.run'
        with pending.open('wb') as target:
            with bootstrap.open('rb') as source:
                shutil.copyfileobj(source, target)
            with payload.open('rb') as source:
                shutil.copyfileobj(source, target)
            target.write(MAGIC + struct.pack('<Q', payload.stat().st_size) + digest.hexdigest().encode('ascii'))
        pending.chmod(0o755)
        os.replace(pending, output)
    print(str(output))


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('distribution', type=Path)
    parser.add_argument('bootstrap', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    build(args.distribution, args.bootstrap, args.output)
