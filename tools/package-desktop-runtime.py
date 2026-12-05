"""Copy only native runtime assets; no Python/Ruby backend is distributed."""
import argparse
import json
import shutil
import subprocess
from pathlib import Path


def binary_prefix(data, old, new):
    """Relocate conda's padded C strings without moving ELF offsets."""
    result = bytearray(data)
    position = 0
    while True:
        match = data.find(old, position)
        if match < 0:
            break
        start = data.rfind(b'\0', 0, match) + 1
        end = data.find(b'\0', match)
        if end < 0:
            raise ValueError('unterminated binary prefix')
        padded_end = end
        while padded_end < len(data) and data[padded_end] == 0:
            padded_end += 1
        replacement = data[start:end].replace(old, new)
        if len(replacement) >= padded_end - start:
            raise ValueError('destination path exceeds the binary prefix padding')
        result[start:padded_end] = replacement + b'\0' * (padded_end - start - len(replacement))
        position = padded_end
    return bytes(result)


def package(source, destination, launcher):
    source, destination = source.resolve(), destination.resolve()
    old, new = str(source).encode(), str(destination).encode()
    modes = {}
    for record in (source / 'conda-meta').glob('*.json'):
        document = json.loads(record.read_text())
        for entry in document.get('paths_data', {}).get('paths', []):
            if entry.get('prefix_placeholder'):
                modes[entry['_path']] = entry.get('file_mode', 'text')

    def copy(item):
        relative = item.relative_to(source)
        output = destination / relative
        output.parent.mkdir(parents=True, exist_ok=True)
        if item.is_symlink():
            if output.exists() or output.is_symlink():
                output.unlink()
            target = item.readlink() if hasattr(item, 'readlink') else Path(__import__('os').readlink(item))
            output.symlink_to(str(target).replace(str(source), str(destination)))
        elif item.is_dir():
            for child in item.iterdir():
                copy(child)
        else:
            data = item.read_bytes()
            if old in data:
                data = binary_prefix(data, old, new) if data.startswith(b'\x7fELF') or modes.get(str(relative)) == 'binary' else data.replace(old, new)
            output.write_bytes(data)
            output.chmod(item.stat().st_mode & 0o777)

    destination.mkdir(parents=True, exist_ok=True)
    for item in (source / 'lib').iterdir():
        if item.is_file() and ('.so' in item.name):
            copy(item)
    for directory in ('gio', 'gdk-pixbuf-2.0', 'gtk-3.0', 'gstreamer-1.0', 'webkit2gtk-4.1', 'gbm', 'dri'):
        item = source / 'lib' / directory
        if item.exists():
            copy(item)
    for directory in ('glib-2.0', 'icons', 'themes', 'fontconfig', 'fonts', 'locale', 'licenses', 'gtk-3.0', 'X11', 'xkeyboard-config-2', 'gstreamer-1.0', 'gst-plugins-base', 'xml', 'zoneinfo', 'enchant-2', 'hunspell', 'hyphen'):
        item = source / 'share' / directory
        if item.exists():
            copy(item)
    for directory in ('etc', 'ssl'):
        if (source / directory).exists():
            copy(source / directory)
    copy(source / 'x86_64-conda-linux-gnu/sysroot/usr/share/licenses')
    for directory in ('lib64', 'usr/lib64'):
        location = source / 'x86_64-conda-linux-gnu/sysroot' / directory
        for item in location.iterdir():
            if item.is_file() and '.so' in item.name:
                copy(item)
    helpers = [source / 'bin' / name for name in ('bwrap', 'xdg-dbus-proxy')]
    for directory in ('webkit2gtk-4.1', 'gstreamer-1.0'):
        helpers.extend((source / 'libexec' / directory).glob('*Process'))
        if directory == 'gstreamer-1.0':
            helpers.extend((source / 'libexec' / directory).glob('*scanner'))
    helpers.extend(source / 'libexec' / name for name in ('gio-launch-desktop', 'at-spi-bus-launcher', 'at-spi2-registryd'))
    for item in helpers:
        if not item.is_file():
            continue
        copy(item)
        output = destination / item.relative_to(source)
        real = output.with_name(output.name + '.real')
        output.replace(real)
        # Number of directory components from the helper directory to AppDir.
        depth = len(output.parent.relative_to(destination.parent).parts)
        subprocess.run(['cc', '-O2', '-Wall', '-Wextra', '-Werror', '-DHELPER_DEPTH=' + str(depth), str(launcher), '-o', str(output)], check=True)
    (destination / 'source-packages.lock').write_text((Path(__file__).with_name('desktop-runtime.lock')).read_text())


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('source', type=Path)
    parser.add_argument('destination', type=Path)
    parser.add_argument('--launcher', type=Path, required=True)
    args = parser.parse_args()
    package(args.source, args.destination, args.launcher)
