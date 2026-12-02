"""Capture protocol role output and observe daemon sessions."""
import json
import time

from auto_monitor.providers import PreparedCommand, Provider, TurnResult, paseo_transcript, redact_command
from auto_monitor.runlog import clipped, diagnostic_summary
from auto_monitor.storage import write_json
from auto_monitor.redaction import redact
from auto_monitor.live import LiveOutput
from auto_monitor.supervisor_models import BudgetExceeded
from auto_monitor.command_runner import _paseo_stop


class AgentExecution:

    def _write_turn_log(self, provider, prepared, role, index, found, result, text, elapsed):
        output_path = self.run_dir / f"{index:03d}-{role}.log"
        # Successful command listings stay out of the durable round log. Keep
        # the conclusion, the exit line, and failed-command diagnostics only.
        diagnosis = diagnostic_summary(result.stdout, result.stderr, failed=result.exit_code != 0)
        # A stopped turn has no structured conclusion yet. Keep a short plain
        # prefix of what was already captured, never a successful command dump.
        partial = ""
        if result.interruption and not text:
            plain = []
            for line in (result.stdout or "").splitlines():
                stripped = line.strip()
                if not stripped or stripped[:1] in "{[":
                    continue
                plain.append(stripped)
                if len(plain) == 4:
                    break
            partial = "\n".join(plain)[:1000]
        output_path.write_text(
            "\n".join(
                [
                    f"$ {redact_command(prepared.argv[:2])}",
                    f"role={role} provider={provider.name} session={found or '-'}",
                    f"exit={result.exit_code} timed_out={result.timed_out} interruption={result.interruption or '-'} elapsed_s={elapsed:.2f}",
                    "----- conclusion -----",
                    clipped(redact(text or partial)),
                    redact(diagnosis),
                ]
            ),
            encoding="utf-8",
        )
        # The round log is a bounded summary; the text artifact is the complete
        # captured public result, including rejected requirement reviews.
        text_path = self.run_dir / f"{index:03d}-{role}-text.md"
        text_path.write_text(redact(text or partial), encoding="utf-8")
        return output_path


    def _save_external_session(self, role: str, session_id: str) -> None:
        path = self.run_dir / "state.json"
        state = json.loads(path.read_text(encoding="utf-8"))
        state["session_id" if role == "worker" else "active_reviewer_session_id"] = session_id
        write_json(path, state, durable=True)


    def _wait_for_paseo(self, provider: Provider, session_id: str, launch: TurnResult, started: float, role: str, index: int) -> TurnResult:
        """Observe the daemon separately so an approval wait cannot trap the CLI."""
        last_activity = time.monotonic()
        previous_text = ""
        latest = launch
        live = LiveOutput(self.run_dir, role, index, provider.name, announce=False)
        while not self._stop:
            try:
                self._check_budget()
            except BudgetExceeded:
                self._stop = True
                self._stop_reason = self._stop_reason or "runtime budget"
            if self._should_stop() or self._stop:
                latest = TurnResult(previous_text, stdout=previous_text, exit_code=-1, interruption=self._stop_reason or "runtime budget")
                break
            elapsed = time.monotonic() - started
            turn_limit = (180 if role == 'referee' else
                          self.config.turn_timeout_s or (1800 if self.config.referee else 0))
            if turn_limit and elapsed >= turn_limit:
                latest = TurnResult("", exit_code=-1, timed_out=True, interruption="turn limit")
                break
            idle_limit = ((min(self.config.idle_timeout_s, 60) if self.config.idle_timeout_s else 60)
                          if role == 'referee' else self.config.idle_timeout_s)
            if idle_limit and time.monotonic() - last_activity >= idle_limit:
                latest = TurnResult("", exit_code=-1, timed_out=True, interruption="no output")
                break
            self._beat(f"round {index}: {role} observing Paseo agent {session_id}")
            latest = self._run_command(
                PreparedCommand([provider.binary, "inspect", "--json", session_id]),
                self.config.cwd, timeout_s=15, on_child=self._remember_child,
                should_stop=self._should_stop,
                max_output_bytes=self.config.max_output_bytes,
            )
            self._forget_child()
            if latest.exit_code or latest.timed_out or self._stop:
                break
            try:
                state = json.loads(latest.stdout)
                status = str(state.get("status") or state.get("Status") or "").lower().replace("-", "_")
                self._beat(f"round {index}: {role} Paseo status: {status}")
            except (ValueError, AttributeError):
                latest.exit_code = 1
                latest.stderr = "Paseo inspect returned invalid agent state"
                break
            if status in {"idle", "completed", "done"}:
                break
            if status in {"awaiting_permission", "waiting_for_permission", "requires_permission", "waiting_for_approval", "awaiting_approval", "waiting_for_input", "awaiting_input", "needs_input", "requires_action"}:
                latest.interruption = "input request"
                break
            if status in {"error", "failed", "stopped", "archived"}:
                latest.exit_code = 1
                latest.stderr = f"Paseo agent status: {status}"
                break
            transcript = paseo_transcript(provider.binary, session_id, self.config.cwd)
            if transcript != previous_text:
                last_activity = time.monotonic()
                # Public daemon output is observable while its turn is still active.
                live.emit({'kind': 'message', 'text': redact(transcript[-4000:])})
                previous_text = transcript
            self._stop_event.wait(2)
        if self._stop or latest.timed_out or latest.interruption or latest.exit_code:
            captured = previous_text or latest.text or ""
            if captured:
                # Keep the text in stdout. The caller re-reads stdout, not text.
                latest.text = captured
                latest.stdout = captured
            if not _paseo_stop(provider.binary, session_id, self.config.cwd):
                # Save happens in the caller before this failure leaves _invoke.
                latest.exit_code = latest.exit_code if latest.exit_code not in (0, None) else 1
                latest.interruption = latest.interruption or self._stop_reason or "paseo stop failed"
                latest.stderr = (latest.stderr + "\n" if latest.stderr else "") + f"Cannot stop interrupted Paseo {role} {session_id}; no new turn will start"
            return latest
        latest.stdout = launch.stdout + "\n" + latest.stdout
        return latest
