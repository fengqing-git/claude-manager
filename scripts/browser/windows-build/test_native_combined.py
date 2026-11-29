"""Accept the Mac-verified combined product patch and select the production build arguments."""

import json
import hashlib
from pathlib import Path
import tempfile
import unittest

from native_apply import COMBINED_PREFIXES, inventory
from native_args import before_dchecks_off, expected_args, legacy_manual_args, smoke_args
from native_delta import HISTORY, current_combined
from native_history import sources


def patch(*names):
    return "".join(f"--- a/{name}\n+++ b/{name}\n@@ -1 +1 @@\n-a\n+b\n" for name in names).encode()


class CombinedPatchTests(unittest.TestCase):
    def test_accepts_product_directories_only_in_combined_mode(self):
        names = ["ui/base/l10n/l10n_util.cc", "media/capture/x.cc", "chrome/browser/a.cc",
                 "components/services/font_data/font_data_service_impl.cc",
                 "third_party/leveldatabase/src/db/log_reader.h"]
        self.assertEqual(inventory(patch(*names), COMBINED_PREFIXES, 400), names)
        with self.assertRaises(ValueError):
            inventory(patch(*names))

    def test_rejects_sub_repositories_and_oversized_sets(self):
        with self.assertRaises(ValueError):
            inventory(patch("v8/src/api.cc"), COMBINED_PREFIXES, 400)
        with self.assertRaises(ValueError):
            inventory(patch("components/services/other/x.cc"), COMBINED_PREFIXES, 400)
        with self.assertRaises(ValueError):
            inventory(patch(*[f"base/f{index}.cc" for index in range(401)]), COMBINED_PREFIXES, 400)


class DeltaTests(unittest.TestCase):
    def setUp(self):
        self.initial = "a" * 64
        self.latest = "b" * 64
        self.before = "c" * 64
        self.after = "d" * 64
        self.patched = {"patches": [{"sha256": self.initial, "applied": True,
                                   "files": [{"path": "chrome/a.cc", "after_sha256": self.before}]}]}

    def write_delta(self, state):
        data = patch("chrome/a.cc")
        digest = hashlib.sha256(data).hexdigest()
        (state / "patches").mkdir()
        (state / "patches" / ("delta-" + digest[:16] + ".patch")).write_bytes(data)
        record = {"delta_sha256": digest, "from_combined_sha256": self.initial,
                  "to_combined_sha256": self.latest,
                  "files": [{"path": "chrome/a.cc", "before_sha256": self.before,
                             "after_sha256": self.after}]}
        (state / HISTORY).write_text(json.dumps({"applied": [record]}))
        return record

    def test_reads_the_tree_position_from_the_last_delta_or_the_first_patch(self):
        with tempfile.TemporaryDirectory() as directory:
            state = Path(directory)
            (state / "patch-receipt.json").write_text(json.dumps(self.patched))
            self.assertEqual(current_combined(state), self.initial)
            self.write_delta(state)
            self.assertEqual(current_combined(state), self.latest)
            self.assertEqual(sources(state, self.patched)[0], {"chrome/a.cc": self.after})

    def test_history_may_grow_beyond_the_small_state_limit_but_stays_bounded(self):
        with tempfile.TemporaryDirectory() as directory:
            state = Path(directory)
            (state / "patch-receipt.json").write_text(json.dumps(self.patched))
            record = self.write_delta(state)
            record["padding"] = "x" * (1024 * 1024)
            (state / HISTORY).write_text(json.dumps({"applied": [record]}))
            self.assertEqual(current_combined(state), self.latest)
            record["padding"] = "x" * (5 * 1024 * 1024)
            (state / HISTORY).write_text(json.dumps({"applied": [record]}))
            with self.assertRaises(ValueError):
                current_combined(state)

    def test_rejects_a_delta_with_a_broken_chain_or_source_hash(self):
        for field in ("from_combined_sha256", "before_sha256"):
            with self.subTest(field=field), tempfile.TemporaryDirectory() as directory:
                state = Path(directory)
                record = self.write_delta(state)
                target = record["files"][0] if field == "before_sha256" else record
                target[field] = "e" * 64
                (state / HISTORY).write_text(json.dumps({"applied": [record]}))
                with self.assertRaises(ValueError):
                    sources(state, self.patched)

    def test_rejects_changed_preserved_patch_bytes(self):
        with tempfile.TemporaryDirectory() as directory:
            state = Path(directory)
            record = self.write_delta(state)
            saved = state / "patches" / ("delta-" + record["delta_sha256"][:16] + ".patch")
            saved.write_bytes(b"changed")
            with self.assertRaises(ValueError):
                sources(state, self.patched)


class BuildArgumentsTests(unittest.TestCase):
    def test_production_turns_the_gate_off(self):
        self.assertIn("cm_browser_gate_build = true\n", expected_args(None))
        production = expected_args(None, production=True)
        self.assertIn("cm_browser_gate_build = false\n", production)
        self.assertNotIn("cm_browser_gate_build = true", production)

    def test_every_build_turns_fatal_dchecks_off(self):
        for arguments in (expected_args(None), expected_args(None, production=True), smoke_args()):
            self.assertIn("is_official_build = false\ndcheck_always_on = false\n", arguments)
        self.assertNotIn("dcheck_always_on", legacy_manual_args(Path("previous")))
        for production in (False, True):
            legacy = before_dchecks_off(None, production)
            self.assertNotIn("dcheck_always_on", legacy)
            self.assertEqual(legacy.replace("is_official_build = false\n",
                                            "is_official_build = false\ndcheck_always_on = false\n"),
                             expected_args(None, production))


if __name__ == "__main__":
    unittest.main()
