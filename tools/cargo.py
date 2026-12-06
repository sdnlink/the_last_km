#!/usr/bin/env python3
"""Run Cargo, then discard obsolete local generations without discarding reusable dependencies."""
import importlib.util
from pathlib import Path
import subprocess
import sys

root = Path(__file__).resolve().parent.parent
args = sys.argv[1:]
code = subprocess.call(['cargo'] + args)
if args and args[0] in ('build', 'check', 'test', 'clippy', 'run'):
    cleanup = [sys.executable, str(root / 'tools/cargo-cache.py'), '--apply']
    for index, arg in enumerate(args):
        for flag in ('--target-dir', '--manifest-path'):
            if arg == flag and index + 1 < len(args):
                cleanup += [flag, args[index + 1]]
            elif arg.startswith(flag + '='):
                cleanup += [flag, arg.split('=', 1)[1]]
    # Receipts go to stderr; Cargo JSON stdout stays valid for artifact consumers.
    subprocess.run(cleanup, stdout=sys.stderr, stderr=sys.stderr)
sys.exit(code)
