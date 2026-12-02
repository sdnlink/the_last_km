import gzip
import hashlib
import os
from pathlib import Path
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from auto_monitor.history import prune_files
from auto_monitor.run_storage import clean_run_cache, maintain_run_storage, open_log
from console.logs import LogReader
from console.tasks import TaskStore


class RunStorageTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.run = Path(directory.name)

    def test_protocol_pressure_reclaims_incremental_cache_and_keeps_binaries_and_evidence(self):
        target=self.run/'worker-cache/cargo-target/debug'
        incremental=target/'incremental/crate';incremental.mkdir(parents=True)
        (incremental/'query-cache.bin').write_bytes(b'x'*12000)
        binary=target/'bench_db';binary.write_bytes(b'executable')
        output=self.run/'worker-execution/1/stdout.txt';output.parent.mkdir(parents=True);output.write_bytes(b'raw evidence')
        monitor=SimpleNamespace(run_dir=self.run,_next_round=2,_last_space_check=0,_event=Mock(),
            config=SimpleNamespace(max_run_bytes=10000,pipeline_mode='protocol'))
        maintain_run_storage(monitor)
        self.assertFalse(monitor._space_exceeded)
        self.assertFalse(incremental.exists())
        self.assertEqual(binary.read_bytes(),b'executable')
        self.assertEqual(output.read_bytes(),b'raw evidence')
        monitor._event.assert_called_once()

    def test_cache_reclamation_waits_for_child_exit_and_respects_declared_evidence(self):
        incremental=self.run/'worker-cache/target/debug/incremental/crate'
        incremental.mkdir(parents=True);artifact=incremental/'observed.bin';artifact.write_bytes(b'x'*12000)
        monitor=SimpleNamespace(run_dir=self.run,_next_round=2,_last_space_check=0,_event=Mock(),
            _child=SimpleNamespace(poll=lambda:None),
            config=SimpleNamespace(max_run_bytes=10000,pipeline_mode='protocol'))
        maintain_run_storage(monitor)
        self.assertTrue(monitor._space_exceeded);self.assertTrue(artifact.exists())
        monitor._child=None
        monitor._protocol_state={'worker_report':{'execution_results':[
            {'stdout':str(artifact),'stderr':'','artifacts':[]}]}}
        maintain_run_storage(monitor)
        self.assertTrue(monitor._space_exceeded);self.assertTrue(artifact.exists())
        monitor._protocol_state={}
        maintain_run_storage(monitor)
        self.assertFalse(monitor._space_exceeded);self.assertFalse(artifact.exists())

    def test_daemon_role_keeps_cache_while_no_cli_child_is_running(self):
        cache=self.run/'worker-cache/target/debug/incremental';cache.mkdir(parents=True)
        (cache/'active-build').write_bytes(b'x'*12000)
        monitor=SimpleNamespace(run_dir=self.run,_next_round=2,_last_space_check=0,_event=Mock(),
            _child=None,_protocol_role_active=True,
            config=SimpleNamespace(max_run_bytes=10000,pipeline_mode='protocol'))
        maintain_run_storage(monitor)
        self.assertTrue(cache.exists());self.assertTrue(monitor._space_exceeded)
        monitor._protocol_role_active=False
        maintain_run_storage(monitor)
        self.assertFalse(cache.exists());self.assertFalse(monitor._space_exceeded)

    def test_cache_directory_symlink_cannot_delete_external_incremental_data(self):
        from auto_monitor.worker_cache import trim_incremental
        external=self.run/'outside';data=external/'debug/incremental';data.mkdir(parents=True)
        (data/'keep').write_text('keep')
        cache=self.run/'worker-cache';cache.mkdir();(cache/'cargo-target').symlink_to(external,target_is_directory=True)
        size,removed=trim_incremental(self.run,12000,10000)
        self.assertEqual((size,removed),(12000,[]));self.assertEqual((data/'keep').read_text(),'keep')

    def test_archive_frees_quota_and_preserves_both_log_views(self):
        log = self.run / '001-reviewer.log'
        content = b'test output\n' * 2100
        log.write_bytes(content)
        reader = LogReader()
        self.assertEqual(reader.read(log, 0, 10)['total_lines'], 2100)
        check = self.run / '001-check-01.log'
        check.write_bytes(b'evidence' * 1000)
        active = self.run / '009-worker-prompt.md'
        active.write_bytes(b'active' * 1000)
        monitor = SimpleNamespace(run_dir=self.run, _next_round=9, _last_space_check=0,
                                  config=SimpleNamespace(max_run_bytes=22000))
        maintain_run_storage(monitor)
        self.assertFalse(monitor._space_exceeded)
        self.assertFalse(log.exists())
        self.assertTrue(active.exists())
        self.assertEqual(check.read_bytes(), b'evidence' * 1000)
        with open_log(log) as (stream, _, archived):
            self.assertTrue(archived)
            self.assertEqual(stream.read(), content)
        for _ in range(2):
            page = reader.read(log, 0, 10)
            self.assertEqual((page['start_line'], page['total_lines']), (2091, 2100))
            self.assertEqual(page['content'], 'test output\n' * 10)
        store = TaskStore(self.run / 'console', self.run)
        store._get = lambda _: {'run_dir': str(self.run)}
        self.assertEqual(store.log_text('task', log.name), content.decode())
        self.assertIn(log.name, store.logs('task')['files'])
        self.assertNotIn(log.name + '.gz', store.logs('task')['files'])
        self.assertEqual(prune_files(self.run, 2, protected_rounds=[1]), 0)
        self.assertEqual(prune_files(self.run, 2), 2)

    def test_cache_cleanup_requires_old_owned_temp_and_saved_original(self):
        now = time.time()
        names = ['.state.json-abcdefgh', '.report.json-abcdefgh', '.state.json-abcdefgi',
                 '.log-archive-abcdefgh', '.unrelated.json-abcdefgh', 'baseline.json.gz.tmp']
        for name in names:
            path = self.run / name
            path.write_text('temporary')
            if name != '.state.json-abcdefgi':
                os.utime(path, (now - 7200, now - 7200))
        (self.run / 'state.json').write_text('{}')
        (self.run / '.state.json-symlink0').symlink_to(self.run / 'state.json')
        clean_run_cache(self.run, now=now)
        self.assertEqual(
            {path.name for path in self.run.iterdir()},
            set(names) - {names[0], names[3]} | {'state.json', '.state.json-symlink0'},
        )

    def test_pruning_keeps_named_evidence_from_pending_plan_and_its_archive(self):
        from auto_monitor.history import referenced_artifacts

        retained = ['118-worker.log.gz', '118-check-02-attempt-001.log']
        for name in [*retained, '118-check-03.log']:
            (self.run / name).write_bytes(b'original output')
        references = referenced_artifacts(['核对 118-worker.log.gz 和 [正式回执](118-check-02-attempt-001.log)'])
        self.assertEqual(prune_files(self.run, 119, protected_files=references), 1)
        self.assertEqual(sorted(path.name for path in self.run.iterdir()), sorted(retained))

    def test_formal_check_receipt_verifies_large_and_compressed_output(self):
        from auto_monitor import candidate_checks

        name = '118-check-01.log'
        log = self.run / name
        output = b'raw performance sample\n' * 8000
        log.write_bytes(output)
        expected = hashlib.sha256(output).hexdigest()
        self.assertEqual(candidate_checks.log_hashes(self.run, [{'log': name}]), {name: expected})
        log.with_suffix('.log.gz').write_bytes(gzip.compress(output))
        log.unlink()
        self.assertEqual(candidate_checks.log_hashes(self.run, [{'log': name}]), {name: expected})
        self.assertEqual(candidate_checks.verified_log(log, expected), output)

    def test_special_round_logs_archive_without_touching_active_or_referenced_files(self):
        archived = ['2000009-reviewer-prompt.md', '910003-reviewer-prompt.md', '830003-referee.log']
        keep = ['2000012-reviewer-prompt.md', '910004-reviewer-text.md', '910005-reviewer-prompt.md',
                '001-check-01.log']
        content = b'detailed work record\n' * 512
        for name in [*archived, *keep]:
            (self.run / name).write_bytes(content)
        for name in ('2000009-reviewer.log', '910003-reviewer.log', '910004-reviewer.log'):
            (self.run / name).write_text('finished')
        monitor = SimpleNamespace(run_dir=self.run, _next_round=10, _last_space_check=0,
                                  _last_invocation={'round': 2000012},
                                  requirements_review={'output_file': '910004-reviewer-text.md'},
                                  config=SimpleNamespace(max_run_bytes=60000))
        maintain_run_storage(monitor)
        store = TaskStore(self.run / 'console', self.run)
        store._get = lambda _: {'run_dir': str(self.run)}
        for name in archived:
            self.assertFalse((self.run / name).exists(), name)
            with open_log(self.run / name) as (stream, _, compressed):
                self.assertTrue(compressed)
                self.assertEqual(stream.read(), content)
        self.assertEqual(store.log_text('task', '830003-referee.log'), content.decode())
        for name in keep:
            self.assertEqual((self.run / name).read_bytes(), content)
