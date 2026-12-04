#!/usr/bin/env python3
"""Run an existing Tauri binary with its compatible Linux runtime image."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys


def command(binary, project, home, image, app_args, environment, *, check=False):
    binary, project, home = map(lambda p: Path(p).resolve(), (binary, project, home))
    if not binary.is_file() or not binary.is_relative_to(project):
        raise ValueError('desktop 二进制必须是项目目录内的现有文件。')
    argv = ['docker', 'run', '--rm', '--init', '--name', f'auto-monitor-desktop-{os.getpid()}',
            '--user', f'{os.getuid()}:{os.getgid()}', '--cap-drop=ALL',
            '--security-opt=no-new-privileges', '--shm-size=256m',
            '--mount', f'type=bind,source={project},target={project},readonly',
            '--mount', f'type=bind,source={home},target=/runtime-home',
            '--workdir', str(project), '--env', 'HOME=/runtime-home',
            '--env', 'XDG_RUNTIME_DIR=/runtime-home/run',
            '--env', 'XDG_DATA_HOME=/runtime-home/data',
            '--env', 'WEBKIT_DISABLE_COMPOSITING_MODE=1',
            '--env', 'WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1']
    display = environment.get('DISPLAY')
    if display:
        if not display.startswith(':'):
            raise ValueError('运行入口目前支持本机 X11 DISPLAY，例如 :0。')
        argv += ['--env', f'DISPLAY={display}', '--mount',
                 'type=bind,source=/tmp/.X11-unix,target=/tmp/.X11-unix,readonly']
        authority = Path(environment.get('XAUTHORITY') or Path.home()/'.Xauthority')
        if authority.is_file():
            argv += ['--mount', f'type=bind,source={authority.resolve()},target=/runtime-xauth,readonly',
                     '--env', 'XAUTHORITY=/runtime-xauth']
    elif not check and not any(arg in ('--help', '-h') for arg in app_args):
        raise ValueError('未找到图形显示，请在桌面终端运行，或设置可用的 DISPLAY。')
    # Input file arguments retain their absolute paths. Do not expose all HOME.
    for index, arg in enumerate(app_args[:-1]):
        if arg in ('--task-file', '--module-config'):
            path = Path(app_args[index+1]).resolve()
            if not path.is_file():
                raise ValueError(f'输入文件不存在：{path}')
            app_args = list(app_args)
            app_args[index+1] = str(path)
            if not path.is_relative_to(project):
                argv += ['--mount', f'type=bind,source={path},target={path},readonly']
    argv += ['--entrypoint', '/usr/bin/ldd' if check else str(binary), image]
    return argv + ([str(binary)] if check else list(app_args))


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    split = argv.index('--') if '--' in argv else len(argv)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--project', type=Path, required=True)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--image', default='auto-monitor-tauri-worker:window')
    parser.add_argument('--check-libs', action='store_true')
    args = parser.parse_args(argv[:split])
    app_args = argv[split+1:]
    try:
        if not shutil.which('docker'):
            raise ValueError('没有找到 Docker；此入口使用兼容运行镜像，不修改宿主 glibc。')
        probe = subprocess.run(['docker', 'image', 'inspect', args.image], stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL)
        if probe.returncode:
            raise ValueError(f'兼容运行镜像不可用：{args.image}')
        home = args.project.resolve()/'.auto-monitor/desktop-runtime'
        home.mkdir(parents=True, exist_ok=True)
        (home/'run').mkdir(mode=0o700, exist_ok=True)
        cmd = command(args.binary, args.project, home, args.image, app_args, os.environ,
                      check=args.check_libs)
        if args.check_libs:
            result = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            print(result.stdout, end='')
            return result.returncode or int('not found' in result.stdout)
        child = subprocess.Popen(cmd)
        try:
            return child.wait()
        except KeyboardInterrupt:
            return 130
        finally:
            subprocess.run(['docker', 'stop', '--time', '3', f'auto-monitor-desktop-{os.getpid()}'],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        print(f'desktop 启动失败：{error}', file=sys.stderr)
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
