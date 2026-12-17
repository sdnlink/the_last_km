"""Build data belongs to the project; old evidence paths survive cache relocation."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from auto_monitor import worker_cache
from auto_monitor.isolation import EvidenceIsolation, WorkerIsolation
from auto_monitor.providers import PreparedCommand
from auto_monitor.quota import tree_bytes


class WorkerCacheTests(unittest.TestCase):
    def test_non_native_project_does_not_probe_compilers_or_depend_on_rust_configuration(self):
        (self.project/'pyproject.toml').write_text('[project]\nname="example"\n')
        home = self.root/'cargo-home'
        home.mkdir()
        with patch('auto_monitor.worker_cache.shutil.which') as which:
            baseline = worker_cache.build_key(self.project)
            (home/'config.toml').write_text('[build]\nrustflags=["--cfg", "unrelated"]\n')
            changed = worker_cache.build_key(self.project, environment={
                'CARGO_HOME': str(home), 'RUSTUP_TOOLCHAIN': 'unrelated', 'RUSTFLAGS': '--cfg unrelated'})
        which.assert_not_called()
        self.assertEqual(baseline, changed)

    def test_adding_rust_manifest_enables_compiler_detection(self):
        with patch('auto_monitor.worker_cache.shutil.which', return_value=None) as which:
            baseline = worker_cache.build_key(self.project)
            which.assert_not_called()
            (self.project/'Cargo.toml').write_text('[workspace]\n')
            changed = worker_cache.build_key(self.project)
        self.assertEqual([call.args[0] for call in which.call_args_list], ['cargo', 'rustc', 'cc'])
        self.assertNotEqual(baseline, changed)

    def test_inherited_cargo_configuration_changes_build_key(self):
        (self.project/'Cargo.toml').write_text('[workspace]\n')
        cargo_home = self.root/'cargo-home'
        cargo_home.mkdir()
        environment = {'PATH': '', 'CARGO_HOME': str(cargo_home)}
        baseline = worker_cache.build_key(self.project, environment=environment)
        parent_config = self.root/'.cargo'
        parent_config.mkdir()
        config = parent_config/'config.toml'
        config.write_text('[build]\nrustflags=["--cfg", "parent_config"]\n')
        inherited = worker_cache.build_key(self.project, environment=environment)
        self.assertNotEqual(baseline, inherited)
        config.unlink()
        self.assertEqual(worker_cache.build_key(self.project, environment=environment), baseline)
        home_config = cargo_home/'config'
        home_config.write_text('[build]\nrustflags=["--cfg", "home_config"]\n')
        self.assertNotEqual(worker_cache.build_key(self.project, environment=environment), baseline)
        home_config.unlink()
        self.assertEqual(worker_cache.build_key(self.project, environment=environment), baseline)

    def test_legacy_container_binding_isolated_after_environment_change(self):
        cache=worker_cache.prepare(self.project,self.run)
        existing=cache/'old-container';existing.mkdir()
        (existing/'compiled').write_text('warm dependency')
        (self.run/worker_cache.LAYOUT_FILE).write_text(json.dumps({'version':1,'container_target':str(existing)}))
        worker_cache.mark_used(self.project,self.run)
        native=worker_cache.cargo_target(self.project,self.run)
        self.assertEqual(worker_cache.build_layout(self.project,self.run)['container_target'],str(existing))
        with patch.dict(__import__('os').environ,{'AUTO_MONITOR_BUILD_IMAGE':'different-pinned-image'}):
            changed=worker_cache.build_layout(self.project,self.run)['container_target']
            self.assertNotEqual(changed,str(existing))
            self.assertIn('/profiles/',changed)
            self.assertEqual(worker_cache.cargo_target(self.project,self.run),native)
        self.assertEqual(worker_cache.build_layout(self.project,self.run)['container_target'],str(existing))
        self.assertEqual((existing/'compiled').read_text(),'warm dependency')
    def test_version_probe_uses_requested_environment_and_project_directory(self):
        import sys
        (self.project/'Cargo.toml').write_text('[workspace]\n')
        tools=self.root/'tool-bin';tools.mkdir()
        compiler=tools/'rustc'
        output=self.project/'probe.json'
        compiler.write_text(f'#!{sys.executable}\nimport os,json\nfrom pathlib import Path\n'
            f'Path({str(output)!r}).write_text(json.dumps([os.environ.get("RUSTUP_TOOLCHAIN"),os.getcwd()]))\n'
            'print("rustc version "+os.environ.get("RUSTUP_TOOLCHAIN", "ambient"))\n')
        compiler.chmod(0o755)
        first=worker_cache.build_key(self.project,environment={'PATH':str(tools),'RUSTUP_TOOLCHAIN':'requested-toolchain'})
        self.assertEqual(json.loads(output.read_text()),['requested-toolchain',str(self.project)])
        second=worker_cache.build_key(self.project,environment={'PATH':str(tools),'RUSTUP_TOOLCHAIN':'other-toolchain'})
        self.assertNotEqual(first,second)
        self.assertEqual(json.loads(output.read_text())[0],'other-toolchain')

    def test_legacy_cargo_target_cannot_follow_symlink_outside_cache(self):
        cache=worker_cache.prepare(self.project,self.run)
        outside=self.root/'outside';outside.mkdir()
        (cache/'cargo-target').symlink_to(outside,target_is_directory=True)
        with self.assertRaisesRegex(ValueError,'符号链接'):
            worker_cache.cargo_target(self.project,self.run)

    def test_same_build_reuses_compiler_outputs_and_configuration_change_isolated(self):
        import os
        import subprocess
        import shutil
        cargo=shutil.which('cargo')
        if not cargo:
            self.skipTest('cargo unavailable')
        (self.project/'Cargo.toml').write_text('[package]\nname="cache_probe"\nversion="0.1.0"\nedition="2021"\n')
        (self.project/'src').mkdir()
        (self.project/'src/main.rs').write_text('fn main() { println!("cache probe"); }')
        target=worker_cache.cargo_target(self.project,self.run)
        env={**os.environ,'CARGO_TARGET_DIR':str(target),'CARGO_TERM_COLOR':'never'}
        for index in range(2):
            result=subprocess.run([cargo,'build','--offline','-v'],cwd=self.project,env=env,capture_output=True,text=True)
            self.assertEqual(result.returncode,0,result.stderr)
            if index:
                self.assertIn('Fresh cache_probe',result.stderr)
        original=(target/'debug/cache_probe').stat().st_mtime_ns
        (self.project/'.cargo').mkdir()
        (self.project/'.cargo/config.toml').write_text('[build]\nrustflags=["--cfg", "cache_variant"]\n')
        changed=worker_cache.cargo_target(self.project,self.run)
        self.assertNotEqual(target,changed)
        self.assertEqual((target/'debug/cache_probe').stat().st_mtime_ns,original)

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.project = self.root/'project'
        self.project.mkdir()
        self.run = self.root/'runs'/'task'
        self.run.mkdir(parents=True)

    def test_default_cache_is_in_project_and_not_in_run_directory(self):
        cache = worker_cache.prepare(self.project, self.run)
        self.assertEqual(cache, self.project/'.auto-monitor/worker-cache')
        self.assertFalse((self.run/'worker-cache').exists())
        self.assertEqual(worker_cache.directory(self.project, self.run), cache)

    def test_build_layout_is_stable_and_host_container_targets_are_separate(self):
        before=set(self.project.iterdir())
        first=worker_cache.build_layout(self.project,self.run)
        other=self.run.parent/'another-run';other.mkdir()
        self.assertEqual(worker_cache.build_layout(self.project,other),first)
        self.assertEqual(set(self.project.iterdir()),before)
        self.assertNotEqual(first['native_target'],first['container_target'])
        self.assertNotIn('another-run',first['container_target'])

    def test_layout_can_reuse_existing_warm_container_cache_without_copying(self):
        cache=worker_cache.prepare(self.project,self.run)
        existing=cache/'existing-container';existing.mkdir()
        artifact=existing/'compiled.rlib';artifact.write_bytes(b'existing build')
        inode=artifact.stat().st_ino
        (self.run/worker_cache.LAYOUT_FILE).write_text(json.dumps({'version':1,'container_target':str(existing)}))
        self.assertEqual(worker_cache.build_layout(self.project,self.run)['container_target'],str(existing))
        self.assertEqual(artifact.stat().st_ino,inode)
        self.assertEqual(artifact.read_bytes(),b'existing build')

    def test_layout_rejects_external_and_symlink_targets(self):
        cache=worker_cache.prepare(self.project,self.run)
        outside=self.root/'outside';outside.mkdir()
        linked=cache/'linked';linked.symlink_to(outside,target_is_directory=True)
        marker=self.run/worker_cache.LAYOUT_FILE
        for target in (outside,linked,cache):
            marker.write_text(json.dumps({'version':1,'container_target':str(target)}))
            with self.assertRaises(ValueError):worker_cache.build_layout(self.project,self.run)

    def test_legacy_cache_moves_without_losing_old_paths_or_counting_as_run_storage(self):
        old = self.run/'worker-cache/target/compiled.bin'
        old.parent.mkdir(parents=True)
        old.write_bytes(b'x'*20000)
        cache = worker_cache.prepare(self.project, self.run)
        self.assertEqual((cache/'target/compiled.bin').read_bytes(), b'x'*20000)
        self.assertTrue((self.run/'worker-cache').is_symlink())
        self.assertEqual(old.read_bytes(), b'x'*20000)
        self.assertLess(tree_bytes(self.run), 20000)
        self.assertEqual(worker_cache.prepare(self.project, self.run), cache)
        (self.run/'worker-cache').unlink()
        self.assertEqual(worker_cache.prepare(self.project, self.run), cache)
        self.assertTrue(old.exists())

    def test_existing_project_cache_is_preserved_while_reusing_this_runs_builds(self):
        default = worker_cache.prepare(self.project, self.run)
        (default/'existing').write_text('other build')
        old = self.run/'worker-cache/target/compiled'
        old.parent.mkdir(parents=True)
        old.write_text('this build')
        moved = worker_cache.prepare(self.project, self.run)
        self.assertTrue(moved.is_relative_to(default))
        self.assertEqual((default/'existing').read_text(), 'other build')
        self.assertEqual((moved/'target/compiled').read_text(), 'this build')
        self.assertEqual(worker_cache.directory(self.project, self.run), moved)

    def test_migrated_cargo_target_keeps_existing_build_outputs_as_the_default(self):
        old = self.run/'worker-cache/cargo-target/deps/compiled'
        old.parent.mkdir(parents=True)
        old.write_text('existing build')
        cache = worker_cache.prepare(self.project, self.run)
        self.assertEqual(worker_cache.cargo_target(self.project, self.run), cache/'cargo-target')
        self.assertTrue((worker_cache.cargo_target(self.project, self.run)/'deps/compiled').exists())

    def test_cache_binding_and_symlinks_cannot_redirect_project_writes(self):
        marker = self.run/worker_cache.LOCATION_FILE
        for value in [{'version':1,'path':str(self.root/'outside')}, {'version':1}]:
            marker.write_text(json.dumps(value))
            with self.assertRaises(ValueError):worker_cache.prepare(self.project, self.run)
        marker.unlink()
        outside = self.root/'outside'
        outside.mkdir()
        (self.project/'.auto-monitor').symlink_to(outside, target_is_directory=True)
        with self.assertRaises(ValueError):worker_cache.prepare(self.project, self.run)
        self.assertFalse((outside/'worker-cache').exists())

    def test_readonly_verification_and_strict_worker_mount_the_project_cache(self):
        execution = self.run/'worker-execution/1'
        execution.mkdir(parents=True)
        with patch('auto_monitor.isolation.shutil.which', return_value='/usr/bin/bwrap'):
            wrappers = [EvidenceIsolation(self.project, self.run, execution), WorkerIsolation(self.project, self.run)]
            commands = [wrappers[0].wrap(PreparedCommand(['worker']), 'codex'),
                        wrappers[1].with_artifacts(PreparedCommand(['worker']), 'codex', execution)]
            target = str(worker_cache.cargo_target(self.project, self.run))
        for command in commands:
            self.assertIn(target, command.argv)
            self.assertNotIn(str(self.run/'worker-cache'), command.argv)
