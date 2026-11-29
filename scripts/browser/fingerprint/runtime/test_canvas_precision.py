"""Known native alpha boundaries, including the actual scalar half conversion."""

import unittest

from .canvas_precision import bitmap_half_values, expected_alphas, half_values, unorm


class CanvasPrecisionTests(unittest.TestCase):
    def test_only_native_rounding_and_truncation_are_accepted(self):
        self.assertEqual(half_values(191 / 255), {0.74853515625, 0.7490234375})
        self.assertEqual(expected_alphas(2, 0, "float16", 4), {0.74853515625, 0.7490234375})
        self.assertNotIn(0.75, expected_alphas(2, 0, "float16", 4))
        self.assertNotIn(0.748046875, expected_alphas(2, 0, "float16", 2))

    def test_integer_alpha_and_expanded_float32_remain_exact(self):
        self.assertEqual(expected_alphas(2, 0, "unorm8", 1), {191})
        self.assertEqual(expected_alphas(2, 0, "unorm8", 4), {0.7490196228027344})
        self.assertEqual(expected_alphas(8, 3, "float16", 2, True), {1.0})
        self.assertEqual(expected_alphas(0, 0, "float16", 2), {0.0})

    def test_png_u16_quantization_uses_the_native_single_precision_product(self):
        self.assertEqual(unorm(0.501953125, 65535), 32896)
        self.assertEqual(unorm(0.74853515625, 65535), 49055)
        self.assertEqual(unorm(0.2509765625, 65535), 16448)

    def test_default_bitmap_decode_quantizes_png_color_before_half_readback(self):
        self.assertEqual(bitmap_half_values(24576 / 65535, 0), {0.37646484375})
        self.assertEqual(bitmap_half_values(24576 / 65535, 1), {0.376708984375})
        self.assertEqual(bitmap_half_values(0, 1), {0.0})
        self.assertEqual(bitmap_half_values(1, 1), {1.0009765625})


if __name__ == "__main__":
    unittest.main()
