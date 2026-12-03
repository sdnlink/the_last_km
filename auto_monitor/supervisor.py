"""Keep a coding agent working until an independent review accepts the result."""

from __future__ import annotations

from datetime import datetime, timezone
import hashlib
import json
import math
import os
import signal
import subprocess
import threading
import time

from auto_monitor.providers import PreparedCommand, ProviderError
from auto_monitor.workspace import LockError, file_lock, file_snapshot
from auto_monitor.verdict import Verdict
from auto_monitor.modules import ModuleLedger
from auto_monitor.storage import write_json
from auto_monitor.run_storage import maintain_run_storage
from auto_monitor.paths import default_run_dir, private_directory, state_root, project_workspace_lock
from auto_monitor.processes import process_identity, recover_process
from auto_monitor.events import record as record_event
from auto_monitor.isolation import ReviewIsolation, WorkerIsolation
from auto_monitor.preflight import validate
from auto_monitor.redaction import redact
from auto_monitor.audit import AuditLedger
from auto_monitor import function_tasks, recovery_wait
from auto_monitor.directions import Directions
from auto_monitor.git_history import GitHistory, GitHistoryError
from auto_monitor.publication import StagedChangesConflict
from auto_monitor.business_recovery import BusinessHeadChanged
from auto_monitor.project_workspace import ProjectInputsChanged
from auto_monitor.locking import workspace_lease
from auto_monitor.quality import Quality
from auto_monitor.metering import UsageMeter
from auto_monitor.approved_history import ApprovedHistory
from auto_monitor.requirement_queue import RequirementQueue
from auto_monitor.supervisor_models import SessionCleanupError, BudgetExceeded, LogFn, RecoveryError, RoundRecord, RunConfig, RunReport, _CompletedTurn, _EXECUTION_DEFAULTS
from auto_monitor.command_runner import _paseo_archive, _paseo_stop, _terminate, run_command
from auto_monitor.supervisor_agents import AgentExecution
from auto_monitor.supervisor_checkpoint import RunCheckpoint
from auto_monitor.protocol_support import ProtocolSupport
from auto_monitor.supervisor_publication import Publication


class Supervisor(RunCheckpoint, AgentExecution, ProtocolSupport, Publication):
    """Validate role messages and route the durable protocol pipeline."""

    @staticmethod
    def _run_command(*args, **kwargs):
        return run_command(*args, **kwargs)


    def __init__(self, config: RunConfig, log: LogFn | None = None) -> None:
        self.config = config
        if config.pipeline_mode is None:
            config.pipeline_mode = 'protocol'
        self._referee_override = config.referee
        if config.referee is None:
            config.referee = False
        self._referee_decision = None
        self._referee_replan = False
        self._execution_overrides = {key for key in _EXECUTION_DEFAULTS if getattr(config, key) is not None}
        for key, value in _EXECUTION_DEFAULTS.items():
            if getattr(config, key) is None:
                setattr(config, key, value)
        self.config.cwd = config.cwd.expanduser().resolve()
        def timestamped_log(message):
            at = datetime.now(timezone.utc).isoformat()
            print('\n'.join(f'[{at}] {line}' for line in message.split('\n')), flush=True)

        sink = log or timestamped_log
        self.log = lambda message: sink(redact(message))
        self.run_dir = (config.run_dir or default_run_dir(self.config.cwd)).expanduser().resolve()
        self.schema_path = self.run_dir / "verdict.schema.json"
        self._stop = False
        self._stop_event = threading.Event()
        self._child: subprocess.Popen[str] | None = None
        self._heartbeat = self.run_dir / "heartbeat"
        self.worker_session_id = ""
        self.reviewer_session_id = ""
        self._next_round = 1
        self._drop_worker_session = False
        self._resume_refused = ""
        self._resume_loaded = not config.resume
        self._stop_requested = False
        self._active_reviewer_id = ""
        self._records: list[RoundRecord] = []
        self._review_feedback: Verdict | None = None
        self._audit_feedback: Verdict | None = None
        self._rounds_since_review = 0
        self._worker_seconds_since_review = 0.0
        self._stop_reason = ""
        self._baseline_saved = False
        self._recovery_note = ""
        self.modules = ModuleLedger(config.modules)
        self.audit = AuditLedger()
        self.function_tasks = function_tasks.FunctionTasks()
        self.function_plan = None
        self._plan_changes = []
        self._function_gate = self.config.function_dispatch
        self._local_test_paths = []
        self._dispatch_directions = []
        self._check_changes = []
        self._last_invocation = {}
        self._last_worker_invocation = {}
        self.project = None
        self._project_replan = False
        self._delivery_diagnosis = {}
        self._started = time.monotonic()
        self._elapsed_before = 0.0
        self._agent_calls = 0
        self._stage_elapsed = {}
        self._no_progress = 0
        self._progress_reset = False
        self._recovery_count = 0
        self._delivery_tree = ""
        self._isolation = None
        self._worker_isolation = None
        self._last_space_check = 0.0
        self._space_exceeded = False
        self._pruned_worker_rounds = 0
        self._pruned_records = 0
        self._pruned_failures = {"worker": 0, "reviewer": 0}
        self.directions = Directions(self.run_dir)
        self._direction_ids = {'worker': [], 'reviewer': [], 'referee': []}
        self.git_history: GitHistory | None = None
        self._git_before = ''
        self.quality = Quality({}, {})
        self.meter = UsageMeter()
        self.requirements_review = {}
        self.requirement_cycles = []
        self.requirement_queue = RequirementQueue(self.run_dir)
        self.active_queued_requirement = None
        self._business_update_count = 0
        self._business_input = {}


    def request_stop(self) -> None:
        self._stop = True
        self._stop_requested = True
        self._stop_reason = self._stop_reason or "stop requested"
        self._stop_event.set()
        child = self._child
        if child and child.poll() is None:
            _terminate(child)


    def stop_interrupted(self, reason: str) -> RunReport:
        """Stop owned work after a dead monitor, without launching any new turn."""
        try:
            with workspace_lease(self.config.cwd), file_lock(project_workspace_lock(self.config.cwd)), file_lock(self.run_dir / "supervisor.lock"):
                loaded = self._load_resume()
                if self._resume_refused or loaded is None:
                    return RunReport("invalid", 0, "Run is not resumable; no cleanup attempted.", "invalid")
                self._records = loaded[0]
                if (self.run_dir / 'git-history.json').exists():
                    history_type = ApprovedHistory
                    self.git_history = history_type.open(self.config.cwd, self.run_dir, self.config.git_history)
                self._recover_interrupted_run()
                return self._finish("stopped", reason, self._records, None)
        except (OSError, ValueError, TypeError, AttributeError, RecoveryError, LockError, GitHistoryError) as exc:
            return RunReport("recovery_failed", 0, f"Could not stop interrupted work: {exc}", "recovery_failed")


    def run(self) -> RunReport:
        self._started = time.monotonic()
        try:
            validate(self.config)
            from auto_monitor.reasoning import FIELDS, settings as reasoning_settings
            reasoning_settings({key: getattr(self.config, key) for key in FIELDS if getattr(self.config, key) is not None},
                               self.config.provider.name, self.config.reviewer.name if self.config.reviewer else '')
        except (ValueError, ProviderError) as exc:
            return RunReport("invalid", 0, str(exc), "invalid")
        if self.config.full_function_plan and not self.config.function_dispatch and not self.config.resume:
            return RunReport('invalid', 0, 'Complete function planning requires function dispatch', 'invalid')
        if (not math.isfinite(self.config.max_runtime_s) or self.config.max_runtime_s < 0
                or self.config.max_agent_calls < 0 or self.config.max_output_bytes <= 0 or (self.config.keep_rounds is not None and self.config.keep_rounds < 0)):
            return RunReport("invalid", 0, "Resource budgets must be nonnegative and output limit must be positive", "invalid")
        if self.config.reviewer:
            try:
                self.config.reviewer.validate_review(self.config.reviewer_extra_args)
                if self.config.review_isolation == "strict":
                    self._isolation = ReviewIsolation(self.config.cwd, self.run_dir)
                    if self.config.reviewer.name == "paseo":
                        raise ProviderError("Strict read-only isolation requires a native reviewer")
            except ProviderError as exc:
                return RunReport("invalid", 0, str(exc), "invalid")
        private_directory(state_root())
        previous_signals = self._install_signals()
        try:
            with workspace_lease(self.config.cwd), file_lock(project_workspace_lock(self.config.cwd)), file_lock(self.run_dir / "supervisor.lock"):
                try:
                    while True:
                        try:
                            return self._run_locked()
                        except ProjectInputsChanged:
                            self._check_budget()
                            self._project_replan = True
                            self.config.resume = True
                            self._started = time.monotonic()
                        except BusinessHeadChanged:
                            self._check_budget()
                            if self._stop_requested or not self._sync_business_head(self._records):
                                raise
                            self.config.resume = True
                            self._started = time.monotonic()
                except Exception as exc:
                    if self.config.resume and not self._resume_loaded:
                        return self._resume_failure(exc)
                    summary = f"{type(exc).__name__}: {exc}"
                    self._session_cleanup_failed = isinstance(exc, SessionCleanupError)
                    if self._stop_reason:
                        summary = f"Stopped: {self._stop_reason}. {summary}"
                    self.log(f"run error: {summary}")
                    status = ("action_required" if isinstance(exc, StagedChangesConflict) else
                              "recovery_failed" if isinstance(exc, RecoveryError) else
                              "budget_exceeded" if isinstance(exc, BudgetExceeded) else
                              "stopped" if self._stop_requested else "failed")
                    try:
                        return self._finish(status, summary, self._records, None)
                    except OSError as write_error:
                        self.log(f"could not save final state: {write_error}")
                        return RunReport(status, len([r for r in self._records if r.role == "worker"]), summary, status, self._records)
        except LockError as exc:
            self.log(str(exc))
            return RunReport(status="locked", rounds=0, summary=str(exc), stop_reason="locked")
        finally:
            for sig, handler in previous_signals.items():
                signal.signal(sig, handler)
            if (getattr(self, '_finished_status', '') == 'done'
                    and getattr(self.git_history, 'business_commits', False)):
                from auto_monitor.git_maintenance import maintenance
                try:
                    maintenance(self.config.cwd, runs_dirs=[self.run_dir.parent], operation='cleanup', apply=True)
                except (OSError, ValueError, GitHistoryError, LockError) as exc:
                    self.log('Completed task retained; audit retention deferred: ' + str(exc))


    def _run_locked(self) -> RunReport:
        self._publication_resolution_seen = None
        private_directory(self.run_dir)
        if self.config.worker_isolation == "strict":
            try:
                self._worker_isolation = WorkerIsolation(self.config.cwd, self.run_dir)
                self._worker_isolation.verify(self.config.provider.name)
            except ProviderError as exc:
                return RunReport("invalid", 0, str(exc), "invalid")
        if self.config.check_timeout_s <= 0:
            return RunReport("invalid", 0, "check timeout must be positive", "invalid")
        if self._isolation:
            try:
                self._isolation.verify(self.config.reviewer.name)
            except ProviderError as exc:
                return RunReport("invalid", 0, str(exc), "invalid")
        requirement_path = self.run_dir / "requirement.md"
        if not self.config.resume and not recovery_wait.startup_allowed(
                self.run_dir, self.config.cwd, self.config.requirement):
            return RunReport("invalid", 0, "Run directory already contains a run. Use --resume or a new --run-dir.", "invalid")
        loaded = None
        if self.config.resume:
            self._resume_loaded = False
            try:
                loaded = self._load_resume()
            except Exception as exc:
                return self._resume_failure(exc)
            if self._resume_refused:
                return RunReport(self._resume_refused, 0, f"Run already finished with status {self._resume_refused}. Start a new --run-dir to run again.", "invalid")
            if not requirement_path.is_file():
                return RunReport("invalid", 0, "Cannot resume run: requirement.md is missing.", "invalid")
            self._records = loaded[0]
        if self.config.keep_rounds is None:
            self.config.keep_rounds = 100
        if not requirement_path.exists():
            temporary_requirement = requirement_path.with_suffix('.md.tmp')
            temporary_requirement.write_text(self.config.requirement.strip() + "\n", encoding="utf-8")
            with temporary_requirement.open("rb") as handle:
                os.fsync(handle.fileno())
            temporary_requirement.replace(requirement_path)
        elif self.config.resume:
            saved = requirement_path.read_text(encoding="utf-8").strip()
            incoming = self.config.requirement.strip()
            if incoming and incoming != saved:
                self.log("resume uses the requirement saved in the run directory")
            self.config.requirement = saved
        if not hasattr(self, "_baseline_files"):
            self._baseline_files = file_snapshot(self.config.cwd, ignore_dir=self.run_dir)
        self.quality = Quality(self.config.quality_policy, self._baseline_files, getattr(self, '_saved_quality_state', None))
        self.quality.bind_checks(self.config.cwd, [*self.config.checks, *self.modules.checks_for(set(self.modules.items))])
        self._meter_missing = bool(self.quality.config.get('max_tokens') and self.meter.state['unknown_token_turns']
                                   or self.quality.config.get('max_cost_usd') and self.meter.state['unknown_cost_turns'])
        history_type = ApprovedHistory
        self.git_history = history_type.open(self.config.cwd, self.run_dir, self.config.git_history)
        from auto_monitor.project_workspace import ProjectWorkspace
        self.project = ProjectWorkspace.open(self.config.cwd, self.run_dir)
        if self.project:
            if self.config.workflow != 'review-first' or not getattr(self.git_history,'business_commits',False):
                raise ValueError('Parallel project work requires reviewed business-branch publication')
            self.project.observe(force=True)
        if self.git_history:
            from auto_monitor.main_merge_flow import target_ref
            if self.config.auto_merge_main and getattr(self.git_history,'business_head',{}).get('ref')==target_ref(self):
                return RunReport('invalid',0,'自动合并须在独立任务分支运行，避免验证前直接修改目标原分支；控制台新建任务会自动创建工作副本。','invalid')
            if (self.git_history.last_worker and self.git_history.last_worker['round'] >= self._next_round):
                raise RecoveryError('Git checkpoint is ahead of run state; reconcile the saved round before resuming')
            self.log(f'project Git history: {self.git_history.ref}')
        self.log(f"run directory: {self.run_dir}")
        self.log(f"worker: {self.config.provider.name}")
        reviewer = self.config.reviewer
        if reviewer is None:
            return RunReport("invalid", 0, "Pass --reviewer; independent review is required.", "invalid")
        elif reviewer:
            self.log(f"reviewer: {reviewer.name}")

        records = self._records
        stall = 0
        previous_gap_key = ""
        previous_tree = ""
        worker_failures = 0
        reviewer_failures = 0
        last_worker: Verdict | None = None
        last_review: Verdict | None = None
        if loaded:
            records, stall, previous_gap_key, previous_tree = loaded[0], loaded[1], loaded[2], loaded[3]
            self._records = records
            worker_failures, reviewer_failures = loaded[4], loaded[5]
            last_worker, last_review = loaded[6], loaded[7]
            self.log(
                f"resumed at round {self._next_round} "
                f"worker_session={self.worker_session_id or '-'} "
                f"reviewer_session={self.reviewer_session_id or '-'}"
            )
            self._recover_interrupted_run()
        if isinstance(self.git_history, ApprovedHistory) and self.git_history.reconcile_business_head():
            self._business_update_count = self.git_history.business_update_count
            self._business_input = self.git_history.business_updates[-1]
            self._event('protocol_business_input_changed', target='reviewer')
        from auto_monitor.worker_cache import prepare as prepare_worker_cache
        prepare_worker_cache(self.config.cwd, self.run_dir)
        from auto_monitor.worker_artifacts import prepare as prepare_worker_artifacts
        prepare_worker_artifacts(self.config.cwd, self.run_dir)
        # Git history, quality policy and process recovery belong to startup,
        # too. Until all have succeeded, preserve the original durable state.
        self._write_state(records, "running", stall, previous_gap_key, previous_tree)
        (self.run_dir / recovery_wait.STARTUP_FILE).unlink(missing_ok=True)
        self._adopt_lifecycle_recovery()
        self._resume_loaded = True
        from auto_monitor.protocol_pipeline import run
        return run(self, records)

    def _retry_pause(self, count: int, reason: str) -> None:
        if self._stop or (self.config.max_rounds and self._next_round > self.config.max_rounds):
            return
        delay = min(60, self.config.retry_delay_s * 2 ** min(max(count - 1, 0), 6))
        if delay > 0:
            self.log(f"retrying in {delay:g}s: {reason}")
            self._beat(f"retrying in {delay:g}s: {reason}")
            remaining = self.config.max_runtime_s - self._elapsed() if self.config.max_runtime_s else delay
            deadline = time.monotonic() + max(0, min(delay, remaining))
            while time.monotonic() < deadline and not self._stop:
                self._stop_event.wait(min(0.2, max(0, deadline - time.monotonic())))
                # No agent is running during backoff; pause at this boundary now.
                self._process_control()
            self._check_budget()
            self._process_control()


    def _elapsed(self) -> float:
        paused_at = getattr(self, '_paused_at', None)
        return self._elapsed_before + (time.monotonic() if paused_at is None else paused_at) - self._started


    def _should_stop(self) -> bool:
        self._process_control(active=True)
        if self.project:
            try:
                if self.project.observe():
                    self._event('project_change_detected', source=self.project.current.get('source_commit',''),
                                note='Current call may finish; reviewer will refresh the next worker assignment')
            except (OSError, ValueError, subprocess.SubprocessError) as exc:
                self._project_replan = True
                self._event('project_observation_failed', reason=str(exc))
        self._check_storage_quota()
        maintain_run_storage(self)
        return self._stop or self._space_exceeded or bool(getattr(self, '_quota_exceeded', '')) or bool(self.config.max_runtime_s and self._elapsed() >= self.config.max_runtime_s)


    def _check_storage_quota(self) -> None:
        if not (self.config.max_history_bytes or self.config.max_agent_state_bytes):
            return
        if time.monotonic() - getattr(self, '_last_quota_check', 0) < 10:
            return
        from auto_monitor.quota import account
        self._last_quota_check = time.monotonic()
        self._storage = account(self.config.cwd, history=bool(self.config.max_history_bytes),
                                agents=bool(self.config.max_agent_state_bytes))
        self._quota_exceeded = next((name for name in ('history_bytes', 'agent_state_bytes')
                                    if getattr(self.config, 'max_' + name)
                                    and self._storage[name] >= getattr(self.config, 'max_' + name)), '')


    def _event(self, kind: str, **details) -> None:
        record_event(self.run_dir, kind, **details)


    def _read_control(self):
        from auto_monitor.control import ControlError, read_control
        try:
            value = read_control(self.run_dir / 'control.json')
        except ControlError as exc:
            error = str(exc)
            if error != getattr(self, '_control_read_error', ''):
                self._event('control_request_invalid', reason=error)
                self.log('Invalid control request; waiting for valid input: ' + error)
            self._control_read_error = error
            return None
        self._control_read_error = ''
        return value


    def _process_control(self, active: bool = False) -> None:
        value = self._read_control()
        if value is None:
            return
        action = value.get("action")
        if action == "stop":
            self._stop = self._stop_requested = True
            self._stop_reason = "stop command"
            reason = value.get('reason')
            if isinstance(reason, str) and reason.strip():
                self._stop_reason += ': ' + reason.strip()[:500]
            self._stop_event.set()
        elif action == "pause" and not active:
            from auto_monitor.run_timing import pause_at_boundary
            pause_at_boundary(self)


    def _check_budget(self, *, new_call: bool = False) -> None:
        if getattr(self, '_meter_missing', False):
            raise BudgetExceeded('Configured token/cost budget cannot be verified: provider did not report usage')
        if self.meter.exhausted(self.quality.config):
            raise BudgetExceeded('Provider-reported token/cost budget exhausted')
        self._check_storage_quota()
        if getattr(self, '_quota_exceeded', ''):
            if self._quota_exceeded == 'agent_state_bytes':
                measured = self._storage[self._quota_exceeded]
                limit = self.config.max_agent_state_bytes
                raise BudgetExceeded(f'本机会话存储已用 {measured:,} 字节，达到 {limit:,} 字节上限。腾出空间后自动恢复。')
            raise BudgetExceeded('Storage quota exhausted: ' + self._quota_exceeded)
        maintain_run_storage(self)
        if self._space_exceeded:
            raise BudgetExceeded("Run directory storage budget exhausted")
        elapsed = self._elapsed()
        if self.config.max_runtime_s and elapsed >= self.config.max_runtime_s:
            raise BudgetExceeded("Total active runtime budget exhausted")
        if new_call and self.config.max_agent_calls and self._agent_calls >= self.config.max_agent_calls:
            raise BudgetExceeded("Agent call budget exhausted")
        if new_call and (self.config.max_runtime_s or self.config.max_agent_calls):
            from auto_monitor.run_timing import warn_budget

            warn_budget(self, elapsed)


    def _usage(self) -> dict:
        return {"elapsed_s": round(self._elapsed(), 3), "agent_calls": self._agent_calls,
                "paused": hasattr(self, '_paused_at'),
                "max_runtime_s": self.config.max_runtime_s, "max_agent_calls": self.config.max_agent_calls,
                "max_output_bytes": self.config.max_output_bytes, "recorded_at": datetime.now(timezone.utc).isoformat(),
                "memory_bytes": self.config.memory_bytes, "file_bytes": self.config.file_bytes, "max_run_bytes": self.config.max_run_bytes,
                "max_history_bytes": self.config.max_history_bytes, "max_agent_state_bytes": self.config.max_agent_state_bytes,
                "storage": getattr(self, '_storage', {}),
                "provider_reported": self.meter.state,
                "stage_elapsed_s": {key: round(seconds, 3) for key, seconds in self._stage_elapsed.items()},
                "metering_scope": 'Terminal provider reports only; cumulative reports conservatively summed; unreported internal/subagent usage is unknown.'}


    def _record_stage_elapsed(self, stage, elapsed):
        self._stage_elapsed[stage] = self._stage_elapsed.get(stage, 0.0) + elapsed
        state_path = self.run_dir / 'state.json'
        state = json.loads(state_path.read_text(encoding='utf-8'))
        state['usage'] = self._usage()
        write_json(state_path, state, durable=True)


    def _reviewer_model(self):
        # Different providers have different model namespaces.
        same_backend = (self.config.reviewer and self.config.reviewer.name == self.config.provider.name
                        and getattr(self.config.reviewer, 'backend', None) == getattr(self.config.provider, 'backend', None))
        return self.config.reviewer_model or (self.config.model if same_backend else '')


    def _referee_snapshot(self):
        return {'enabled': self.config.referee, 'model': self.config.referee_model,
                'decision': self._referee_decision, 'replan': self._referee_replan}


    def _provider_config(self) -> dict:
        def identity(provider):
            if provider is None:
                return None
            templates = [getattr(provider, "start_template", ""), getattr(provider, "resume_template", "")]
            return {"name": provider.name, "binary": provider.binary, "mode": provider.mode,
                    "backend": getattr(provider, "backend", ""),
                    "command_hash": hashlib.sha256(json.dumps(templates).encode()).hexdigest()}
        return {"worker": identity(self.config.provider), "reviewer": identity(self.config.reviewer),
                "no_review": False, "review_isolation": self.config.review_isolation,
                "worker_isolation": self.config.worker_isolation, "protect_paths": self.config.protect_paths,
                "worker_args_hash": hashlib.sha256(json.dumps(self.config.extra_args).encode()).hexdigest(),
                "reviewer_args_hash": hashlib.sha256(json.dumps(self.config.reviewer_extra_args).encode()).hexdigest()}


    def _recover_interrupted_run(self) -> None:
        """Quiesce old local and daemon work before starting another turn."""
        try:
            path = self.run_dir / "process.json"
            if path.exists():
                result = recover_process(json.loads(path.read_text(encoding="utf-8")))
                path.unlink()
                self.log(f"resume process recovery: {result}")
            sessions = [("worker", self.config.provider, self.worker_session_id)]
            if self.config.reviewer:
                sessions.append(("reviewer", self.config.reviewer, self._active_reviewer_id or self.reviewer_session_id))
            for role, provider, session_id in sessions:
                if provider.name != "paseo" or not session_id:
                    continue
                self._beat(f"recovering previous {role} agent {session_id}")
                observed = run_command(PreparedCommand([provider.binary, "inspect", "--json", session_id]), self.config.cwd,
                                       timeout_s=15, max_output_bytes=self.config.max_output_bytes)
                if observed.exit_code or observed.interruption:
                    raise SessionCleanupError(f'暂时无法核对 {role} 会话 {session_id}。')
                state = json.loads(observed.stdout)
                status = str(state.get("status") or state.get("Status") or "").lower()
                if not status:
                    raise SessionCleanupError(f'会话服务暂未返回 {role} 会话 {session_id} 的状态。')
                if status not in {"stopped", "archived"} and not _paseo_stop(provider.binary, session_id, self.config.cwd):
                    raise SessionCleanupError(f'暂时无法停止 {role} 会话 {session_id}。')
                if role == "reviewer":
                    if status != "archived" and not _paseo_archive(provider.binary, session_id, self.config.cwd):
                        raise SessionCleanupError(f'暂时无法归档 Reviewer 会话 {session_id}。')
                    self._active_reviewer_id = self.reviewer_session_id = ""
                elif status == "archived":
                    self.worker_session_id = ""
        except SessionCleanupError:
            raise
        except (OSError, ValueError, TypeError, RuntimeError, AttributeError) as exc:
            raise RecoveryError(f"Resume recovery failed: {exc}. No new agent was started.") from exc


    def _finish(self, status, summary, records, last_worker):
        from auto_monitor.protocol_pipeline import finish
        with self.directions.lock():
            return finish(self, status, summary, records)

    def _close_delivered_sessions(self) -> list[str]:
        """Close task-owned daemon agents before declaring delivery complete."""
        sessions = [("worker", self.config.provider, self.worker_session_id)]
        if self.config.reviewer:
            sessions.append(("reviewer", self.config.reviewer, self._active_reviewer_id or self.reviewer_session_id))
        errors = []
        seen: set[tuple[str, str]] = set()
        for role, provider, session_id in sessions:
            if provider.name != "paseo" or not session_id or (provider.binary, session_id) in seen:
                continue
            seen.add((provider.binary, session_id))
            self._beat(f"closing delivered {role} session {session_id}")
            stopped = _paseo_stop(provider.binary, session_id, self.config.cwd)
            archived = _paseo_archive(provider.binary, session_id, self.config.cwd)
            if not stopped or not archived:
                errors.append(f"{role} {session_id}: stop={stopped} archive={archived}")
        return errors


    def _stop_external_agent(self) -> list[str]:
        sessions = [(self.config.provider, self.worker_session_id)]
        if self.config.reviewer:
            sessions.append((self.config.reviewer, self._active_reviewer_id or self.reviewer_session_id))
        errors = []
        for provider, session_id in sessions:
            if provider.name != "paseo" or not session_id:
                continue
            if not _paseo_stop(provider.binary, session_id, self.config.cwd):
                errors.append(f"could not stop {session_id}")
        return errors


    def _remember_child(self, child: subprocess.Popen[str]) -> None:
        self._child = child
        identity = process_identity(child.pid)
        if identity:
            write_json(self.run_dir / "process.json", identity, durable=True)
        self._beat(f"child pid {child.pid}")
        if self._stop:
            _terminate(child)


    def _forget_child(self, *, completed: bool = True) -> None:
        if self._child is not None and (not completed or self._child.poll() is None):
            raise RecoveryError("Child shutdown was not confirmed; process identity retained for recovery")
        self._child = None
        (self.run_dir / "process.json").unlink(missing_ok=True)


    def _beat(self, note: str) -> None:
        write_json(self._heartbeat, {
            "at": datetime.now(timezone.utc).isoformat(), "note": note, "pid": os.getpid(),
        })


    def _install_signals(self) -> dict:
        if threading.current_thread() is not threading.main_thread():
            return {}

        def _handle(signum: int, _frame: object) -> None:
            # Only set flags and signal the child here. Stopping the Paseo
            # daemon agent runs in the normal loop, after the handler returns.
            self._stop = True
            self._stop_requested = True
            self._stop_reason = signal.Signals(signum).name
            self._stop_event.set()
            child = self._child
            if child and child.poll() is None:
                try:
                    os.killpg(child.pid, signal.SIGTERM)
                except (ProcessLookupError, PermissionError):
                    return

        previous = {}
        for sig in (signal.SIGINT, signal.SIGTERM):
            previous[sig] = signal.getsignal(sig)
            signal.signal(sig, _handle)
        return previous
