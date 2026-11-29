import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest

from core_manifest import capture, relative_name


class CoreManifestTests(unittest.TestCase):
    def fixture(self, root):
        lock = {"platforms": {"windows-x64": {"revision": "1" * 40, "version": "157.0.8103.15"}}}
        raw = json.dumps(lock).encode()
        (root / "source-lock.json").write_bytes(raw)
        core = root / "core"
        core.mkdir()
        rows = []
        for name in ("chrome.dll", "chrome.exe", "resources.pak"):
            path = core / name
            path.write_bytes((name + " diagnostic fixture").encode())
            rows.append({"path": name, "bytes": path.stat().st_size,
                         "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                         "copy_file_id": path.stat().st_ino, "source_file_id": path.stat().st_ino + 100000})
        manifest = {"kind": "physical_windows_gate_core_stage_v1", "run_id": root.name,
                    "platform": "windows-x64", "version": "157.0.8103.15", "source_revision": "1" * 40,
                    "source_lock_sha256": hashlib.sha256(raw).hexdigest(), "cm_browser_gate_build": True,
                    "native_tests_passed": True, "compile_exit": 0, "source_acl_modified": False, "files": rows}
        (root / "core-stage.json").write_text(json.dumps(manifest))
        return manifest

    def test_manifest_covers_resources_and_dlls_not_only_entry_executable(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            self.fixture(root)
            first = capture(root)
            self.assertEqual(first["file_count"], 3)
            (root / "core/chrome.dll").write_bytes(b"tampered")
            with self.assertRaises(ValueError):
                capture(root)

    def test_extra_file_hardlink_and_symlink_are_refused(self):
        for variant in ("extra", "hardlink", "symlink"):
            with self.subTest(variant=variant), tempfile.TemporaryDirectory() as directory:
                root = Path(directory).resolve()
                self.fixture(root)
                if variant == "extra":
                    (root / "core/injected.dll").write_bytes(b"unexpected")
                elif variant == "hardlink":
                    os.link(root / "core/chrome.exe", root / "outside.exe")
                else:
                    (root / "core/linked").symlink_to(root.parent, target_is_directory=True)
                with self.assertRaises(ValueError):
                    capture(root)

    def test_stale_pin_unrun_native_tests_and_alias_inventory_are_refused(self):
        for change in ({"source_revision": "2" * 40}, {"native_tests_passed": False}, {"compile_exit": False},
                       {"cm_browser_gate_build": False}):
            with self.subTest(change=change), tempfile.TemporaryDirectory() as directory:
                root = Path(directory).resolve()
                manifest = self.fixture(root)
                manifest.update(change)
                (root / "core-stage.json").write_text(json.dumps(manifest))
                with self.assertRaises(ValueError):
                    capture(root)

    def test_traversal_drive_ads_and_windows_device_paths_are_refused(self):
        for value in ("../chrome.exe", "/chrome.exe", "C:/chrome.exe", "chrome.exe:stream", "NUL",
                      "COM1.dll", "a\\chrome.exe", "./chrome.exe", "a/../chrome.exe", "chrome.exe."):
            with self.subTest(value=value), self.assertRaises(ValueError):
                relative_name(value)


if __name__ == "__main__":
    unittest.main()
