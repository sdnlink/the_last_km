"""Packaging must preserve the prior browser on checksum/path failures."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

SPEC = importlib.util.spec_from_file_location('browser_runtime', Path(__file__).resolve().parents[1] / 'tools/prepare-browser-runtime.py')
runtime = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(runtime)


class BrowserRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix='browser-packaging-')
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.patch = patch.object(runtime, 'ROOT', self.root)
        self.patch.start()
        self.addCleanup(self.patch.stop)
        (self.root / 'tools').mkdir()
        (self.root / 'target/browser-downloads').mkdir(parents=True)
        self.archive = self.root / 'target/browser-downloads/chrome-headless-shell-linux64-1.0.zip'
        self.destination = self.root / 'output/browser'

    def archive_with(self, extra=None):
        with zipfile.ZipFile(self.archive, 'w') as archive:
            archive.writestr('chrome-headless-shell-linux64/chrome-headless-shell', 'test executable')
            archive.writestr('chrome-headless-shell-linux64/LICENSE.headless_shell', 'test license')
            if extra:
                archive.writestr(extra, 'must not escape')
        entry = {'url': 'https://example.invalid/browser.zip', 'sha256': hashlib.sha256(self.archive.read_bytes()).hexdigest()}
        (self.root / 'tools/browser-runtime.lock.json').write_text(json.dumps({'version': '1.0', 'platforms': {'linux64': entry}}))

    def test_offline_stage_reuses_complete_version_and_preserves_license(self):
        self.archive_with()
        result = runtime.prepare(self.destination, 'linux64', True)
        self.assertEqual(result['version'], '1.0')
        self.assertTrue((self.destination / 'LICENSE.headless_shell').is_file())
        if os.name != 'nt':
            self.assertTrue((self.destination / 'chrome-headless-shell').stat().st_mode & 0o111)
        stamp = (self.destination / 'manifest.json').stat().st_mtime_ns
        runtime.prepare(self.destination, 'linux64', True)
        self.assertEqual((self.destination / 'manifest.json').stat().st_mtime_ns, stamp)

    def test_checksum_failure_preserves_old_browser(self):
        self.archive_with()
        self.destination.mkdir(parents=True)
        (self.destination / 'keep').write_text('old version')
        self.archive.write_bytes(b'changed archive')
        with self.assertRaisesRegex(ValueError, 'checksum differs'):
            runtime.prepare(self.destination, 'linux64', True)
        self.assertEqual((self.destination / 'keep').read_text(), 'old version')

    def test_archive_path_traversal_is_rejected_before_publication(self):
        self.archive_with('chrome-headless-shell-linux64/../../escape')
        with self.assertRaisesRegex(ValueError, 'Unexpected browser archive path'):
            runtime.prepare(self.destination, 'linux64', True)
        self.assertFalse(self.destination.exists())
        self.assertFalse((self.root / 'escape').exists())


if __name__ == '__main__':
    unittest.main()
