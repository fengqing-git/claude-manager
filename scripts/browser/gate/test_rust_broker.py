import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from controlled_proxy import ControlledProxy
from rust_broker import RustBroker


@unittest.skipUnless(os.name == "posix", "requires private Unix descriptor handoff")
class RustBrokerTests(unittest.TestCase):
    def test_failed_spawn_releases_sockets_and_keeps_configuration_private(self):
        with tempfile.TemporaryDirectory(prefix="cm-rust-broker-failure-") as directory:
            run = Path(directory)
            proxy = ControlledProxy()
            try:
                before = set(os.listdir("/dev/fd"))
                broker = RustBroker(run / "unused-binary", run, "dedicated-fixture", proxy)
                with patch("rust_broker.subprocess.Popen", side_effect=OSError("owned fixture failure")):
                    with self.assertRaises(OSError):
                        broker.__enter__()
                self.assertEqual(set(os.listdir("/dev/fd")), before)
                self.assertEqual((run / "private-broker.json").stat().st_mode & 0o777, 0o600)
                self.assertTrue(broker.log.closed)
            finally:
                proxy.server.server_close()

    def test_configuration_symlink_is_refused_without_overwriting_target(self):
        with tempfile.TemporaryDirectory(prefix="cm-rust-broker-symlink-") as directory:
            run = Path(directory)
            target = run / "preserved"
            target.write_text("preserve this fixture")
            (run / "private-broker.json").symlink_to(target)
            proxy = ControlledProxy()
            try:
                with self.assertRaises(FileExistsError):
                    RustBroker(run / "unused-binary", run, "dedicated-fixture", proxy).__enter__()
                self.assertEqual(target.read_text(), "preserve this fixture")
            finally:
                proxy.server.server_close()


if __name__ == "__main__":
    unittest.main()
