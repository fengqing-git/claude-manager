"""A legacy binary must never be packaged as supporting new account algorithms."""

from pathlib import Path
import tempfile
import unittest

from fingerprint.package_version import FINGERPRINT_READY, require_algorithm_v2


class FingerprintPackageTests(unittest.TestCase):
    def test_only_one_current_renderer_capability_advertises_v2(self):
        with tempfile.TemporaryDirectory() as directory:
            module = Path(directory) / "browser.bin"
            for magic in (b"MZ", bytes.fromhex("cffaedfe")):
                for padding in (b"", b"x" * (1024 * 1024 - len(magic) - 12)):
                    module.write_bytes(magic + padding + FINGERPRINT_READY)
                    require_algorithm_v2(module, {magic})
                for payload in (magic, magic + FINGERPRINT_READY * 2,
                                magic + FINGERPRINT_READY.replace(b"_1_2_", b"_1_3_"),
                                b"invalid" + FINGERPRINT_READY):
                    module.write_bytes(payload)
                    with self.assertRaises(ValueError):
                        require_algorithm_v2(module, {magic})

    def test_linked_modules_are_not_trusted(self):
        with tempfile.TemporaryDirectory() as directory:
            module = Path(directory) / "browser.bin"
            source = Path(directory) / "source.bin"
            source.write_bytes(b"MZ" + FINGERPRINT_READY)
            module.symlink_to(source)
            with self.assertRaises(ValueError):
                require_algorithm_v2(module, {b"MZ"})


if __name__ == "__main__":
    unittest.main()
