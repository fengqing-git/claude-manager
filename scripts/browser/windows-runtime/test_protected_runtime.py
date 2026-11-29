import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import run_protected_runtime as protected

RUN = "0123456789abcdef0123456789abcdef"
CONTROLLER = "D:\\cm-browser-core-gate\\a439552780d64d54903e6a61a5c29647\\rust-harness\\" + RUN + "\\state\\wfp-" + RUN
STATE = {"root": "D:\\cm-browser-runtime-gate\\" + RUN}


class ProtectedRuntimeTests(unittest.TestCase):
    def test_controller_scope_and_hashes_are_validated_before_remote_execution(self):
        script = protected.operation(STATE, "prepare", CONTROLLER, "a" * 64, "b" * 64)
        self.assertIn("'prepare'", script)
        for directory, first, second in ((CONTROLLER + "\\..", "a" * 64, "b" * 64),
                                         (CONTROLLER, "a" * 63, "b" * 64),
                                         (CONTROLLER, "a" * 64, "b" * 64 + "';exit"),
                                         (CONTROLLER.replace("D:\\", "C:\\", 1), "a" * 64, "b" * 64)):
            with self.subTest(directory=directory, first=first, second=second), self.assertRaises(ValueError):
                protected.operation(STATE, "prepare", directory, first, second)

    def execute(self, failures):
        calls = []

        def remote(script, *_args, **_kwargs):
            action = "cleanup" if "'cleanup'" in script else "prepare"
            calls.append(action)
            if action in failures:
                raise failures[action]

        with tempfile.TemporaryDirectory() as directory:
            argv = ["run_protected_runtime.py", RUN, "--controller-directory", CONTROLLER,
                    "--controller-sha256", "a" * 64, "--source-receipt-sha256", "b" * 64]
            with patch("sys.argv", argv), patch.object(protected, "load_run", return_value=(Path(directory), STATE)), \
                    patch.object(protected, "remote", side_effect=remote), \
                    patch.object(protected, "run", side_effect=lambda *_: calls.append("runtime")):
                if failures:
                    with self.assertRaises(Exception):
                        protected.main()
                else:
                    with patch("builtins.print"):
                        protected.main()
            report = json.loads(next(Path(directory).glob("protected-runtime-*.json")).read_text())
        return calls, report

    def test_prepare_timeout_still_attempts_cleanup_without_launching_core(self):
        calls, report = self.execute({"prepare": TimeoutError("transport interrupted")})
        self.assertEqual(calls, ["prepare", "cleanup"])
        self.assertFalse(report["prepared"])
        self.assertFalse(report["runtime_completed"])
        self.assertTrue(report["cleanup_verified"])

    def test_cleanup_failure_cannot_be_reported_as_passed(self):
        calls, report = self.execute({"cleanup": RuntimeError("core is still running")})
        self.assertEqual(calls, ["prepare", "runtime", "cleanup"])
        self.assertFalse(report["cleanup_verified"])
        self.assertEqual(report["cleanup_error_type"], "RuntimeError")

    def test_success_requires_prepare_runtime_and_cleanup(self):
        calls, report = self.execute({})
        self.assertEqual(calls, ["prepare", "runtime", "cleanup"])
        self.assertTrue(report["prepared"] and report["runtime_completed"] and report["cleanup_verified"])
        self.assertEqual(report["product_gate"], "not_passed")


if __name__ == "__main__":
    unittest.main()
