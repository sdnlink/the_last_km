import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path

from auto_monitor.cli import main
from auto_monitor.health import run_health
from auto_monitor.providers import PreparedCommand, resolve_provider
from auto_monitor.supervisor import RunConfig, Supervisor, run_command
from auto_monitor.workspace import file_lock
from tests.support import ScriptedProvider, _verdict


class BudgetTests(unittest.TestCase):
    def test_budget_warning_survives_restart_and_respects_updated_limit(self):
        from types import SimpleNamespace
        from unittest.mock import Mock
        from auto_monitor.directions import Directions
        from auto_monitor.run_timing import warn_budget

        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            config = SimpleNamespace(max_runtime_s=100, max_agent_calls=20)
            monitor = SimpleNamespace(config=config, run_dir=run, directions=Directions(run), _agent_calls=3, _event=Mock())
            warn_budget(monitor, 85)
            warn_budget(monitor, 90)
            self.assertEqual(monitor._event.call_count, 1)
            del monitor._budget_warnings
            warn_budget(monitor, 90)
            self.assertEqual(monitor._event.call_count, 1)
            warn_budget(monitor, 95)
            self.assertEqual(monitor._event.call_count, 2)
            config.max_runtime_s = 200
            warn_budget(monitor, 170)
            self.assertEqual(monitor._event.call_args.kwargs['limit'], 200)


    def test_output_flood_is_bounded_and_cannot_be_success(self):
        with tempfile.TemporaryDirectory() as tmp:
            code = "import sys; sys.stdout.write('x'*200000); sys.stderr.write('y'*200000)"
            result = run_command(PreparedCommand([sys.executable, "-c", code]), Path(tmp), max_output_bytes=8192)
            self.assertEqual(result.interruption, "output limit")
            self.assertNotEqual(result.exit_code, 0)
            self.assertLessEqual(len(result.stdout.encode()) + len(result.stderr.encode()), 8192)


    def test_large_stdin_and_both_output_streams_do_not_deadlock(self):
        with tempfile.TemporaryDirectory() as tmp:
            code = "import sys; sys.stdout.write('x'*100000); sys.stdout.flush(); sys.stderr.write('y'*100000); sys.stderr.flush(); print(len(sys.stdin.read()))"
            result = run_command(PreparedCommand([sys.executable, "-c", code], stdin_text="z"*500000), Path(tmp), timeout_s=3)
            self.assertEqual(result.exit_code, 0)
            self.assertTrue(result.stdout.endswith("500000\n"))
            self.assertEqual(len(result.stderr), 100000)


class HealthTests(unittest.TestCase):
    def test_protocol_plan_and_coverage_are_reported_as_requirement_review(self):
        with tempfile.TemporaryDirectory() as tmp:
            run=Path(tmp)
            with file_lock(run/'supervisor.lock'):
                for stage in ('plan','coverage','review'):
                    (run/'state.json').write_text(json.dumps({'status':'running','pipeline_mode':'protocol',
                        'rounds':[],'last_invocation':{'stage':stage}}))
                    (run/'heartbeat').write_text(json.dumps({'at':datetime.now(timezone.utc).isoformat(),
                        'note':f'round 1: reviewer {stage} running'}))
                    self.assertEqual(run_health(run)['phase'],'reviewing' if stage=='review' else 'refining_requirements')
    def test_requirement_review_does_not_hide_paused_or_waiting_phases(self):
        with tempfile.TemporaryDirectory() as tmp:
            run=Path(tmp)
            (run/'state.json').write_text(json.dumps({'status':'running','rounds':[],
                'requirements_review':{'status':'reviewing'}}))
            with file_lock(run/'supervisor.lock'):
                for note,phase in [('round 900001: reviewer running','refining_requirements'),
                                   ('paused at a turn boundary','paused'),
                                   ('等待跨仓派单完成验收：F2B','waiting_for_dependencies'),
                                   ('waiting for project dependencies: task-1','waiting_for_dependencies'),
                                   ('reviewer awaiting_permission','waiting_for_input')]:
                    (run/'heartbeat').write_text(json.dumps({'at':datetime.now(timezone.utc).isoformat(),'note':note}))
                    self.assertEqual(run_health(run)['phase'],phase)

    def test_health_distinguishes_active_stale_dead_and_finished(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            state = {"status": "running", "rounds": [], "modules": [{"id": "A", "status": "accepted"}, {"id": "B", "status": "pending"}]}
            (run / "state.json").write_text(json.dumps(state))
            def heartbeat(seconds=0):
                (run / "heartbeat").write_text(json.dumps({"at": (datetime.now(timezone.utc)-timedelta(seconds=seconds)).isoformat(), "note": "round 2: acceptance check 1"}))
            heartbeat()
            with file_lock(run / "supervisor.lock"):
                health = run_health(run)
                self.assertEqual(health["health"], "active")
                self.assertEqual(health["phase"], "validating")
                self.assertEqual(health["pending_modules"], ["B"])
                heartbeat(120)
                self.assertEqual(run_health(run)["health"], "heartbeat_stale")
                (run / "heartbeat").write_text("{interrupted")
                self.assertEqual(run_health(run)["health"], "heartbeat_missing")
            self.assertEqual(run_health(run)["health"], "monitor_exited")
            (run / "report.json").write_text(json.dumps({**state, "status": "done", "rounds": 0, "records": [], "summary": "done", "stop_reason": "done"}))
            (run / "state.json").write_text(json.dumps({**state, "status": "done"}))
            self.assertEqual(run_health(run)["health"], "finished")

    def test_status_cli_reads_without_creating_or_changing_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            (run / "state.json").write_text(json.dumps({"status": "running", "rounds": []}))
            before = {path.name: path.read_bytes() for path in run.iterdir()}
            with contextlib.redirect_stdout(io.StringIO()) as output:
                self.assertEqual(main(["status", str(run)]), 0)
            self.assertEqual(json.loads(output.getvalue())["health"], "heartbeat_missing")
            self.assertEqual({path.name: path.read_bytes() for path in run.iterdir()}, before)

    def test_waiting_permission_is_visible_as_a_phase(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            (run / "state.json").write_text(json.dumps({"status": "running", "rounds": []}))
            (run / "heartbeat").write_text(json.dumps({"at": datetime.now(timezone.utc).isoformat(), "note": "round 1: worker Paseo status: awaiting_permission"}))
            with file_lock(run / "supervisor.lock"):
                self.assertEqual(run_health(run)["phase"], "waiting_for_input")


if __name__ == "__main__":
    unittest.main()
