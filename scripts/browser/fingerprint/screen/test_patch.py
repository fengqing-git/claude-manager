"""Offline native-screen restoration checks; no browser or build is executed."""

from functools import lru_cache
import importlib.util
from pathlib import Path
import subprocess
import sys
import unittest

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parents[3] / "target/browser-engine/macos-arm64/src"
SPEC = importlib.util.spec_from_file_location("native_screen_recipe", HERE / "patch.py")
patch = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(patch)


@lru_cache(maxsize=None)
def pinned_source(path):
    return subprocess.check_output(
        ["git", "show", "HEAD:" + path], cwd=SOURCE, text=True)


@lru_cache(maxsize=None)
def complete_recipe():
    sys.path.insert(0, str(HERE.parents[1]))
    import macos_pipeline as pipeline
    paths = sorted(set(pipeline.ADDITIONS) | {
        path for recipe in pipeline.RECIPES for path in recipe.PATHS})
    originals, _ = pipeline.read_baseline(paths)
    return pipeline, originals, pipeline.desired(originals)


class NativeScreenRecipeTests(unittest.TestCase):
    def result(self, path):
        return patch.apply(path, pinned_source(path))

    def test_all_eleven_original_paths_remain_in_restoration_inventory(self):
        self.assertEqual(len(patch.PATHS), 11)
        self.assertEqual(set(patch.PATHS), set(patch.ANCHORS))
        self.assertEqual(patch.ADDITIONS, {})
        for name in ("account_screen_profile.h", "account_screen_emulation.h",
                     "account_screen_input.h", "account_screen_profile_test.cc",
                     "accessibility_patch.py", "emulator_patch.py",
                     "widget_patch.py", "native_ui_patch.py"):
            self.assertTrue((HERE / name).is_file(), name)

    def test_render_layout_fullscreen_and_all_input_are_upstream_byte_for_byte(self):
        for path in patch.PATHS:
            with self.subTest(path=path):
                original = pinned_source(path)
                self.assertEqual(patch.apply(path, original), original)
                self.assertEqual(patch.apply(path, self.result(path)), original)

    def test_screen_keeps_no_aborting_seed_guard(self):
        # Renderers are configured before their first task; screen.cc is upstream.
        path = patch.CORE + "screen.cc"
        source = self.result(path)
        self.assertEqual(source, pinned_source(path))
        self.assertNotIn("CurrentAccountFingerprint", source)
        with self.assertRaises(ValueError):
            patch.apply(path, source + "\n// (void)CurrentAccountFingerprint();\n")

    def test_unknown_missing_duplicate_or_retired_sources_are_rejected(self):
        with self.assertRaises(ValueError):
            patch.apply("unexpected.cc", "")
        for path in patch.PATHS:
            with self.subTest(path=path):
                original = pinned_source(path)
                for source in ("", original + original):
                    with self.assertRaises(ValueError):
                        patch.apply(path, source)
                for marker in patch.RETIRED_MARKERS:
                    with self.assertRaises(ValueError):
                        patch.apply(path, original + "\n// " + marker + "\n")

    def test_gn_retains_other_profiles_and_removes_retired_screen_sources(self):
        pipeline, originals, files = complete_recipe()
        platform = "third_party/blink/renderer/platform/BUILD.gn"
        frame = "third_party/blink/renderer/core/frame/build.gni"
        self.assertIn(frame, pipeline.build_edits.PATHS)
        self.assertEqual(files[frame], originals[frame])
        for token in ("account_fingerprint.cc", "account_device_profile.h",
                      "account_device_profile_test.cc", "account_gpu_profile.h",
                      "fonts/account_font_policy.cc", "fonts/account_font_policy_test.cc",
                      "fonts/account_font_names.cc", "fonts/mac/account_font_source_mac.mm",
                      'test("cm_account_rendering_unittests")'):
            self.assertIn(token, files[platform])
        for path in (platform, frame):
            self.assertNotIn("account_screen_", files[path])
        self.assertFalse(any("account_screen_" in path for path in pipeline.ADDITIONS))
        for text in ("", originals[frame] + originals[frame],
                     originals[frame] + '\n# account_screen_input.h\n'):
            with self.assertRaises(ValueError):
                pipeline.build_edits.apply(frame, text)

    def test_complete_pipeline_restores_recorded_native_baselines_in_memory(self):
        pipeline, originals, files = complete_recipe()
        formatter = SOURCE / "buildtools/mac_arm64-format/clang-format"
        for path in patch.PATHS:
            with self.subTest(path=path):
                expected = patch.apply(path, originals[path])
                expected = subprocess.run(
                    [str(formatter), "--style=file", "--assume-filename=" + str(SOURCE / path)],
                    input=expected, text=True, capture_output=True, check=True).stdout
                self.assertEqual(files[path], expected)
                self.assertNotIn("AccountScreen", files[path])
                self.assertNotIn("account_screen_", files[path])
                self.assertNotIn("cm_original_child_screen_infos_", files[path])
                self.assertNotIn("DevicePixelRatioForNativeWheel", files[path])

    def test_other_device_font_and_proxy_recipe_paths_are_preserved(self):
        pipeline, _, files = complete_recipe()
        self.assertIn("AccountHardwareConcurrency", files[pipeline.device_profile.PATHS[0]])
        gpu_header = "third_party/blink/renderer/platform/graphics/account_gpu_readback.h"
        self.assertIn(gpu_header, pipeline.ADDITIONS)
        for index in (1, 3):
            gpu_source = files[pipeline.device_profile.PATHS[index]]
            self.assertIn('#include "' + gpu_header + '"', gpu_source)
            self.assertEqual(gpu_source.count("CHECK(ApplyAccountGpuReadbackFormat("), 1)
        for dispatch in ("return ApplyAccountPackedGpuReadback(", "return ApplyAccountGpuColorReadback("):
            self.assertIn(dispatch, files[gpu_header])
        self.assertIn("AccountTrustedSystemFont", files[pipeline.rendering_profile.PATHS[0]])
        self.assertIn("AccountSpeechVoices", files[pipeline.rendering_profile.PATHS[4]])
        self.assertIn("AccountMediaDeviceLabel", files[pipeline.rendering_profile.PATHS[8]])
        self.assertIn("(deny network-outbound)", files["sandbox/mac/cm_network_policy.h"])
        self.assertIn("PerturbOpaqueRgba8", files[
            "third_party/blink/renderer/platform/account_fingerprint.cc"])
        self.assertIn("PerturbAudio", files[
            "third_party/blink/renderer/platform/account_fingerprint.cc"])

    def test_restoration_planner_never_deletes_retained_old_helper_files(self):
        pipeline, originals, files = complete_recipe()
        retired = {
            "third_party/blink/renderer/platform/account_screen_profile.h",
            "third_party/blink/renderer/platform/account_screen_profile_test.cc",
            patch.CORE + "account_screen_emulation.h",
            patch.CORE + "account_screen_input.h",
        }
        before = {**originals, **{path: None for path in pipeline.ADDITIONS},
                  **{path: "retained old source\n" for path in retired}}
        _, records = pipeline.make_patch(before, files)
        self.assertFalse(retired.intersection(record["path"] for record in records))
        self.assertEqual(pipeline.make_patch(files, files), ("", []))


if __name__ == "__main__":
    unittest.main()
