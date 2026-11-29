import os
from pathlib import Path
import tempfile
import unittest
import subprocess
import sys

from core_diagnostic import read_identity


@unittest.skipUnless(hasattr(os, "O_NOFOLLOW"), "requires no-follow file access")
class IdentityTests(unittest.TestCase):
    def test_reads_exact_private_identity_without_changing_it(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "identity.bin"
            seed = bytes(range(32))
            path.write_bytes(seed)
            path.chmod(0o600)
            self.assertEqual(read_identity(path), seed)
            self.assertEqual(read_identity(path), seed)
            self.assertEqual(path.read_bytes(), seed)

    def test_refuses_corrupt_or_shared_identity_and_preserves_the_file(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "identity.bin"
            for contents, mode in ((b"short", 0o600), (b"a" * 33, 0o600), (b"a" * 32, 0o644)):
                with self.subTest(size=len(contents), mode=mode):
                    path.write_bytes(contents)
                    path.chmod(mode)
                    with self.assertRaises(RuntimeError):
                        read_identity(path)
                    self.assertEqual(path.read_bytes(), contents)

    def test_refuses_symlink_and_hardlink_identity(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            original = root / "original"
            original.write_bytes(b"a" * 32)
            original.chmod(0o600)
            symbolic = root / "symbolic"
            symbolic.symlink_to(original)
            with self.assertRaises(OSError):
                read_identity(symbolic)
            linked = root / "linked"
            os.link(original, linked)
            with self.assertRaises(RuntimeError):
                read_identity(linked)
            self.assertEqual(original.read_bytes(), b"a" * 32)

    def test_refuses_fifo_without_waiting_for_a_writer(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "identity.bin"
            os.mkfifo(path, 0o600)
            code = (
                "import pathlib,sys; sys.path.insert(0,sys.argv[1]); "
                "from core_diagnostic import read_identity\n"
                "try: read_identity(pathlib.Path(sys.argv[2]))\n"
                "except RuntimeError: sys.exit(0)\n"
                "sys.exit(1)\n"
            )
            result = subprocess.run([sys.executable, "-c", code,
                                     str(Path(__file__).resolve().parent), str(path)],
                                    capture_output=True, timeout=5)
            self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
