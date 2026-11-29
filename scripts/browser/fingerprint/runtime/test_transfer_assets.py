"""Keep the new sidecar private and opt-in without enlarging prior payload limits."""

import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from . import transfer_assets as assets


class TransferAssetTests(unittest.TestCase):
    def fixture(self, root):
        root = Path(root).resolve()
        with patch.object(assets, "sample_source", return_value=assets.PREFIX + "return {};}"):
            manifest = assets.write_asset(root, True)
        return root, manifest

    def test_legacy_mode_keeps_limits_and_cannot_invent_acceptance(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            self.assertIsNone(assets.read_asset(root, {}))
            self.assertEqual(assets.context_limit({}), 64)
            self.fixture(root)
            with self.assertRaises(ValueError):
                assets.read_asset(root, {})
        enabled = {"canvas_transfers": True, "canvas_transfer_profile_version": 1}
        self.assertEqual(assets.context_limit(enabled), 85)
        self.assertEqual(assets.context_limit({**enabled, "virtual_media": True,
            "media_profile_version": 1, "modes": {"media": True}}), 106)

    def test_explicit_version_hash_length_and_private_function_are_bound(self):
        with tempfile.TemporaryDirectory() as directory:
            root, value = self.fixture(directory)
            self.assertTrue(assets.read_asset(root, value).startswith(assets.PREFIX))
            for change in ({"canvas_transfers": False}, {"canvas_transfers": 1},
                           {"canvas_transfer_profile_version": 2}, {"canvas_transfer_profile_version": True},
                           {"canvas_transfer_source_bytes": True}, {"canvas_transfer_source_bytes": 1},
                           {"canvas_transfer_source_sha256": "a" * 64}):
                with self.subTest(change=change), self.assertRaises(ValueError):
                    assets.read_asset(root, {**value, **change})

    def test_public_permissions_and_shared_inodes_are_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            root, value = self.fixture(directory)
            path = root / assets.FILE
            path.chmod(0o644)
            with self.assertRaises(ValueError): assets.read_asset(root, value)
            path.chmod(0o600)
            os.link(path, root / "another-name")
            with self.assertRaises(ValueError): assets.read_asset(root, value)

    def test_missing_selected_sidecars_fail(self):
        with tempfile.TemporaryDirectory() as directory:
            root, value = self.fixture(directory)
            (root / assets.FILE).rename(root / "retained-source")
            with self.assertRaises(ValueError): assets.read_asset(root, value)

    def test_symlinks_and_excess_bytes_fail_before_parsing(self):
        with tempfile.TemporaryDirectory() as directory:
            root, value = self.fixture(directory)
            path = root / assets.FILE
            saved = root / "retained-source"
            path.rename(saved)
            path.symlink_to(saved)
            with self.assertRaises((OSError, ValueError)): assets.read_asset(root, value)
        with tempfile.TemporaryDirectory() as directory:
            root, value = self.fixture(directory)
            with (root / assets.FILE).open("ab") as stream:
                stream.write(b" " * assets.SOURCE_LIMIT)
            with self.assertRaises(ValueError): assets.read_asset(root, value)

    def test_observation_names_and_nonfinite_values_cannot_escape_private_output(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            with self.assertRaises(ValueError): assets.save_observation(root, "../unowned.json", {})
            name = "fingerprint-context-11111111-1111-1111-1111-111111111111-1-canvasTransferMain.json"
            with self.assertRaises(ValueError): assets.save_observation(root, name, {"bad": float("nan")})
            assets.save_observation(root, name, {"raw": [1, 2, 3]})
            self.assertEqual((root / name).stat().st_mode & 0o777, 0o600)
            with self.assertRaises(FileExistsError): assets.save_observation(root, name, {})


if __name__ == "__main__":
    unittest.main()
