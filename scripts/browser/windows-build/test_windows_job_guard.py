import io
from pathlib import Path
from types import SimpleNamespace
import subprocess
import tempfile
import unittest
from unittest import mock

import windows_job_guard
from space_guard import GIB, SpacePolicy


class Child:
    def __init__(self, exit_code=None):
        self.exit_code = exit_code
        self.terminations = 0
        self.waits = []

    def poll(self):
        return self.exit_code

    @property
    def returncode(self):
        return self.exit_code

    def terminate(self):
        self.terminations += 1
        self.exit_code = 1

    def wait(self, timeout):
        self.waits.append(timeout)
        return self.exit_code


class WindowsJobGuardTests(unittest.TestCase):
    def run_fixture(self, child, spaces, free=100 * GIB):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            executable, launcher = root / "ninja.exe", root / "build-job.exe"
            environment, log = {"TASK": "fixture"}, io.BytesIO()
            with mock.patch.object(windows_job_guard, "_roots", (root,)), \
                 mock.patch.object(windows_job_guard, "_launcher", launcher), \
                 mock.patch.object(windows_job_guard, "require_space", side_effect=spaces) as measure, \
                 mock.patch.object(windows_job_guard.time, "monotonic", return_value=100), \
                 mock.patch.object(windows_job_guard.shutil, "disk_usage", return_value=SimpleNamespace(free=free)), \
                 mock.patch.object(windows_job_guard.subprocess, "Popen", return_value=child) as spawn, \
                 mock.patch.object(windows_job_guard.subprocess, "run", side_effect=AssertionError("No PID-tree tool")):
                result = None
                error = None
                try:
                    result = windows_job_guard.guarded_run([str(executable), "-j", "8"], root, root,
                                                           SpacePolicy(), environment, log)
                except Exception as raised:
                    error = raised
                spawn.assert_called_once_with([str(launcher), str(executable), "-j", "8"], cwd=root,
                                               env=environment, stdout=log, stderr=subprocess.STDOUT)
                return result, error, measure.call_count

    def test_success_wraps_exact_argv_and_keeps_budget_checks(self):
        child = Child(0)
        result, error, checks = self.run_fixture(child, [{"before": True}, {"after": True}])
        self.assertIsNone(error)
        self.assertEqual(result, {"after": True})
        self.assertEqual(checks, 2)
        self.assertEqual(child.terminations, 0)

    def test_budget_cancellation_terminates_only_the_held_launcher(self):
        child = Child()
        _, error, checks = self.run_fixture(child, [{}, RuntimeError("Budget reached")])
        self.assertEqual(str(error), "Budget reached")
        self.assertEqual(checks, 2)
        self.assertEqual((child.terminations, child.waits), (1, [10]))

    def test_free_space_boundary_is_unchanged(self):
        child = Child()
        _, error, checks = self.run_fixture(child, [{}], free=37 * GIB)
        self.assertIn("reserved free-space margin", str(error))
        self.assertEqual(checks, 1)
        self.assertEqual((child.terminations, child.waits), (1, [10]))

    def test_failed_child_preserves_exit_without_terminating_an_exited_handle(self):
        child = Child(42)
        _, error, checks = self.run_fixture(child, [{}])
        self.assertIsInstance(error, subprocess.CalledProcessError)
        self.assertEqual(error.returncode, 42)
        self.assertEqual(checks, 1)
        self.assertEqual(child.terminations, 0)

    def test_foreign_program_is_rejected_before_spawn(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            owned = root / "owned"
            owned.mkdir()
            with mock.patch.object(windows_job_guard, "_roots", (owned,)), \
                 mock.patch.object(windows_job_guard.subprocess, "Popen") as spawn:
                with self.assertRaisesRegex(ValueError, "exact owned roots"):
                    windows_job_guard.guarded_run([str(root / "foreign.exe")], owned, owned,
                                                   SpacePolicy(), {}, io.BytesIO())
                spawn.assert_not_called()


if __name__ == "__main__":
    unittest.main()
