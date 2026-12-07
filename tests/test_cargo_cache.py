import importlib.util
import json
import os
from pathlib import Path
import tempfile
import subprocess
import sys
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
    def test_running_tests_keep_old_executables_until_the_execution_lease_is_released(self):
        old, old_fp = self.node('app', 'b'*16, 20, artifact='', stamp=1)
        current, _ = self.node('app', 'c'*16, 30, artifact='', stamp=2)
        with cache.execution_lease(self.profile.parent):
            with cache.execution_lease(self.profile.parent):
                with self.assertRaisesRegex(RuntimeError, '验证仍在运行'):
                    cache.clean(self.profile, {'app'}, apply=True)
            self.assertTrue(old.exists())
            self.assertTrue(old_fp.exists())
        self.assertGreater(cache.clean(self.profile, {'app'}, apply=True)['removed_bytes'], 0)
        self.assertFalse(old.exists())
        self.assertTrue(current.exists())
    def test_a_separate_running_process_blocks_cleanup_of_nested_target_profiles(self):
        output, _ = self.node('app', 'a'*16, 1)
        target = self.profile.parent
        triple = target / 'native-triple'
        triple.mkdir()
        self.profile.rename(triple / 'debug')
        self.profile = triple / 'debug'
        output = self.profile / 'deps' / output.name
        code = """import importlib.util,sys
from pathlib import Path
spec=importlib.util.spec_from_file_location('cache',sys.argv[1])
cache=importlib.util.module_from_spec(spec);spec.loader.exec_module(cache)
with cache.execution_lease(Path(sys.argv[2])):
 print('leased',flush=True)
 sys.stdin.read()
"""
        child = subprocess.Popen([sys.executable, '-c', code, spec.origin, str(target)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        try:
            self.assertEqual(child.stdout.readline().strip(), 'leased')
            with self.assertRaisesRegex(RuntimeError, '验证仍在运行'):
                cache.clean(self.profile, {'app'}, apply=True)
            self.assertTrue(output.exists())
        finally:
            child.stdin.close()
            try:
                child.wait(timeout=10)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
            child.stdout.close()
        self.assertEqual(child.returncode, 0)
        self.assertEqual(cache.clean(self.profile, {'app'}, apply=True)['removed_bytes'], 0)
