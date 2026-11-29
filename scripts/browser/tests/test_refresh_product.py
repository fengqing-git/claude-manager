import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "build"))
import refresh_product as refresh
from recipe_patch import make_patch
from refresh_history import audit_history, audit_layers

MODE = "chrome/common/cm_browser_mode.cc"
HELPER = "services/network/cm_fixture.cc"
SPAWN = "chrome/browser/cm_fixture.cc"
NEW = "net/base/cm_fixture.h"


def sha(value):
    return hashlib.sha256(value.encode()).hexdigest()


def save(root, name, value):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(value)
    return path


class HistoryTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name).resolve()
        self.records = []
        for index, (before, after) in enumerate([("first\n", "second\n"), ("second\n", "third\n")]):
            patch, files = make_patch({MODE: before}, {MODE: after})
            path = save(self.root, f"{index}.patch", patch)
            self.records.append({"patch": str(path), "sha256": sha(patch), "files": files, "applied": True})

    def test_patch_bodies_and_every_intermediate_hash_are_verified(self):
        known, history = audit_history(self.root, {"patches": self.records})
        self.assertEqual(known, {MODE: sha("third\n")})
        self.assertEqual(len(history), 2)
        Path(self.records[0]["patch"]).write_text("changed historical bytes")
        with self.assertRaises(ValueError): audit_history(self.root, {"patches": self.records})

    def test_broken_chain_duplicate_inventory_or_unfinished_history_is_rejected(self):
        for change in [
            lambda record: record["files"][0].update(before_sha256="a" * 64),
            lambda record: record["files"].append(dict(record["files"][0])),
            lambda record: record.update(applied=False),
        ]:
            records = json.loads(json.dumps(self.records))
            change(records[1])
            with self.assertRaises(ValueError): audit_history(self.root, {"patches": records})

    def test_foreign_or_linked_patch_paths_are_rejected(self):
        path = Path(self.records[1]["patch"])
        moved = path.with_suffix(".saved")
        path.rename(moved)
        path.symlink_to(moved)
        with self.assertRaises(ValueError): audit_history(self.root, {"patches": self.records})

    def test_spawn_baseline_must_follow_the_recorded_product_output(self):
        product = {"outputs": {MODE: sha("product\n"), HELPER: sha("helper\n")}}
        audit_layers(product, {MODE: "product\n"}, {MODE}, {HELPER: sha("helper\n")})
        with self.assertRaises(ValueError):
            audit_layers(product, {MODE: "foreign\n"}, {MODE}, {HELPER: sha("helper\n")})
        with self.assertRaises(ValueError):
            audit_layers(product, {MODE: "product\n"}, {MODE}, {HELPER: sha("changed\n")})


class RecompositionTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        root = Path(self.directory.name).resolve()
        self.target = SimpleNamespace(root=root, source=root / "src", state=root / "state", platform="macos-arm64")
        self.target.source.mkdir()
        self.target.state.mkdir()
        subprocess.run(["git", "init", "--quiet", str(self.target.source)], check=True)
        self.old = {MODE: "old product\nspawn\n", HELPER: "old helper\n", SPAWN: "spawn only\n"}
        self.new = {MODE: "new product\nspawn\n", HELPER: "new helper\n", SPAWN: "spawn only\n", NEW: "new header\n"}
        for name, value in self.old.items(): save(self.target.source, name, value)
        patch, files = make_patch({name: None for name in self.old}, self.old)
        old_patch = save(self.target.state, "old.patch", patch)
        self.bundle = {"status": "applied", "patches": [{"patch": str(old_patch), "sha256": sha(patch), "files": files, "applied": True}]}
        self.receipt = save(self.target.state, "patch-receipt.json", json.dumps(self.bundle))
        self.prior_bytes = self.receipt.read_bytes()
        self.product_state = {"outputs": {MODE: sha("old product\n"), HELPER: sha(self.old[HELPER])}}
        self.product_file = save(self.target.state, refresh.product_patch.STATE_NAME, json.dumps(self.product_state))
        self.spawn_file = save(self.target.state, "spawn.json", json.dumps({"owner": "prior spawn"}))
        self.patches = [
            mock.patch.object(refresh, "MAC", self.target),
            mock.patch.object(refresh, "validate", return_value=({**os.environ, "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull}, "a" * 40, "b" * 64)),
            mock.patch.object(refresh, "require_space", return_value={"can_prepare": True}),
            mock.patch.object(refresh.product_layers, "paths", return_value=list(self.new)),
            mock.patch.object(refresh.product_layers, "additions", return_value={NEW: self.new[NEW], HELPER: self.new[HELPER]}),
            mock.patch.object(refresh.product_patch, "read_baseline", return_value=({MODE: "upstream\n"}, self.product_state)),
            mock.patch.object(refresh.spawn, "ADDITIONS", {}),
            mock.patch.object(refresh.spawn, "RECIPES", (SimpleNamespace(PATHS=(MODE, SPAWN)),)),
            mock.patch.object(refresh.spawn, "STATE_FILE", self.spawn_file),
            mock.patch.object(refresh.spawn, "read_baseline", return_value=({MODE: "old product\n", SPAWN: self.old[SPAWN]}, {"owner": "prior spawn"})),
            mock.patch.object(refresh, "recompose", return_value=(
                {MODE: "new product\n", HELPER: self.new[HELPER], NEW: self.new[NEW]},
                {MODE: "new product\n", SPAWN: self.old[SPAWN]}, self.new)),
        ]
        for patcher in self.patches: patcher.start()
        self.addCleanup(mock.patch.stopall)

    def test_dry_run_retains_all_existing_sources_and_states(self):
        result = refresh.refresh("fixture")
        self.assertEqual(result["status"], "prepared")
        self.assertEqual(self.receipt.read_bytes(), self.prior_bytes)
        for name, value in self.old.items(): self.assertEqual((self.target.source / name).read_text(), value)
        self.assertFalse((self.target.source / NEW).exists())
        self.assertEqual((Path(result["evidence"]) / "prior-patch-receipt.json").read_bytes(), self.prior_bytes)

    def test_real_git_apply_records_new_hashes_and_rebases_only_its_new_baseline(self):
        old_spawn = self.spawn_file.read_bytes()
        result = refresh.refresh("fixture", apply_patch=True)
        self.assertEqual(result["status"], "applied")
        for name, value in self.new.items(): self.assertEqual((self.target.source / name).read_text(), value)
        latest = json.loads(self.receipt.read_text())
        known, history = audit_history(self.target.state, latest)
        self.assertEqual(known, {name: sha(value) for name, value in self.new.items()})
        self.assertEqual(len(history), 2)
        evidence = Path(result["evidence"])
        self.assertEqual((evidence / "prior-spawn-state.json").read_bytes(), old_spawn)
        self.assertEqual((evidence / "spawn-original" / MODE).read_text(), "new product\n")

    def test_failed_apply_preserves_sources_and_marks_the_build_state_unusable(self):
        native = refresh.run
        def failed(command, environment, cwd):
            if "--check" in command:
                return native(command, environment, cwd)
            raise OSError("fixture apply failure")
        with mock.patch.object(refresh, "run", side_effect=failed), self.assertRaises(OSError):
            refresh.refresh("fixture", apply_patch=True)
        receipt = json.loads(self.receipt.read_text())
        self.assertEqual(receipt["status"], "failed_preserved")
        self.assertFalse(receipt["patches"][-1]["applied"])
        for name, value in self.old.items(): self.assertEqual((self.target.source / name).read_text(), value)
        reports = list(self.target.state.glob("*-product-refresh/receipt.json"))
        self.assertEqual(json.loads(reports[0].read_text())["status"], "failed_preserved")

    def test_unmodified_upstream_render_outputs_require_all_three_matching_hashes(self):
        path = "third_party/blink/public/mojom/BUILD.gn"
        text = "unchanged upstream\n"
        save(self.target.source, path, text)
        self.product_state["outputs"][path] = sha(text)
        self.product_file.write_text(json.dumps(self.product_state))
        originals = {MODE: "upstream\n", path: text}
        desired = {**self.new, path: text}
        product = {key: value for key, value in desired.items() if key != SPAWN}
        product[MODE] = "new product\n"
        with mock.patch.object(refresh.product_patch, "read_baseline", return_value=(originals, self.product_state)), \
             mock.patch.object(refresh, "recompose", return_value=(product, {MODE: "new product\n", SPAWN: self.old[SPAWN]}, desired)):
            result = refresh.refresh("fixture")
            report = json.loads((Path(result["evidence"]) / "receipt.json").read_text())
            self.assertNotIn(path, [item["path"] for item in report["files"]])
            save(self.target.source, path, "foreign upstream edit\n")
            with self.assertRaises(ValueError): refresh.refresh("fixture", apply_patch=True)
            self.assertEqual((self.target.source / path).read_text(), "foreign upstream edit\n")

    def test_failed_state_write_retains_the_applied_patch_but_refuses_a_new_build(self):
        with mock.patch.object(refresh.product_patch, "save_state", side_effect=OSError("fixture state failure")), self.assertRaises(OSError):
            refresh.refresh("fixture", apply_patch=True)
        receipt = json.loads(self.receipt.read_text())
        self.assertEqual(receipt["status"], "failed_preserved")
        self.assertTrue(receipt["patches"][-1]["applied"])
        self.assertEqual((self.target.source / MODE).read_text(), self.new[MODE])
        self.assertEqual(json.loads(self.product_file.read_text()), self.product_state)

    def test_foreign_source_or_new_path_collision_is_preserved_and_rejected(self):
        for path in [MODE, NEW]:
            original = (self.target.source / path).read_bytes() if (self.target.source / path).exists() else None
            save(self.target.source, path, "foreign data\n")
            with self.assertRaises(ValueError): refresh.refresh("fixture", apply_patch=True)
            self.assertEqual((self.target.source / path).read_text(), "foreign data\n")
            self.assertEqual(self.receipt.read_bytes(), self.prior_bytes)
            if original is not None: (self.target.source / path).write_bytes(original)


if __name__ == "__main__":
    unittest.main()
