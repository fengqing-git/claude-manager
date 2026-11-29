import copy
from pathlib import Path
import tempfile
import unittest

from core_wfp_plan import make_plan, native_text, select_targets, verified_plan

RUNTIME = r"D:\cm-browser-runtime-gate\0123456789abcdef0123456789abcdef"


def row(path):
    return {"path": path, "bytes": 100, "sha256": "a" * 64, "copy_file_id": 17}


class CoreWfpPlanTests(unittest.TestCase):
    def plan(self):
        manifest = {"kind": "physical_windows_gate_core_stage_v1", "run_id": RUNTIME.rsplit("\\", 1)[1],
                    "source_receipt_sha256": "b" * 64, "native_tests_passed": True,
                    "files": [row("chrome.exe"), row("resources.pak"), row("helper/tool.exe")]}
        return make_plan(RUNTIME, manifest, {"stage_manifest_sha256": "c" * 64},
                         reader="S-1-5-21-1-2-3-1000", app_id=lambda _: "61000000")

    def test_all_manifest_executables_receive_six_distinct_keys_and_resources_are_excluded(self):
        plan = self.plan()
        self.assertEqual([r["path"] for r in plan["targets"]], ["chrome.exe", "helper/tool.exe"])
        keys = [plan["sublayer_key"], *(k for r in plan["targets"] for k in r["filter_keys"])]
        self.assertEqual(len(keys), 13)
        self.assertEqual(len(set(keys)), 13)
        self.assertEqual(len(native_text(plan).splitlines()), 30)

    def test_broker_controller_existing_app_and_foreign_root_are_refused(self):
        for name in ("python.exe", "cm-browser-gate-harness.exe", "wfp-controller.exe", "claude-manager.exe", "win-rust-launch.exe"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                select_targets(RUNTIME, [row("chrome.exe"), row(name)])
        for root in (r"C:\Program Files\App", r"D:\cm-browser-runtime-gate\not-a-uuid"):
            with self.subTest(root=root), self.assertRaises(ValueError):
                select_targets(root, [row("chrome.exe")])

    def test_traversal_ads_device_paths_and_case_aliases_are_refused(self):
        for path in ("../other.exe", "C:/other.exe", "file.exe:stream", "NUL.exe", "a/../tool.exe", "a\\tool.exe"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                select_targets(RUNTIME, [row("chrome.exe"), row(path)])
        with self.assertRaises(ValueError):
            select_targets(RUNTIME, [row("chrome.exe"), row("CHROME.EXE")])

    def test_cross_target_and_sublayer_guid_collisions_are_refused(self):
        for target, slot, replacement in ((0, 0, "sublayer"), (1, 1, "other_target")):
            plan = self.plan()
            plan["targets"][target]["filter_keys"][slot] = (plan["sublayer_key"] if replacement == "sublayer"
                                                          else plan["targets"][0]["filter_keys"][0])
            with self.subTest(replacement=replacement), self.assertRaises(ValueError):
                native_text(plan)

    def test_unknown_policy_incomplete_layers_and_invalid_appid_are_refused(self):
        original = self.plan()
        variants = []
        for field, value in (("persistent", False), ("dynamic_session", True), ("source_receipt_sha256", "bad"),
                             ("reader_sid", "S-1-1-0"), ("reader_sid", "S-1-5-21-01-2-3-1000"),
                             ("reader_sid", "S-1-5-21-1-2-3-1000)(A;;GA;;;WD)")):
            plan = copy.deepcopy(original); plan[field] = value; variants.append(plan)
        plan = copy.deepcopy(original); plan["targets"][0]["filter_keys"].pop(); variants.append(plan)
        for blob in ("0000", "6100", "610000000000", "ff"):
            plan = copy.deepcopy(original); plan["targets"][0]["app_id_hex"] = blob; variants.append(plan)
        for plan in variants:
            with self.subTest(plan=plan), self.assertRaises(ValueError):
                native_text(plan)

    def test_missing_real_core_cannot_create_a_plan_or_placeholder_files(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            with self.assertRaises((ValueError, FileNotFoundError)):
                verified_plan(root, "a" * 64)
            self.assertEqual(list(root.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
