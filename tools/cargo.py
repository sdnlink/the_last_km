#!/usr/bin/env python3
"""Run Cargo, then discard obsolete local generations without discarding reusable dependencies."""
from pathlib import Path
import contextlib
import importlib.util
import json
import subprocess
import sys

root = Path(__file__).resolve().parent.parent
args = sys.argv[1:]
managed = args and args[0] in ('build', 'check', 'test', 'clippy', 'run')
options = {}
for index, arg in enumerate(args):
    for flag in ('--target-dir', '--manifest-path'):
        if arg == flag and index + 1 < len(args):
            options[flag] = args[index + 1]
        elif arg.startswith(flag + '='):
            options[flag] = arg.split('=', 1)[1]
lease = contextlib.nullcontext()
if managed:
    metadata_args = ['cargo', 'metadata', '--offline', '--no-deps', '--format-version=1']
    if '--manifest-path' in options:
        metadata_args += ['--manifest-path', options['--manifest-path']]
    metadata = json.loads(subprocess.check_output(metadata_args))
    target = Path(options.get('--target-dir', metadata['target_directory'])).resolve()
    spec = importlib.util.spec_from_file_location('cargo_cache', root / 'tools/cargo-cache.py')
    cache = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(cache)
    lease = cache.execution_lease(target)
with lease:
    code = subprocess.call(['cargo'] + args)
if managed:
    cleanup = [sys.executable, str(root / 'tools/cargo-cache.py'), '--apply']
    for flag, value in options.items():
        cleanup += [flag, value]
    # Receipts go to stderr; Cargo JSON stdout stays valid for artifact consumers.
    subprocess.run(cleanup, stdout=sys.stderr, stderr=sys.stderr)
sys.exit(code)
