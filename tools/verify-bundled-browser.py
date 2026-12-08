"""Verify the actual redistributed browser starts without a local Chrome install."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

parser = argparse.ArgumentParser()
parser.add_argument('--directory', type=Path, required=True)
parser.add_argument('--receipt', type=Path, required=True)
args = parser.parse_args()
manifest = json.loads((args.directory / 'manifest.json').read_text())
binary = (args.directory / manifest['executable']).resolve()
with tempfile.TemporaryDirectory(prefix='auto-monitor-browser-verify-') as profile:
    result = subprocess.run([str(binary), '--no-first-run', '--disable-gpu', '--password-store=basic', '--use-mock-keychain',
                             f'--user-data-dir={profile}', '--dump-dom',
                             'data:text/html,<title>Auto Monitor offline browser</title><p>offline-preview-ready</p>'],
                            capture_output=True, timeout=30, text=True, errors='replace')
    if result.returncode or 'offline-preview-ready' not in result.stdout:
        raise RuntimeError(f'Bundled browser failed: {result.returncode} {result.stderr[-4000:]}')
args.receipt.parent.mkdir(parents=True, exist_ok=True)
args.receipt.write_text(json.dumps({'passed': True, 'version': manifest['version'],
                                  'platform': manifest['platform'], 'binary': str(binary),
                                  'offline_dom': True}, indent=2) + '\n')
print(args.receipt)
