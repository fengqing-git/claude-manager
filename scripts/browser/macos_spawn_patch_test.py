"""Checks the incremental recipe without a second Chromium checkout."""

import subprocess
import tempfile
import unittest
from pathlib import Path

import macos_spawn_changes
import macos_spawn_patch as patch
import macos_spawn_sandbox


class SpawnPatchTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.paths = sorted(set(patch.ADDITIONS) | {
            p for recipe in patch.RECIPES for p in recipe.PATHS})
        cls.originals, _ = patch.read_baseline(cls.paths)
        cls.files = patch.desired(cls.originals)

    def test_patch_applies_and_second_generation_is_empty(self):
        before = {**self.originals, **{p: None for p in patch.ADDITIONS}}
        payload, records = patch.make_patch(before, self.files)
        self.assertEqual(self.files["base/process/process.h"],
                         self.originals["base/process/process.h"])
        self.assertEqual({r["path"] for r in records},
                         {path for path, text in self.files.items()
                          if before.get(path) != text})
        with tempfile.TemporaryDirectory(prefix="cm-spawn-recipe-") as name:
            root = Path(name)
            for path, text in self.originals.items():
                destination = root / path
                destination.parent.mkdir(parents=True, exist_ok=True)
                destination.write_text(text)
            saved = root / "change.patch"
            saved.write_text(payload)
            subprocess.run(["git", "apply", "--check", "--whitespace=error", str(saved)],
                           cwd=root, check=True, capture_output=True)
            subprocess.run(["git", "apply", "--whitespace=error", str(saved)],
                           cwd=root, check=True, capture_output=True)
            actual = {p: (root / p).read_text() for p in self.files}
            self.assertEqual(actual, self.files)
            self.assertEqual(patch.make_patch(actual, self.files), ("", []))

    def test_changed_or_duplicate_anchor_is_rejected(self):
        for text in ("missing", "anchor anchor"):
            with self.assertRaises(ValueError):
                macos_spawn_changes.once(text, "anchor", "replacement")

    def test_only_relative_mac_paths_and_no_embedded_nul(self):
        for path, text in self.files.items():
            self.assertFalse(Path(path).is_absolute())
            self.assertNotIn("..", Path(path).parts)
            self.assertNotRegex(Path(path).name, r"_win[._]")
            self.assertNotIn("\0", text)
            self.assertTrue(text.endswith("\n"))

    def test_new_file_and_original_hashes_are_recorded(self):
        payload, records = patch.make_patch({"a.cc": "before\n", "b.cc": None},
                                            {"a.cc": "after\n", "b.cc": "new\n"})
        self.assertIn("--- /dev/null", payload)
        self.assertEqual(records[0]["before_sha256"], patch.digest(b"before\n"))
        self.assertIsNone(records[1]["before_sha256"])
        self.assertEqual(records[1]["after_sha256"], patch.digest(b"new\n"))

    def test_only_explicit_unique_unsandboxed_utility_can_use_network_fallback(self):
        source = '''#include <cassert>
#include <cstring>
#include <string_view>
#include <initializer_list>
#define UNSAFE_TODO(x) (x)
''' + macos_spawn_sandbox.EARLY_ROLE + r'''
bool Check(std::initializer_list<const char*> args) {
  return IsCmUnsandboxedUtility(static_cast<int>(args.size()), args.begin());
}
int main() {
  assert(Check({"helper", "--type=utility", "--service-sandbox-type=none"}));
  assert(!Check({"helper", "--type=renderer"}));
  assert(!Check({"helper", "--type=gpu-process", "--service-sandbox-type=none"}));
  assert(!Check({"helper", "--type=utility"}));
  assert(!Check({"helper", "--type=utility", "--service-sandbox-type=network"}));
  assert(!Check({"helper", "--type=utility", "--type=utility", "--service-sandbox-type=none"}));
  assert(!Check({"helper", "--type=utility", "--service-sandbox-type=none", "--service-sandbox-type=none"}));
  assert(!Check({"helper", "--type", "utility", "--service-sandbox-type=none"}));
  assert(!Check({"helper", "--type=utility", "--service-sandbox-type=none", "--no-sandbox"}));
}
'''
        with tempfile.TemporaryDirectory(prefix="cm-helper-role-") as name:
            root = Path(name)
            (root / "test.cc").write_text(source)
            subprocess.run(["/usr/bin/clang++", "-std=c++20", "-Wall", "-Wextra", "-Werror",
                            str(root / "test.cc"), "-o", str(root / "test")],
                           check=True, capture_output=True)
            subprocess.run([str(root / "test")], check=True, capture_output=True)


if __name__ == "__main__":
    unittest.main()
