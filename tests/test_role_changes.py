"""Task role overrides must preserve checkpoint policy and isolate sessions."""
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from auto_monitor.cli import build_parser
from auto_monitor.providers import resolve_provider
from auto_monitor.providers import _which
from auto_monitor.role_changes import authorized_change
from auto_monitor.storage import write_json
from auto_monitor.supervisor import Supervisor, RunConfig
from console.roles import prepare
from console.tasks import TaskStore, TaskError


class RoleChangeTests(unittest.TestCase):
    def setUp(self):
        # Pin outside the project so a watcher TMPDIR nested under a locked run
        # does not make workspace_lease treat fixtures as the live project.
        self.tmp = tempfile.TemporaryDirectory(prefix='am-role-', dir='/tmp')
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        # These tests validate configuration/checkpoints, never model execution.
        # A fail-fast executable satisfies real preflight without depending on
        # locally installed AI CLIs or silently invoking a paid model.
        fixture = self.root / 'offline-agent'
        fixture.write_text('#!/bin/sh\necho "Unexpected model execution in role fixture" >&2\nexit 97\n')
        fixture.chmod(0o700)
        discovery = patch('auto_monitor.providers._which',
                          side_effect=lambda name: str(fixture) if name in {'codex', 'grok', 'claude'} else _which(name))
        discovery.start()
        self.addCleanup(discovery.stop)
        self.run = self.root / 'run'
        self.run.mkdir()
        self.argv = ['run', '--cwd', str(self.root), '--run-dir', str(self.run), '--provider', 'codex',
                     '--reviewer', 'codex', '--model=old', '--reviewer-model=old-review',
                     '--review-isolation=strict', '--check=python -m unittest', '--max-runtime=7200',
                     '--max-agent-calls=32', '--mode=full-access', '--reviewer-mode=read-only']

    def test_provider_specific_modes_reset_and_policy_is_preserved(self):
        args, values, config = prepare(self.argv, {'provider':'grok', 'model':'grok-4.5',
                      'reviewer_model':'gpt-6.1-sol'}, self.root)
        parsed = build_parser().parse_args(args)
        self.assertEqual((parsed.provider, parsed.reviewer, parsed.mode, parsed.reviewer_mode),
                         ('grok', 'codex', '', 'read-only'))
        self.assertEqual(parsed.check, ['python -m unittest'])
        self.assertEqual((parsed.max_runtime, parsed.max_agent_calls, parsed.review_isolation), ('7200',32,'strict'))
        self.assertEqual(config['reviewer']['mode'], 'read-only')

    def test_rejects_policy_changes_daemon_and_backend_arguments(self):
        for data, args in [({'review_isolation':'provider'},self.argv), ({'provider':'paseo'},self.argv),
                           ({'provider':'grok'},self.argv+['--extra-arg=--force'])]:
            with self.subTest(data=data), self.assertRaises(ValueError):
                prepare(args,data,self.root)

    def monitor(self, provider='codex', **kw):
        return Supervisor(RunConfig('Original requirement',self.root,resolve_provider(provider),
            reviewer=resolve_provider('codex',role='reviewer'),run_dir=self.run,git_history='off',
            model='grok-4.5' if provider=='grok' else 'old',reviewer_model='gpt-6.1-sol',**kw),log=lambda _:None)

    def checkpoint(self):
        first=self.monitor();first.request_stop();self.assertEqual(first.run().status,'stopped')
        state=json.loads((self.run/'state.json').read_text())
        state.update(session_id='old-worker',reviewer_session_id='old-reviewer',active_reviewer_session_id='old-active')
        write_json(self.run/'state.json',state)
        return state

    def save_stopped_policy(self, monitor):
        # Test saved strict policy and authorization, not OS namespace support.
        # No role may execute while constructing this stopped checkpoint.
        with patch('auto_monitor.supervisor.ReviewIsolation') as boundary:
            boundary.return_value.wrap.side_effect = AssertionError('A stopped policy fixture must not execute an agent')
            monitor.request_stop()
            self.assertEqual(monitor.run().status, 'stopped')


    def test_queued_task_override_does_not_change_other_tasks_or_checks(self):
        subprocess.run(['git','init','-q',str(self.root)],check=True)
        with patch.dict(os.environ,{'AUTO_MONITER_STATE_DIR':str(self.root/'state')}):
            store=TaskStore(self.root/'data',self.root)
            payload={'title':'Temporary roles','requirement':'Original requirement','provider':'codex','reviewer':'codex',
                     'checks':['python -m unittest'],'workflow':'review-first'}
            task=store.create(payload);other=store.create(payload)
            with patch('console.tasks.discover_providers',return_value={'codex':'codex','grok':'grok'}):
                updated=store.action(task['id'],'roles',{'provider':'grok','model':'grok-4.5','reviewer_model':'gpt-6.1-sol'})
            self.assertEqual(updated['provider'],'grok')
            self.assertEqual(updated['checks'],task['checks'])
            self.assertEqual(updated['status'],'queued')
            self.assertEqual(store.detail(other['id'])['provider'],'codex')
            self.assertEqual(len(updated['role_changes']),1)
            store.action(task['id'],'cancel')
            with self.assertRaises(TaskError):store.action(task['id'],'roles',{'provider':'codex'})


    def _strip_isolation_defaults(self, run):
        state = json.loads((run / 'state.json').read_text())
        config = dict(state['provider_config'])
        for key in ('review_isolation', 'worker_isolation', 'protect_paths'):
            config.pop(key, None)
        state['provider_config'] = config
        write_json(run / 'state.json', state)
        return state
