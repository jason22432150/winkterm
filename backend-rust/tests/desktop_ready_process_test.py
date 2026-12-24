"""Portable PID presence checks used by the actual desktop EOF smoke test."""
import errno
import os
import subprocess
import sys
import unittest
from unittest.mock import patch

import desktop_ready_live as ready


class ProcessPresenceTests(unittest.TestCase):
    def present(self, pid):
        self.assertTrue(hasattr(ready, "pid_present"),
                        "Desktop cleanup must not depend on Linux /proc")
        return ready.pid_present(pid)

    def test_real_live_then_reaped_child(self):
        child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
        try:
            self.assertTrue(self.present(child.pid))
        finally:
            child.terminate()
            child.wait(timeout=5)
        self.assertFalse(self.present(child.pid))

    def test_signal_zero_permission_denied_is_still_present(self):
        with patch.object(ready.os, "kill", side_effect=PermissionError(errno.EPERM, "denied")) as kill:
            self.assertTrue(self.present(12345))
            kill.assert_called_once_with(12345, 0)

    def test_darwin_esrch_with_zombie_or_reused_pid_remains_present(self):
        with patch.object(ready.sys, "platform", "darwin"), \
             patch.object(ready.os, "kill", side_effect=ProcessLookupError(errno.ESRCH, "gone")), \
             patch.object(ready.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "12345\n", "")):
            self.assertTrue(self.present(12345))

    def test_darwin_esrch_with_no_process_is_absent(self):
        with patch.object(ready.sys, "platform", "darwin"), \
             patch.object(ready.os, "kill", side_effect=ProcessLookupError(errno.ESRCH, "gone")), \
             patch.object(ready.subprocess, "run", return_value=subprocess.CompletedProcess([], 1, "", "")) as ps:
            self.assertFalse(self.present(12345))
            self.assertEqual(ps.call_args.args[0], ["/bin/ps", "-p", "12345", "-o", "pid="])

    def test_darwin_process_probe_error_cannot_pass_cleanup(self):
        with patch.object(ready.sys, "platform", "darwin"), \
             patch.object(ready.os, "kill", side_effect=ProcessLookupError(errno.ESRCH, "gone")), \
             patch.object(ready.subprocess, "run", return_value=subprocess.CompletedProcess([], 1, "", "ps: error")):
            with self.assertRaises(AssertionError):
                self.present(12345)

    def test_invalid_pid_cannot_signal_a_group(self):
        with patch.object(ready.os, "kill") as kill:
            for pid in (0, 1, -1):
                with self.assertRaises(AssertionError):
                    self.present(pid)
            kill.assert_not_called()


if __name__ == "__main__":
    unittest.main()
