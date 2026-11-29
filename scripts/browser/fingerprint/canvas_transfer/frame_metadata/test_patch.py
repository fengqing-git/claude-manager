#!/usr/bin/env python3
"""Read pristine inputs and verify private metadata recipes without applying them."""

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
sys.path.insert(0, str(ROOT / "scripts/browser"))
from fingerprint.canvas_transfer.frame_metadata import patch

SOURCE = ROOT / "target/browser-engine/macos-arm64/src"
# The product layer records these originals; older checkouts kept them in the spawn state.
STATES = (SOURCE.parent / "native-build/product-layer-state.json",
          SOURCE.parent / "native-build/macos-spawn-state.json")


def pristine(path):
    for location in STATES:
        state = json.loads(location.read_text()) if location.is_file() else {}
        if path in state.get("originals", {}):
            candidate = Path(state["baseline"]) / path
            data = candidate.read_bytes()
            if hashlib.sha256(data).hexdigest() != state["originals"][path]:
                raise ValueError("Recorded private metadata baseline changed")
            return data.decode()
    return (SOURCE / path).read_text()


class FrameMetadataRecipeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.original = {name: pristine(name) for name in patch.PATHS}
        cls.modified = {name: patch.apply(name, text) for name, text in cls.original.items()}

    def test_only_five_native_targets_and_two_native_test_additions(self):
        self.assertEqual(len(patch.PATHS), 5)
        self.assertEqual(len(patch.ADDITIONS), 2)
        for target, source in patch.ADDITIONS.items():
            self.assertTrue(target.startswith("media/"))
            self.assertLess(len(source.read_text().splitlines()), 400)
        for name, source in self.modified.items():
            self.assertIn("account_canvas_origin", source)
            self.assertNotIn("AccountFingerprint", source)
            self.assertNotIn("ConfigureAccount", source)
            with self.subTest(name=name), self.assertRaises(ValueError): patch.apply(name, source)
        with self.assertRaises(ValueError): patch.apply("unrecognized", "unmodified")

    def test_default_copy_merge_and_texture_clear_do_not_remove_provenance(self):
        header, source = (self.modified[name] for name in patch.PATHS[:2])
        self.assertIn("std::optional<gfx::Point> account_canvas_origin;", header)
        self.assertIn("MERGE_OPTIONAL_FIELD(account_canvas_origin, metadata_source)", source)
        for name in ("VideoFrameMetadata::VideoFrameMetadata", "VideoFrameMetadata::operator="):
            self.assertEqual(source.count(name), self.original[patch.PATHS[1]].count(name))
        clear = source[source.index("void VideoFrameMetadata::ClearTextureFrameMetadata()") :]
        self.assertNotIn("account_canvas_origin", clear)
        wrap = (SOURCE / "media/base/video_frame.cc").read_text()
        self.assertIn("wrapping_frame->metadata().MergeMetadataFrom(frame->metadata())", wrap)

    def test_nullable_versioned_private_field_and_native_read_guard_match(self):
        mojom = self.modified[patch.PATHS[2]]
        self.assertIn("[MinVersion=1]\n  gfx.mojom.Point? account_canvas_origin;", mojom)
        traits = self.modified[patch.PATHS[3]]
        self.assertIn("const std::optional<gfx::Point>& account_canvas_origin(", traits)
        read = self.modified[patch.PATHS[4]]
        self.assertIn("!input.ReadAccountCanvasOrigin(&account_canvas_origin)", read)
        self.assertLess(read.index("!media::IsAccountCanvasOriginValid(*account_canvas_origin)"),
                        read.index("output->account_canvas_origin = account_canvas_origin"))
        for filename in patch.ADDITIONS.values():
            tests = filename.read_text()
            self.assertIn("TEST(AccountCanvasFrameMetadata", tests)
            self.assertNotIn("navigator", tests)

    def test_missing_or_ambiguous_pinned_anchors_fail_closed(self):
        for name, source in self.original.items():
            with self.subTest(name=name), self.assertRaises(ValueError): patch.apply(name, "")
            with self.subTest(name=name), self.assertRaises(ValueError): patch.apply(name, source + source)

    def test_origin_math_uses_actual_native_types_and_rejects_signed_overflow(self):
        compiler = shutil.which("clang++")
        self.assertIsNotNone(compiler)
        source = self.modified[patch.PATHS[1]]
        functions = source[source.index("bool IsAccountCanvasOriginValid(") : source.index("VideoFrameMetadata::VideoFrameMetadata()")]
        main = r"""
#include <cassert>
#include <cstdint>
#include <limits>
#include <optional>
#include "media/base/limits.h"
#include "ui/gfx/geometry/point.h"
namespace media {
__FUNCTIONS__
}
int main() {
  constexpr int bound = media::limits::kMaxDimension * 2;
  assert(media::IsAccountCanvasOriginValid(gfx::Point(-bound, bound)));
  assert(!media::IsAccountCanvasOriginValid(gfx::Point(-bound - 1, 0)));
  assert(!media::IsAccountCanvasOriginValid(gfx::Point(0, bound + 1)));
  const auto moved = media::OffsetAccountCanvasOrigin(gfx::Point(-8, 12), gfx::Point(3, -7));
  assert(moved && moved->x() == -5 && moved->y() == 5);
  assert(!media::OffsetAccountCanvasOrigin(gfx::Point(bound, 0), gfx::Point(1, 0)));
  assert(!media::OffsetAccountCanvasOrigin(gfx::Point(0, -bound), gfx::Point(0, -1)));
  assert(!media::OffsetAccountCanvasOrigin(gfx::Point(std::numeric_limits<int>::max(), 0), gfx::Point(1, 0)));
  assert(!media::OffsetAccountCanvasOrigin(gfx::Point(1, 0), gfx::Point(std::numeric_limits<int>::min(), 0)));
}
""".replace("__FUNCTIONS__", functions)
        self.assertNotRegex(functions, r"(?<!int64_t\{)origin\.[xy]\(\)\s*\+")
        with tempfile.TemporaryDirectory() as directory:
            directory = Path(directory)
            native = directory / "origin-math.cc"; native.write_text(main)
            binary = directory / "origin-math"
            command = [compiler, "-std=c++20", "-I", str(SOURCE), "-I", str(SOURCE / "out/CmGate/gen"),
                       "-fno-exceptions", "-fno-rtti", str(native), "-o", str(binary)]
            result = subprocess.run(command, text=True, capture_output=True, timeout=60)
            self.assertEqual(result.returncode, 0, result.stderr)
            result = subprocess.run([str(binary)], text=True, capture_output=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
