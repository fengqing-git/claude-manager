"""Offline file fixtures for complete runtime identity; no browser is launched."""

import hashlib
import json
import os
from pathlib import Path
import plistlib
import tempfile
import unittest
from unittest.mock import patch

import runtime_identity as identity


class RuntimeIdentityTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="cm-runtime-identity-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.engine = self.root / "target/browser-engine"
        self.work = self.engine / "macos-arm64"
        self.output = self.work / "src/out/CmGate"
        self.state = self.work / "native-build"
        self.state.mkdir(parents=True)
        self.output.mkdir(parents=True)
        self.lock_path = self.root / "source-lock.json"
        self.lock = {"platforms": {"macos-arm64": {"revision": "d" * 40, "version": "156.0.0.1"}}}
        self.write_json(self.lock_path, self.lock)
        self.lock_hash = self.sha(self.lock_path)
        self.write_json(self.engine / ".cm-browser-prepare.json", {
            "owner": "claude-manager/browser-prepare-v1", "kind": "budget-root"})
        self.write_json(self.work / ".cm-browser-prepare.json", {
            "owner": "claude-manager/browser-prepare-v1", "kind": "checkout",
            "platform": "macos-arm64", "source_lock_sha256": self.lock_hash})
        self.core = self.output / identity.CORE_RELATIVE
        self.core.parent.mkdir(parents=True)
        self.core.write_bytes(b"unchanged small launcher")
        self.framework = self.output / "Chromium.app/Contents/Frameworks/Chromium Framework.framework"
        self.framework.mkdir(parents=True)
        (self.framework / "Chromium Framework").write_bytes(b"framework entry")
        self.component = self.output / "libchrome_dll.dylib"
        self.component.write_bytes(b"real component code")
        library = self.framework / "Libraries/libvulkan.dylib"
        library.parent.mkdir()
        library.write_bytes(b"bundled native code")
        helper = self.framework / "Helpers/Chromium Helper (Renderer).app/Contents"
        (helper / "MacOS").mkdir(parents=True)
        (helper / "Info.plist").write_bytes(plistlib.dumps({"CFBundleExecutable": "Renderer"}))
        (helper / "MacOS/Renderer").write_bytes(b"helper code")
        self.compile = self.state / "20261025T190000.000000Z-compile.json"
        self.compile_report = {
            "stage": "compile", "status": "complete", "source_revision": "d" * 40,
            "source_lock_sha256": self.lock_hash, "cwd": str(self.work / "src"),
            "commands": [[str(self.work / "src/third_party/ninja/ninja"), "-C", str(self.output),
                          "-j", "16", "chrome"]]}
        self.write_json(self.compile, self.compile_report)
        self.inspection_path = self.state / "bundle-inspection-20261025T190100.000000Z.json"
        self.inspection = {
            "schema_version": 1, "source_revision": "d" * 40, "source_lock_sha256": self.lock_hash,
            "version": "156.0.0.1", "compile_receipt": str(self.compile),
            "bundle": str(self.output / "Chromium.app"), "component_build": True,
            "private_cdp_gate_build": True, "mock_keychain_gate_only": True,
            "main": self.record(self.core),
            "framework": self.record(self.framework / "Chromium Framework"),
            "component_libraries": [self.record(self.component)],
            "bundled_libraries": [self.record(library)],
            "helpers": [self.record(helper / "MacOS/Renderer")]}
        records = [self.inspection["main"], self.inspection["framework"],
                   *self.inspection["component_libraries"], *self.inspection["bundled_libraries"],
                   *self.inspection["helpers"]]
        self.inspection["runtime_manifest"] = sorted(records, key=lambda item: item["path"])
        self.save_inspection()
        self.addCleanup(patch.stopall)
        patch.object(identity, "ENGINE_ROOT", self.engine).start()
        patch.object(identity, "SOURCE_LOCK", self.lock_path).start()

    @staticmethod
    def sha(path):
        return hashlib.sha256(path.read_bytes()).hexdigest()

    @staticmethod
    def write_json(path, contents):
        path.write_text(json.dumps(contents, sort_keys=True))

    def record(self, path):
        return {"path": str(path), "bytes": path.stat().st_size, "sha256": self.sha(path)}

    def save_inspection(self):
        rows = self.inspection["runtime_manifest"]
        canonical = json.dumps(rows, sort_keys=True, separators=(",", ":")).encode()
        self.inspection["runtime_manifest_sha256"] = hashlib.sha256(canonical).hexdigest()
        self.write_json(self.inspection_path, self.inspection)

    def capture(self):
        return identity.capture_runtime_identity(self.core)

    def test_unchanged_capture_is_stable_and_does_not_write_evidence(self):
        before = {path: path.read_bytes() for path in self.state.glob("*.json")}
        first = self.capture()
        self.assertEqual(first, self.capture())
        self.assertEqual(first["binary_count"], 5)
        self.assertEqual(first["inspection"], str(self.inspection_path))
        self.assertEqual(first["inspection_sha256"], self.sha(self.inspection_path))
        self.assertEqual(before, {path: path.read_bytes() for path in self.state.glob("*.json")})

    def test_component_change_is_rejected_while_launcher_stays_unchanged(self):
        launcher = self.core.read_bytes()
        self.component.write_bytes(b"other component code")
        with self.assertRaises(RuntimeError):
            self.capture()
        self.assertEqual(self.core.read_bytes(), launcher)
        self.assertEqual(self.component.read_bytes(), b"other component code")

    def test_added_unlisted_binary_is_rejected(self):
        (self.output / "libnew_dependency.dylib").write_bytes(b"new code")
        with self.assertRaisesRegex(RuntimeError, "inventory"):
            self.capture()

    def test_removed_binary_is_rejected(self):
        self.component.unlink()
        with self.assertRaises((OSError, RuntimeError)):
            self.capture()

    def test_outside_manifest_path_is_rejected_even_with_a_valid_digest(self):
        outside = self.root / "outside.dylib"
        outside.write_bytes(b"not owned")
        self.inspection["runtime_manifest"][0] = self.record(outside)
        self.inspection["runtime_manifest"].sort(key=lambda item: item["path"])
        self.save_inspection()
        with self.assertRaisesRegex(RuntimeError, "leaves the owned output"):
            self.capture()

    def test_symlink_escape_is_rejected_without_reading_the_target(self):
        outside = self.root / "outside.dylib"
        outside.write_bytes(self.component.read_bytes())
        self.component.unlink()
        self.component.symlink_to(outside)
        with self.assertRaisesRegex(RuntimeError, "leaves the owned output"):
            self.capture()
        self.assertEqual(outside.read_bytes(), b"real component code")

    def test_duplicate_or_unsorted_paths_are_rejected_after_digest_is_recomputed(self):
        original = list(self.inspection["runtime_manifest"])
        for rows in ([*original, original[-1]], list(reversed(original))):
            with self.subTest(rows=len(rows)):
                self.inspection["runtime_manifest"] = rows
                self.save_inspection()
                with self.assertRaises(RuntimeError):
                    self.capture()

    def test_failed_latest_full_compile_cannot_fall_back_to_an_older_success(self):
        newer = dict(self.compile_report, status="failed_preserved")
        self.write_json(self.state / "20261025T191000.000000Z-compile.json", newer)
        with self.assertRaisesRegex(RuntimeError, "latest full Chrome compile"):
            self.capture()

    def test_source_pin_mismatch_is_rejected(self):
        self.compile_report["source_revision"] = "e" * 40
        self.write_json(self.compile, self.compile_report)
        with self.assertRaisesRegex(RuntimeError, "source pin"):
            self.capture()

    def test_foreign_preparation_marker_is_rejected(self):
        self.write_json(self.engine / ".cm-browser-prepare.json", {"owner": "foreign"})
        with self.assertRaisesRegex(RuntimeError, "ownership"):
            self.capture()

    def test_latest_schema_one_inspection_is_not_silently_skipped_when_invalid(self):
        newer = self.state / "bundle-inspection-20261025T191100.000000Z.json"
        self.write_json(newer, dict(self.inspection, runtime_manifest_sha256="0" * 64))
        with self.assertRaisesRegex(RuntimeError, "digest"):
            self.capture()

    def test_wrong_byte_count_and_boolean_byte_count_are_rejected(self):
        row = self.inspection["runtime_manifest"][0]
        for size in (row["bytes"] + 1, True):
            with self.subTest(size=size):
                row["bytes"] = size
                self.save_inspection()
                with self.assertRaises(RuntimeError):
                    self.capture()

    def test_main_cannot_be_replaced_with_a_different_owned_component(self):
        self.inspection["main"] = self.record(self.component)
        self.write_json(self.inspection_path, self.inspection)
        with self.assertRaisesRegex(RuntimeError, "main or binary descriptions"):
            self.capture()

    def test_non_regular_binary_is_rejected_without_waiting_for_a_writer(self):
        self.component.unlink()
        os.mkfifo(self.component, 0o600)
        with self.assertRaisesRegex(RuntimeError, "regular file"):
            self.capture()


if __name__ == "__main__":
    unittest.main()
