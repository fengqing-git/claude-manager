import difflib
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import core_gn


def checksum(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class GnConfigurationTests(unittest.TestCase):
    def fixture(self, root):
        source, state, old = root / "source", root / "state", root / "old"
        source.mkdir(); state.mkdir()
        dispatcher = old / "gn-dispatcher/attempt-3/gn-python.exe"
        dispatcher.parent.mkdir(parents=True)
        dispatcher.write_bytes(b"Synthetic identity fixture; not an executable")
        original = b"# Synthetic dotfile, not a Chromium build\n" + core_gn.ORIGINAL_LINE + b"other = true\n"
        backup = state / "gn-before-default-script.gn"
        backup.write_bytes(original)
        current = original.replace(core_gn.ORIGINAL_LINE,
            ('script_executable = "' + dispatcher.as_posix() + '"\n').encode())
        (source / ".gn").write_bytes(current)
        difference = "".join(difflib.unified_diff(original.decode().splitlines(keepends=True),
            current.decode().splitlines(keepends=True), fromfile="a/.gn", tofile="b/.gn"))
        patch_path = state / "gn-default-script.patch"
        patch_path.write_text(difference)
        value = {"owner": "claude-manager/windows-gn-default-script-v1", "source_revision": core_gn.REVISION,
            "created_at": "2026-10-26T00:00:00+00:00", "scope": core_gn.SCOPE, "path": str(source / ".gn"),
            "before_path": str(backup), "before_sha256": checksum(backup), "after_sha256": checksum(source / ".gn"),
            "dispatcher": str(dispatcher), "dispatcher_sha256": checksum(dispatcher), "patch": str(patch_path),
            "patch_sha256": checksum(patch_path), "native_cpp_changed": False, "existing_native_tests_reexecuted": False}
        receipt = state / "gn-default-script.json"
        receipt.write_text(json.dumps(value))
        report = {"source_revision": core_gn.REVISION, "dotfile_configuration": str(receipt),
            "dotfile_configuration_sha256": checksum(receipt), "dotfile_configuration_scope": core_gn.SCOPE,
            "dotfile_sha256": checksum(source / ".gn"), "script_executable": str(dispatcher),
            "script_executable_sha256": checksum(dispatcher)}
        compiled = {"dotfile_configuration_sha256": checksum(receipt)}
        return source, state, old, value, report, compiled

    def validate(self, source, state, old, report, compiled):
        with patch("core_gn.ORIGINAL_SHA256", checksum(state / "gn-before-default-script.gn")), \
                patch("core_gn.DISPATCHER_SHA256", checksum(old / "gn-dispatcher/attempt-3/gn-python.exe")):
            return core_gn.verify(report, compiled, source, state, old=old)

    def test_synthetic_exact_assignment_diff_and_compile_binding(self):
        with TemporaryDirectory() as folder:
            source, state, old, _, report, compiled = self.fixture(Path(folder).resolve())
            result = self.validate(source, state, old, report, compiled)
            self.assertEqual(result["receipt_sha256"], report["dotfile_configuration_sha256"])
            self.assertEqual(result["scope"], core_gn.SCOPE)

    def test_missing_full_compile_binding_or_foreign_dispatcher_is_rejected(self):
        for mode in ("missing_binding", "foreign_dispatcher"):
            with self.subTest(mode=mode), TemporaryDirectory() as folder:
                source, state, old, _, report, compiled = self.fixture(Path(folder).resolve())
                if mode == "missing_binding":
                    compiled.clear()
                else:
                    report["script_executable"] = str(old / "unreviewed-python.exe")
                with self.assertRaises(ValueError):
                    self.validate(source, state, old, report, compiled)

    def test_receipt_cannot_authorize_an_additional_dotfile_change(self):
        with TemporaryDirectory() as folder:
            source, state, old, value, report, compiled = self.fixture(Path(folder).resolve())
            (source / ".gn").write_bytes((source / ".gn").read_bytes() + b"unexpected = true\n")
            value["after_sha256"] = report["dotfile_sha256"] = checksum(source / ".gn")
            (state / "gn-default-script.json").write_text(json.dumps(value))
            report["dotfile_configuration_sha256"] = compiled["dotfile_configuration_sha256"] = checksum(state / "gn-default-script.json")
            with self.assertRaises(ValueError):
                self.validate(source, state, old, report, compiled)

    def test_diff_or_native_scope_claims_cannot_be_changed(self):
        for mode in ("diff", "cpp", "tests"):
            with self.subTest(mode=mode), TemporaryDirectory() as folder:
                source, state, old, value, report, compiled = self.fixture(Path(folder).resolve())
                if mode == "diff":
                    (state / "gn-default-script.patch").write_text("A different opaque patch")
                    value["patch_sha256"] = checksum(state / "gn-default-script.patch")
                else:
                    value["native_cpp_changed" if mode == "cpp" else "existing_native_tests_reexecuted"] = True
                (state / "gn-default-script.json").write_text(json.dumps(value))
                report["dotfile_configuration_sha256"] = compiled["dotfile_configuration_sha256"] = checksum(state / "gn-default-script.json")
                with self.assertRaises(ValueError):
                    self.validate(source, state, old, report, compiled)


if __name__ == "__main__":
    unittest.main()
