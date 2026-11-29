"""Offline checks of the actual pinned readback entry points; no checkout writes."""

from pathlib import Path
import subprocess
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1]))
from fingerprint import generate_patch
from fingerprint.audio import patch as audio_patch
from fingerprint.canvas import patch

SOURCE = HERE.parents[3] / "target/browser-engine/macos-arm64/src"


def original(path):
    return subprocess.check_output(["git", "show", "HEAD:" + path], cwd=SOURCE).decode()


class ReadbackRecipeTests(unittest.TestCase):
    def test_base_recipe_covers_each_pinned_target_and_new_addition(self):
        for path in generate_patch.TARGETS:
            self.assertNotEqual(original(path), generate_patch.transform(path, original(path)))
        for name in generate_patch.ADDITIONS:
            self.assertTrue((generate_patch.HERE / name).is_file(), name)

    def test_controlled_recipe_extends_the_existing_canvas_hook(self):
        path = patch.CANVAS
        current = (SOURCE / path).read_text()
        updated = patch.apply(path, current)
        self.assertIn("CHECK(ApplyAccountFingerprintToPixmap(image_data_pixmap, sx, sy));", updated)
        self.assertNotIn("fingerprint->PerturbOpaqueRgba8(", updated)
        self.assertEqual(updated, patch.apply(path, updated))
        with self.assertRaises(ValueError):
            patch.apply(path, updated + "\nCHECK(ApplyAccountFingerprintToPixmap(image_data_pixmap, sx, sy));")

    def test_audio_modifies_only_four_readbacks_not_playback_or_fft_state(self):
        before = original(audio_patch.PATH)
        after = audio_patch.transform(before)
        self.assertEqual(before[before.index("void RealtimeAnalyser::WriteInput("):],
                         after[after.index("void RealtimeAnalyser::WriteInput("):])
        self.assertEqual(after.count("AccountAudioReadback account_readback("), 4)
        self.assertEqual(after.count("account_readback.Apply(magnitude_buffer_[i], i)"), 2)
        self.assertEqual(after.count("kAccountAnalyserTimeDomain"), 2)
        self.assertEqual(after.count("kAccountAnalyserFrequencyDomain"), 2)
        with self.assertRaises(ValueError):
            audio_patch.transform(after)

    def test_missing_audio_anchor_fails_before_generating_a_partial_recipe(self):
        before = original(audio_patch.PATH).replace(
            "void RealtimeAnalyser::GetByteTimeDomainData(", "void MissingReadback(", 1)
        with self.assertRaises(ValueError):
            audio_patch.transform(before)

    def test_base_and_controlled_build_inventory_are_consistent(self):
        path = patch.PATHS[0]
        desired = generate_patch.transform(path, original(path))
        self.assertEqual(desired, patch.apply(path, desired))
        current = (SOURCE / path).read_text()
        updated = patch.apply(path, current)
        for name, count in (("graphics/account_canvas_readback.cc", 2),
                            ("graphics/account_canvas_readback_test.cc", 1),
                            ("audio/account_audio_readback_test.cc", 1)):
            self.assertEqual(updated.count('"' + name + '"'), count)
        with self.assertRaises(ValueError):
            patch.apply(path, current + '\n"audio/account_audio_readback_test.cc"')


if __name__ == "__main__":
    unittest.main()
