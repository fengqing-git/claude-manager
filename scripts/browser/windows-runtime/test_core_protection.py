import copy
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from core_protection import KIND, bound_plan, require_core_protection, validate_status
from native_runtime import NativeRuntime
import test_core_wfp_plan as fixture

RUNTIME, row = fixture.RUNTIME, fixture.row


def admission(plan):
    return {"kind": KIND, "runtime_root": RUNTIME, "controller_sha256": "d" * 64, "plan": plan}


def blocked(plan):
    count = len(plan["targets"])
    return {"kind": "exact_core_wfp_status", "run_id": plan["run_id"], "reader_sid": plan["reader_sid"], "targets": count,
            "filters": count * 6, "expected_filters": count * 6, "sublayer_present": True,
            "persistent_policy": True, "dynamic_session": False, "scope_verified": True,
            "all_filters_persistent_and_exact_app_id": True}


class CoreProtectionTests(unittest.TestCase):
    def setUp(self):
        self.plan = fixture.CoreWfpPlanTests().plan()
        self.record = admission(self.plan)
        self.identity = {"stage_manifest_sha256": "c" * 64}
        self.manifest = {"source_receipt_sha256": "b" * 64,
                         "files": [row("chrome.exe"), row("resources.pak"), row("helper/tool.exe")]}

    def test_foreign_or_changed_stage_cannot_reuse_admission(self):
        bound_plan(RUNTIME, self.record, self.identity)
        for field, value in (("runtime_root", RUNTIME[:-1] + "0"), ("kind", "unsigned")):
            record = copy.deepcopy(self.record)
            record[field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                bound_plan(RUNTIME, record, self.identity)
        with self.assertRaises(ValueError):
            bound_plan(RUNTIME, self.record, {"stage_manifest_sha256": "e" * 64})

    def test_partial_transient_foreign_and_unverified_denial_are_rejected(self):
        original = blocked(self.plan)
        validate_status(original, self.plan)
        mutations = {"kind": "test_result", "run_id": "f" * 32, "reader_sid": "S-1-5-21-4-5-6-1000", "targets": True,
                     "filters": original["filters"] - 1, "expected_filters": True,
                     "sublayer_present": False, "persistent_policy": False, "dynamic_session": True,
                     "scope_verified": False, "all_filters_persistent_and_exact_app_id": False}
        for field, value in mutations.items():
            status = {**original, field: value}
            with self.subTest(field=field), self.assertRaises(ValueError):
                validate_status(status, self.plan)

    def invoke(self, manifest=None, response=None, reader=None):
        current_manifest = manifest or self.manifest
        status = blocked(self.plan) if response is None else response
        output = SimpleNamespace(returncode=0, stdout=json.dumps(status).encode(), stderr=b"")

        def read(path, **_):
            return (current_manifest, "c" * 64) if path.name == "core-stage.json" else (self.record, "f" * 64)

        with patch("core_protection.ordinary"), patch("core_protection.read_json", side_effect=read), \
                patch("core_protection.capture", return_value=self.identity), \
                patch("win_api.WinApi") as api, \
                patch("core_protection.regular_digest", return_value=("d" * 64, 4096, 1)), \
                patch("core_protection.subprocess.run", return_value=output) as inspector:
            api.return_value.current_sid.return_value = reader or self.plan["reader_sid"]
            result = require_core_protection(Path(RUNTIME))
            self.assertEqual(inspector.call_args.args[0][1:], ["inspect", self.plan["run_id"]])
            self.assertEqual(result["status"], status)
            return inspector

    def test_live_status_is_required_for_the_full_physical_executable_set(self):
        self.invoke()
        for change in ("extra_helper", "changed_source", "changed_file"):
            manifest = copy.deepcopy(self.manifest)
            if change == "extra_helper":
                manifest["files"].append(row("another.exe"))
            elif change == "changed_source":
                manifest["source_receipt_sha256"] = "e" * 64
            else:
                manifest["files"][0]["copy_file_id"] += 1
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.invoke(manifest)

    def test_a_different_console_cannot_reuse_readonly_admission(self):
        with self.assertRaises(ValueError):
            self.invoke(reader="S-1-5-21-1-2-3-1001")

    def test_launch_never_acquires_handles_or_calls_native_spawn_without_admission(self):
        runtime = NativeRuntime.__new__(NativeRuntime)
        runtime.root = Path(RUNTIME)
        runtime.api, runtime.library = Mock(), Mock()
        with patch("core_protection.require_core_protection", side_effect=ValueError("missing denial")):
            with self.assertRaises(ValueError):
                runtime.spawn("chrome.exe", [Mock()] * 4, Path("log"))
        self.assertEqual(runtime.api.mock_calls, [])
        self.assertEqual(runtime.library.mock_calls, [])


if __name__ == "__main__":
    unittest.main()
