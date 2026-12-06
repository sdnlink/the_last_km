import importlib.util
import json
import os
from pathlib import Path
import tempfile
import time
import unittest

spec = importlib.util.spec_from_file_location('cargo_cache', Path(__file__).resolve().parents[1] / 'tools/cargo-cache.py')
cache = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cache)

class CargoCacheTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.profile = Path(self.temp.name) / 'debug'
        (self.profile / 'deps').mkdir(parents=True)
        (self.profile / '.fingerprint').mkdir()
    def node(self, package, key, fingerprint, dependencies=(), artifact='rlib', stamp=1):
        directory = self.profile / '.fingerprint' / (package + '-' + key)
        directory.mkdir()
        raw = directory / 'lib-test'
        raw.write_text(fingerprint.to_bytes(8, 'little').hex())
        document = raw.with_suffix('.json')
        document.write_text(json.dumps({'target': 1, 'features': '[]', 'deps': [[0, name, False, value] for name, value in dependencies]}))
        os.utime(document, (stamp, stamp))
        output = self.profile / 'deps' / ('libtest-' + key + '.' + artifact if artifact else 'test-' + key)
        output.write_text('reusable artifact')
        return output, directory
    def test_retains_current_transitive_graph_and_check_artifacts_and_only_prunes_old_generations(self):
        dep, _ = self.node('dependency', 'a'*16, 10)
        old, old_fp = self.node('app', 'b'*16, 20, [('dependency', 10)], stamp=1)
        current, _ = self.node('app', 'c'*16, 30, [('dependency', 10)], stamp=2)
        check, _ = self.node('app', 'd'*16, 40, [('dependency', 10)], artifact='rmeta', stamp=3)
        executable, _ = self.node('app', 'e'*16, 50, [('dependency', 10)], artifact='', stamp=4)
        unknown = self.profile / 'deps' / 'user-owned.txt'
        unknown.write_text('keep')
        incremental = self.profile / 'incremental'
        incremental.mkdir()
        (incremental / 'session').write_text('obsolete')
        preview = cache.clean(self.profile, {'app'})
        self.assertGreater(preview['reclaimable_bytes'], 0)
        self.assertTrue(old.exists())
        applied = cache.clean(self.profile, {'app'}, apply=True)
        self.assertEqual(applied['removed_bytes'], preview['reclaimable_bytes'])
        for output in (dep, current, check, executable, unknown):
            self.assertTrue(output.exists(), output)
        self.assertFalse(old.exists())
        self.assertFalse(old_fp.exists())
        self.assertFalse(incremental.exists())
        self.assertEqual(cache.clean(self.profile, {'app'}, apply=True)['removed_bytes'], 0)
    def test_incomplete_graph_keeps_dependencies_and_active_cargo_lock_blocks_cleanup(self):
        output, _ = self.node('app', 'a'*16, 1, [('missing', 999)])
        self.assertEqual(cache.clean(self.profile, {'app'}, apply=True)['removed_bytes'], 0)
        self.assertTrue(output.exists())
        with cache.cargo_lock(self.profile):
            with self.assertRaisesRegex(RuntimeError, 'Cargo 正在使用'):
                cache.clean(self.profile, {'app'}, apply=True)
        self.assertTrue(output.exists())
    def test_symlinked_cache_directory_is_never_traversed(self):
        if os.name == 'nt':
            self.skipTest('requires symlink privilege')
        outside = Path(self.temp.name) / 'outside'
        outside.mkdir()
        (outside / 'keep').write_text('keep')
        (self.profile / 'deps').rmdir()
        (self.profile / 'deps').symlink_to(outside, target_is_directory=True)
        with self.assertRaisesRegex(RuntimeError, '符号链接'):
            cache.clean(self.profile, {'app'}, apply=True)
        self.assertTrue((outside / 'keep').exists())
