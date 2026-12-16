import signal
import subprocess
import sys
import unittest
import itertools
import os
from unittest.mock import call, patch

from auto_monitor.processes import reap_background


class ProcessPollingTests(unittest.TestCase):
    def test_absent_group_does_not_scan_all_host_processes(self):
        with patch("auto_monitor.processes.os.killpg", side_effect=ProcessLookupError) as probe, patch("auto_monitor.processes._members") as members:
            self.assertFalse(reap_background(12345))
        probe.assert_called_once_with(12345, 0)
        members.assert_not_called()

    def test_existing_group_still_checks_and_terminates_background_processes(self):
        with patch("auto_monitor.processes.os.killpg") as signal_group, \
                patch("auto_monitor.processes._members", side_effect=lambda _: [] if call(12345, signal.SIGTERM) in signal_group.call_args_list else [12346]) as members, \
                patch("auto_monitor.processes.time.monotonic", side_effect=itertools.count(0, .01)), \
                patch("auto_monitor.processes.time.sleep"):
            self.assertTrue(reap_background(12345))
        self.assertEqual(signal_group.call_args_list, [call(12345, 0), call(12345, signal.SIGTERM)])
        self.assertGreaterEqual(members.call_count, 4)

    def test_an_exiting_wrapper_is_observed_until_quiescent_without_rejection(self):
        with patch("auto_monitor.processes.os.killpg") as signal_group, \
                patch("auto_monitor.processes._members", side_effect=[[12346], []]), \
                patch("auto_monitor.processes.time.sleep"):
            self.assertFalse(reap_background(12345))
        signal_group.assert_called_once_with(12345, 0)

    @unittest.skipUnless(hasattr(os, 'fork'), '需要 fork 创建受控后台进程')
    def test_real_background_child_is_terminated_before_output_can_be_accepted(self):
        from auto_monitor.processes import _members
        child = subprocess.Popen([sys.executable, '-c',
            'import os,time\nif os.fork()==0:\n time.sleep(30)\n os._exit(0)\n'],
            start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            child.wait(timeout=3)
            self.assertTrue(reap_background(child.pid))
            self.assertEqual(_members(child.pid), [])
        finally:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass

    def test_uncertain_probe_does_not_skip_verification(self):
        with patch("auto_monitor.processes.os.killpg", side_effect=PermissionError), patch("auto_monitor.processes._members", return_value=[]) as members:
            self.assertFalse(reap_background(12345))
        members.assert_called_once_with(12345)

    def test_invalid_group_is_rejected_before_any_signal_or_scan(self):
        for group in (0, 1, -1, True, "12345"):
            with self.subTest(group=group), patch("auto_monitor.processes.os.killpg") as probe, patch("auto_monitor.processes._members") as members:
                with self.assertRaises(ValueError):
                    reap_background(group)
                probe.assert_not_called()
                members.assert_not_called()

    def test_real_reaped_subprocess_needs_no_proc_scan(self):
        child = subprocess.Popen([sys.executable, "-c", "pass"], start_new_session=True)
        child.wait(timeout=3)
        with patch("auto_monitor.processes._members", side_effect=AssertionError("unexpected full /proc scan")):
            self.assertFalse(reap_background(child.pid))


if __name__ == "__main__":
    unittest.main()
