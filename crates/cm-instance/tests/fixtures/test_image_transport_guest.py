from pathlib import Path
import tempfile
import unittest

from image_png import create
from image_transport_guest import restore, upload_roots


class ImageTransportGuestTests(unittest.TestCase):
    def test_upload_observation_checks_private_modes_and_does_not_follow_symlinks(self):
        with tempfile.TemporaryDirectory() as scratch, tempfile.TemporaryDirectory() as foreign:
            root = Path(scratch)
            private = root / ("cm-paste-" + "a" * 32)
            private.mkdir(mode=0o700)
            image = private / ("b" * 32 + ".png")
            image.write_bytes(create("owned-transport"))
            image.chmod(0o600)
            self.assertEqual(upload_roots(root)[0]["files"], [{"bytes": image.stat().st_size, "mode": "0600"}])
            image.chmod(0o644)
            with self.assertRaises(ValueError):
                upload_roots(root)
            image.unlink()
            private.rmdir()
            private.symlink_to(foreign, target_is_directory=True)
            with self.assertRaises(ValueError):
                upload_roots(root)
            self.assertEqual(list(Path(foreign).iterdir()), [])

    def test_unexpected_files_are_preserved_and_refused(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            private = root / ("cm-paste-" + "a" * 32)
            private.mkdir(mode=0o700)
            unexpected = private / "keep-me"
            unexpected.write_text("owned test data")
            with self.assertRaises(ValueError):
                upload_roots(root)
            self.assertEqual(unexpected.read_text(), "owned test data")

    def test_only_the_owned_launcher_is_restored_and_foreign_replacements_are_preserved(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            original, backup, launcher = root / "claude", root / "backup", root / "launcher"
            original.symlink_to(launcher)
            backup.symlink_to(root / "public-claude")
            self.assertTrue(restore(original, backup, launcher))
            self.assertEqual(original.readlink(), root / "public-claude")
            original.rename(backup)
            original.write_text("a later owned replacement")
            self.assertFalse(restore(original, backup, launcher))
            self.assertEqual(original.read_text(), "a later owned replacement")
            self.assertTrue(backup.is_symlink())


if __name__ == "__main__":
    unittest.main()
