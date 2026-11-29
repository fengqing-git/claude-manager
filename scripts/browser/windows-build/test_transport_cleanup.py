"""Exercise timeout cleanup with a real private subprocess tree, without SSH."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import deploy


@unittest.skipIf(os.name == "nt", "The deployment transport runs on a POSIX SSH host")
class TransportCleanupTests(unittest.TestCase):
    def test_timeout_stops_the_owned_local_process_group(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            transport = root / "transport.py"
            transport.write_text(
                "import subprocess,sys,time\n"
                "child=subprocess.Popen([sys.executable,'-c','import time; time.sleep(60)'])\n"
                "print(child.pid,flush=True)\n"
                "time.sleep(60)\n"
            )
            log = root / "output.log"
            with patch.object(deploy, "TRANSPORT", transport):
                with self.assertRaises(TimeoutError):
                    deploy.remote("", log, timeout=0.3)
            process_id = int(log.read_text().strip())
            result = subprocess.run(["ps", "-p", str(process_id), "-o", "state="],
                                    capture_output=True, text=True, check=False)
            self.assertTrue(result.returncode != 0 or result.stdout.strip().startswith("Z"))
            self.assertTrue(json.loads(log.with_suffix(".timeout.json").read_text())[
                "owned_local_process_group_terminated"])

    def test_success_retains_stdout(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            transport = root / "transport.py"
            transport.write_text("import sys; print(sys.stdin.read())\n")
            log = root / "output.log"
            with patch.object(deploy, "TRANSPORT", transport):
                self.assertEqual(deploy.remote("bounded fixture", log), "bounded fixture\n")


if __name__ == "__main__":
    unittest.main()
