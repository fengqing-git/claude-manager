"""Compile the shared policy implementation without building Chromium."""

from pathlib import Path
import json
import shutil
import subprocess
import tempfile
import unittest


HERE = Path(__file__).resolve().parent


class PolicyContract(unittest.TestCase):
    def test_native_policy_contract(self):
        compiler = shutil.which("clang++")
        self.assertIsNotNone(compiler, "the existing C++ compiler is required")
        with tempfile.TemporaryDirectory(prefix="cm-local-policy-") as temporary:
            directory = Path(temporary)
            headers = directory / "net" / "base"
            headers.mkdir(parents=True)
            shutil.copyfile(HERE / "cm_local_service_policy.h", headers / "cm_local_service_policy.h")
            program = directory / "policy-test"
            subprocess.run([
                compiler, "-std=c++20", "-Wall", "-Wextra", "-Werror", "-pedantic",
                "-pthread", "-DCM_LOCAL_SERVICES_STANDALONE", "-I", str(directory),
                str(HERE / "cm_local_service_policy.cc"),
                str(HERE / "cm_local_service_policy_test.cc"), "-o", str(program),
            ], check=True, capture_output=True, text=True, timeout=30)
            result = subprocess.run([str(program)], check=True, capture_output=True,
                                    text=True, timeout=10)
            receipt = json.loads(result.stdout)
            self.assertTrue(receipt["passed"])
            self.assertGreaterEqual(receipt["checks"], 35)
            self.assertFalse(receipt["chromium_hooks_executed"])
            self.assertEqual(result.stderr, "")


if __name__ == "__main__":
    unittest.main()
