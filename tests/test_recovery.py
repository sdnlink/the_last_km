import os
import signal
import subprocess
import sys
import unittest
from unittest.mock import patch

from auto_monitor.processes import process_identity, recover_process


class RecoveryTests(unittest.TestCase):

    def test_pid_reuse_does_not_signal_an_unrelated_process(self):
        child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"], start_new_session=True)
        try:
            saved = process_identity(child.pid)
            saved["started"] -= 1
            with patch("auto_monitor.processes.os.killpg") as kill:
                self.assertEqual(recover_process(saved), "pid_reused")
                kill.assert_not_called()
            self.assertIsNone(child.poll())
        finally:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait()


if __name__ == "__main__":
    unittest.main()
