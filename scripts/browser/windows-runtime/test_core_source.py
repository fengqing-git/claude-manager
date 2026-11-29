import hashlib
import json
from pathlib import Path
import tempfile
import unittest
import xml.etree.ElementTree as ET

from core_source import DEBUG_TESTS, GN_LABEL, GN_REVISION, GN_SHA256, REQUIRED_ARGS, TESTS, verify


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write(path, value):
    path.write_text(json.dumps(value))
    return digest(path)


class SourceReceiptTests(unittest.TestCase):
    def fixture(self, root):
        source, state = root / "source", root / "state"
        source.mkdir()
        state.mkdir()
        output = source / "out/CmGateWindows"
        output.mkdir(parents=True)
        patched = source / "patched.cc"
        patched.write_text("synthetic provenance fixture only")
        core = output / "chrome.exe"
        core.write_bytes(b"synthetic bytes; not an executable or browser")
        pin = {"version": "157.0.8103.15", "revision": "1" * 40}
        lock_sha = write(root / "source-lock.json", {"platforms": {"windows-x64": pin}})
        args = "".join(key + " = " + value + "\n" for key, value in REQUIRED_ARGS.items())
        (output / "args.gn").write_text(args)
        patch_sha = write(state / "patch-receipt.json", {"owner": "claude-manager/windows-native-build-v1",
            "status": "applied", "source_revision": pin["revision"], "patches": [{"applied": True,
                "files": [{"path": "patched.cc", "after_sha256": digest(patched)}]}]})
        common = {"source_revision": pin["revision"], "patch_receipt_sha256": patch_sha,
                  "build_args_sha256": hashlib.sha256(args.encode()).hexdigest(), "status": "complete", "returncode": 0}
        compiled = state / "full-compile.json"
        compile_sha = write(compiled, {**common, "stage": "compile", "commands": [["ninja.exe", "chrome"]]})
        tests = []
        for number, target in enumerate(sorted(TESTS)):
            names = sorted(DEBUG_TESTS) if target == "cm_browser_bootstrap_unittests" else ["Fixture.Executed"]
            tree = ET.Element("testsuites", tests=str(len(names)), failures="0", errors="0")
            for name in names:
                classname, method = name.split(".", 1)
                ET.SubElement(tree, "testcase", classname=classname, name=method, status="run", result="completed")
            path = state / (str(number) + ".xml")
            ET.ElementTree(tree).write(path)
            tests.append({"file": str(path), "tests": len(names), "status": "passed", "cases": names,
                          "xml_sha256": digest(path), "target": target})
        tested = state / "all-test.json"
        test_sha = write(tested, {**common, "stage": "test", "commands": [[str(output / (target + ".exe"))] for target in TESTS],
            "native_tests": [{key: row[key] for key in ("file", "tests", "status", "cases")} for row in tests]})
        deps = state / "chrome-runtime-deps.json"
        deps_sha = write(deps, {GN_LABEL: {"runtime_deps": ["chrome.exe"]}})
        report = {"schema_version": 1, "owner": "claude-manager/windows-core-runtime-v1", "platform": "windows-x64",
            "target_cpu": "x64", "version": pin["version"], "source_revision": pin["revision"], "source_lock_sha256": lock_sha,
            "compile_exit": 0, "core_runtime_gate": "not_run", "product_gate": "not_passed", "build_args": args,
            "build_args_sha256": common["build_args_sha256"], "output_root": str(output), "patch_receipt_sha256": patch_sha,
            "compile_receipt": str(compiled), "compile_receipt_sha256": compile_sha, "native_test_receipt": str(tested),
            "native_test_receipt_sha256": test_sha, "native_tests": tests, "runtime_deps_path": str(deps), "runtime_deps_sha256": deps_sha,
            "runtime_deps_format": "gn-desc-target-map-v1", "runtime_deps_label": GN_LABEL,
            "runtime_deps_gn_revision": GN_REVISION, "runtime_deps_gn_sha256": GN_SHA256,
            "runtime_deps": [{"path": "chrome.exe", "source": str(core), "bytes": core.stat().st_size, "sha256": digest(core),
                              "file_id": str(core.stat().st_ino), "device": str(core.stat().st_dev)}]}
        expected = write(state / "runtime-receipt.json", report)
        return source, state, report, expected

    def test_synthetic_provenance_links_executed_cases_and_gn_dependency_names(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            source, state, _, expected = self.fixture(root)
            report, actual, rows = verify(root, expected, source=source, state=state)
            self.assertEqual(actual, expected)
            self.assertEqual(len(report["native_tests"]), 3)
            self.assertEqual([row["path"] for row in rows], ["chrome.exe"])

    def test_updated_receipt_cannot_turn_a_failed_compile_into_success(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            source, state, report, _ = self.fixture(root)
            compiled = Path(report["compile_receipt"])
            record = json.loads(compiled.read_text())
            record["returncode"] = 1
            report["compile_receipt_sha256"] = write(compiled, record)
            expected = write(state / "runtime-receipt.json", report)
            with self.assertRaises(ValueError):
                verify(root, expected, source=source, state=state)

    def test_skipped_native_xml_and_traversal_dependency_are_refused(self):
        for mode in ("skipped", "traversal"):
            with self.subTest(mode=mode), tempfile.TemporaryDirectory() as directory:
                root = Path(directory).resolve()
                source, state, report, _ = self.fixture(root)
                if mode == "skipped":
                    row = report["native_tests"][0]
                    path = Path(row["file"])
                    tree = ET.parse(path)
                    ET.SubElement(next(tree.iter("testcase")), "skipped")
                    tree.write(path)
                    row["xml_sha256"] = digest(path)
                else:
                    report["runtime_deps_sha256"] = write(state / "chrome-runtime-deps.json", {GN_LABEL: {"runtime_deps": ["../../outside.exe"]}})
                expected = write(state / "runtime-receipt.json", report)
                with self.assertRaises(ValueError):
                    verify(root, expected, source=source, state=state)

    def test_mutated_native_sources_and_selected_receipt_hash_are_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            source, state, _, expected = self.fixture(root)
            with self.assertRaises(ValueError):
                verify(root, "f" * 64, source=source, state=state)
            (source / "patched.cc").write_text("changed after the alleged compilation")
            with self.assertRaises(ValueError):
                verify(root, expected, source=source, state=state)

    def test_gn_target_aliases_duplicates_noise_and_nonfinite_values_are_refused(self):
        invalid = [
            '["chrome.exe"]',
            '{"//chrome:other":{"runtime_deps":["chrome.exe"]}}',
            '{"//chrome:chrome":{"runtime_deps":["chrome.exe"],"deps":[]}}',
            '{"//chrome:chrome":{"runtime_deps":["chrome.exe"]},"//other:x":{}}',
            '{"//chrome:chrome":{"runtime_deps":["chrome.exe"],"runtime_\\u0064eps":[]}}',
            '{"//chrome:chrome":{"runtime_deps":["chrome.exe",NaN]}}',
            'WARNING: GN output\n{"//chrome:chrome":{"runtime_deps":["chrome.exe"]}}',
            b'\xff{"//chrome:chrome":{"runtime_deps":["chrome.exe"]}}',
        ]
        for raw in invalid:
            with self.subTest(raw=raw), tempfile.TemporaryDirectory() as directory:
                root = Path(directory).resolve()
                source, state, report, _ = self.fixture(root)
                path = state / "chrome-runtime-deps.json"
                path.write_bytes(raw if isinstance(raw, bytes) else raw.encode())
                report["runtime_deps_sha256"] = digest(path)
                expected = write(state / "runtime-receipt.json", report)
                with self.assertRaises(ValueError):
                    verify(root, expected, source=source, state=state)

    def test_revalidation_metadata_cannot_be_added_without_the_original_evidence(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            source, state, report, _ = self.fixture(root)
            path = Path(report["native_test_receipt"])
            record = json.loads(path.read_text())
            record.update({"new_executable_runs": False, "revalidation": {"new_executable_runs": False}})
            report["native_test_receipt_sha256"] = write(path, record)
            expected = write(state / "runtime-receipt.json", report)
            with self.assertRaises(ValueError):
                verify(root, expected, source=source, state=state)

    def test_windows_root_relative_ads_device_and_trailing_aliases_are_refused(self):
        for unsafe in (r"\outside.exe", "/outside.exe", "chrome.exe:payload", "CON.exe", "assets/trailing."):
            with self.subTest(unsafe=unsafe), tempfile.TemporaryDirectory() as directory:
                root = Path(directory).resolve()
                source, state, report, _ = self.fixture(root)
                report["runtime_deps_sha256"] = write(state / "chrome-runtime-deps.json",
                    {GN_LABEL: {"runtime_deps": ["chrome.exe", unsafe]}})
                report["runtime_deps"].append({**report["runtime_deps"][0], "path": unsafe,
                                              "source": str(source / "out/CmGateWindows" / unsafe)})
                expected = write(state / "runtime-receipt.json", report)
                with self.assertRaises(ValueError):
                    verify(root, expected, source=source, state=state)


if __name__ == "__main__":
    unittest.main()
