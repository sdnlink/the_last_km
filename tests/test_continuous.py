import json
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from auto_monitor.providers import PreparedCommand
from auto_monitor.supervisor import RunConfig, Supervisor, run_command
from tests.support import ScriptedProvider


SESSION = "11111111-1111-1111-1111-111111111111"


class ContinuousLoopTests(unittest.TestCase):


    def test_retry_wait_is_interruptible_and_capped(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            supervisor = Supervisor(RunConfig("task", root, ScriptedProvider("worker", []), retry_delay_s=5), log=lambda _: None)
            supervisor.run_dir.mkdir(parents=True)
            messages = []
            supervisor.log = messages.append
            with patch.object(supervisor._stop_event, "wait") as wait, \
                 patch.object(supervisor, "_check_budget") as check_budget, \
                 patch("auto_monitor.supervisor.time.monotonic", side_effect=[0, 0, 0, 60]):
                supervisor._retry_pause(1000, "failure")
                wait.assert_called_once_with(0.2)
                check_budget.assert_called_once_with()
            self.assertIn("retrying in 60s", messages[0])
            started = threading.Event()

            def wait_for_retry():
                started.set()
                supervisor._retry_pause(1, "failure")

            thread = threading.Thread(target=wait_for_retry)
            thread.start()
            started.wait(1)
            supervisor.request_stop()
            thread.join(1)
            self.assertFalse(thread.is_alive())


class LiveInterruptionTests(unittest.TestCase):
    def test_live_confirmation_is_detected_without_waiting_for_exit(self):
        with tempfile.TemporaryDirectory() as tmp:
            started = time.monotonic()
            result = run_command(PreparedCommand([sys.executable, "-c", "import time; print('是否继续执行？', flush=True); time.sleep(30)"]), Path(tmp), input_grace_s=0.1)
            self.assertEqual(result.interruption, "input request")
            self.assertFalse(result.timed_out)
            self.assertLess(time.monotonic() - started, 3)
            self.assertIn("是否继续", result.stdout)

    def test_tool_output_containing_a_question_is_not_a_live_confirmation(self):
        with tempfile.TemporaryDirectory() as tmp:
            event = json.dumps({"type": "tool_result", "result": "Would you like me to proceed?"})
            code = f"import time; print({event!r}, flush=True); time.sleep(0.4); print('finished', flush=True)"
            result = run_command(PreparedCommand([sys.executable, "-c", code]), Path(tmp), input_grace_s=0.05)
            self.assertEqual(result.interruption, "")
            self.assertEqual(result.exit_code, 0)


if __name__ == "__main__":
    unittest.main()
