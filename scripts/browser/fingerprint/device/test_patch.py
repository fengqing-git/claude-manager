"""Offline recipe checks; these do not run or validate a browser."""

from pathlib import Path
import subprocess
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import patch

ROOT = HERE.parents[3]
SOURCE = ROOT / "target/browser-engine/macos-arm64/src"


class DevicePatchTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.originals = {path: subprocess.check_output(
            ["git", "show", "HEAD:" + path], cwd=SOURCE, text=True)
            for path in patch.PATHS}

    def test_all_pinned_targets_have_exact_anchors(self):
        for path in patch.PATHS:
            with self.subTest(path=path):
                source = self.originals[path]
                result = patch.apply(path, source)
                self.assertNotEqual(result, source)
                with self.assertRaises(ValueError):
                    patch.apply(path, result)

    def test_refuses_unknown_missing_and_ambiguous_sources(self):
        with self.assertRaises(ValueError):
            patch.apply("unexpected.cc", "")
        for path in patch.PATHS:
            with self.subTest(path=path):
                with self.assertRaises(ValueError):
                    patch.apply(path, "")
                original = self.originals[path]
                with self.assertRaises(ValueError):
                    patch.apply(path, original + original)

    def test_all_additions_are_inside_owned_module(self):
        for destination, source in patch.ADDITIONS.items():
            self.assertTrue(destination.startswith(patch.PLATFORM))
            self.assertTrue(source.is_file())
            self.assertTrue(source.resolve().is_relative_to(HERE))

    def test_cpu_hook_preserves_unmanaged_original(self):
        result = patch.apply(patch.PATHS[0], self.originals[patch.PATHS[0]])
        self.assertIn("CurrentAccountFingerprint()", result)
        self.assertIn("return available;", result)

    def test_gpu_readback_retains_pack_and_typed_array_bounds(self):
        result = patch.apply(patch.PATHS[1], self.originals[patch.PATHS[1]])
        for token in ["params.row_length", "&required, &padding, &skipped",
                      "ByteSpanMaybeShared()", "offset_in_bytes.ValueOrDie()",
                      "ApplyAccountGpuReadbackFormat", "account_format.pixel_bytes",
                      "AccountGpuReadbackColorFormat(format, type)",
                      "readback_failed = preserve_account_errors()"]:
            self.assertTrue(token in result, "Missing readback guard: " + token)

    def test_pbo_readback_retains_original_range_and_binding(self):
        result = patch.apply(patch.PATHS[3], self.originals[patch.PATHS[3]])
        tokens = ["base::UncheckedMalloc", "base::UncheckedFreeDeleter",
                  "GetBufferSubDataCHROMIUM(",
                  "BindBuffer(GL_PIXEL_PACK_BUFFER, 0)",
                  "ReadPixels(x, y, width, height, format, type, packed.data())",
                  "BindBuffer(GL_PIXEL_PACK_BUFFER, buffer->Object())",
                  "ApplyAccountGpuReadbackFormat(", "ContextGL()->BufferSubData("]
        positions = []
        start = result.index("pixel pack privacy storage unavailable")
        for token in tokens:
            self.assertTrue(token in result, "Missing PBO step: " + token)
            if token not in ["base::UncheckedMalloc", "base::UncheckedFreeDeleter"]:
                positions.append(result.index(token, start))
        self.assertEqual(positions, sorted(positions))
        self.assertIn("if (readback_failed || isContextLost())", result)
        self.assertNotIn("PixelStorei(", result[start:positions[-1]])
        self.assertTrue("offset % static_cast<int64_t>(pack_format.component_bytes)" in result)

    def test_webgpu_identifier_mask_does_not_change_the_backend(self):
        result = patch.apply(patch.PATHS[2], self.originals[patch.PATHS[2]])
        for token in ["architecture_ = String();", "device_ = String();",
                      "driver_ = String();", "description_ = String();"]:
            self.assertIn(token, result, "Missing adapter redaction: " + token)
        self.assertNotIn("limits_ =", result)
        self.assertNotIn("features_ =", result)
        self.assertNotIn("GetHandle()", result)
        for token in ("backend_ = String();", "type_ = String();", "power_preference_ = String();",
                      "vendor_ = AccountGpuVendor(vendor_);", "if (!account->UsesNativeReadbacks())"):
            self.assertTrue(token in result, token)

    def test_webgpu_limits_are_checked_before_the_real_device_request(self):
        result = patch.apply(patch.PATHS[4], self.originals[patch.PATHS[4]])
        position = result.index("AccountWebGpuRequestWithinLimits(required_limits, *limits_)")
        self.assertLess(result.index("GPUSupportedLimits::Populate("), position)
        self.assertLess(position, result.index("GetHandle().RequestDevice("))
        self.assertTrue("ApplyAccountWebGpuLimits(limits);" in result)
        self.assertTrue("required_features_set.insert(AsDawnEnum(f));" in result)
        self.assertTrue("if (!features_->Has(f.AsEnum()))" in result)

    def test_feature_visibility_and_request_validation_share_the_same_set(self):
        result = patch.apply(patch.PATHS[5], self.originals[patch.PATHS[5]])
        position = result.index("AccountWebGpuFeatureAllowed(feature_name.AsString().Utf8())")
        self.assertLess(position, result.index("features_.insert(feature_name.AsString());"))
        self.assertLess(position, result.index("features_bitset_.set("))

    def test_webgl_texture_profile_is_used_by_the_existing_validators(self):
        result = patch.apply(patch.PATHS[1], self.originals[patch.PATHS[1]])
        for member in ("max_texture_size_", "max_cube_map_texture_size_", "max_renderbuffer_size_",
                       "max3d_texture_size_", "max_array_texture_layers_"):
            self.assertTrue(member + " = AccountWebGlDimensionMaximum(" in result, member)
            self.assertTrue("return WebGLAny(script_state, " + member + ");" in result, member)
        self.assertLess(result.index("max_texture_size_ = AccountWebGlDimensionMaximum("),
                        result.index("max_texture_level_ ="))
        self.assertTrue("if (width > max_renderbuffer_size_)" in result)
        self.assertTrue("width > (max_texture_size_ >> level)" in result)


if __name__ == "__main__":
    unittest.main()
