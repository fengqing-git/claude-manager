"""Negative F16 standard API cases never replace real multi-account acceptance."""

import copy
import struct
import unittest

from .test_validate import fixture
from .validate import identity_domains, validate
from .validate_pixels import crop, decode


class StandardHdrTransferTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.value = fixture()

    def changed(self):
        return copy.deepcopy(self.value)

    def output(self, value, name="hdr:alpha:direct"):
        return value["cases"][name]["value"]["frame"]["hdrCanvas"]["value"]

    def test_all_standard_f16_outputs_execute_without_claiming_native_f16_copyto(self):
        before = self.changed()
        result = validate(self.value)
        self.assertTrue(result["ready"], result["gaps"])
        self.assertEqual(sum(value == "standard_not_exposed_F16_copyTo" for value in result["coverage"].values()), 30)
        self.assertEqual(sum(key.endswith(".hdrCanvas") for key in result["identities"]), 30)
        self.assertFalse(any("hdr:" in key and key.endswith(".native") for key in result["identities"]))
        self.assertFalse(any("Carrier" in key for key in result["identities"]))
        self.assertEqual(self.value, before)

    def test_unavailable_plane_or_carrier_is_a_gap_not_a_pass(self):
        for field in ("plane", "carrier"):
            value = self.changed()
            if field == "plane": del value["cases"]["hdr:alpha:direct"]["value"]["frame"]["hdrCanvas"]
            else: del value["hdrDestinationCarrier"]
            with self.subTest(field=field): self.assertFalse(validate(value)["ready"])
            with self.assertRaises(ValueError): identity_domains(value)

    def test_actual_backing_typed_storage_dimensions_and_source_are_required(self):
        for failure in ("backing", "type", "size", "bytes", "space", "pixel_format", "source", "extra", "nan", "alpha"):
            value = self.changed(); output = self.output(value)
            if failure == "backing": output["attributes"]["colorType"] = "unorm8"
            elif failure == "type": output["type"] = "Uint16Array"
            elif failure == "size": output["width"] = True
            elif failure == "bytes": output["bytes"].pop()
            elif failure == "space": output["colorSpace"] = "srgb"
            elif failure == "pixel_format": output["pixelFormat"] = "rgba-unorm8"
            elif failure == "source": output["source"] = "Canvas source reference"
            elif failure == "extra": output["stride"] = 128
            elif failure == "nan": output["bytes"][:2] = [0, 126]
            else: output["bytes"][6:8] = list(struct.pack("<e", .5))
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)

    def test_carrier_known_input_is_exact_and_actual_output_only_contains_projection_bits(self):
        for failure in ("before", "after", "input_type", "output_alpha", "high_bit", "bit_domain", "geometry"):
            value = self.changed(); carrier = value["hdrDestinationCarrier"]["value"]
            if failure in {"before", "after"}: carrier["input"][failure][0] ^= 1
            elif failure == "input_type": carrier["input"]["type"] = "Float32Array"
            elif failure == "output_alpha": carrier["bytes"][6] ^= 1
            elif failure == "high_bit": carrier["bytes"][0] ^= 2
            elif failure == "bit_domain": carrier["bytes"][0] ^= 1
            else: carrier["height"] = 4
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)

    def test_clamped_extended_rgb_cannot_be_hidden_by_true_f16_metadata(self):
        value = self.changed(); output = self.output(value)
        pixels = decode(bytes(output["bytes"]), 2)
        output["bytes"] = list(b"".join(struct.pack("<4e", *(max(0, min(1, channel)) for channel in pixel))
                                          for pixel in pixels))
        with self.assertRaises(ValueError): validate(value)

    def test_second_projection_uses_destination_origin_and_keeps_source_crop_high_bits(self):
        for failure in ("old_domain", "changed_source"):
            value = self.changed()
            frame = value["cases"]["hdr:alpha:visibleCrop"]["value"]["frame"]
            if failure == "old_domain":
                full = decode(bytes(self.output(value)["bytes"]), 2)
                raw = b"".join(struct.pack("<4e", *pixel) for pixel in crop(full, 16, 4, 2, 8, 4))
                frame["hdrCanvas"]["value"]["bytes"] = list(raw)
            else: frame["hdrCanvas"]["value"]["bytes"][0] ^= 2
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)

    def test_null_native_result_cannot_be_substituted_with_wrong_error_or_fake_success(self):
        for failure in ("name", "message", "fulfilled", "missing", "missing_format", "format_type"):
            value = self.changed(); frame = value["cases"]["hdr:alpha:direct"]["value"]["frame"]
            if failure == "name": frame["native"]["error"]["name"] = "OperationError"
            elif failure == "message": frame["native"]["error"]["message"] = "Another unsupported operation"
            elif failure == "fulfilled": frame["native"] = {"status": "fulfilled", "value": True}
            elif failure == "missing_format": frame.pop("format")
            elif failure == "format_type": frame["format"] = []
            else: frame.pop("native")
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)

    def test_real_upstream_rgba_and_p3_checks_are_still_required(self):
        for field in ("rgba", "p3"):
            value = self.changed()
            value["cases"]["hdr:alpha:direct"]["value"]["frame"][field] = {"status": "not_exposed"}
            with self.subTest(field=field):
                if field == "rgba":
                    with self.assertRaises(ValueError): validate(value)
                else:
                    self.assertFalse(validate(value)["ready"])

    def test_same_frame_clone_and_worker_pixels_must_match_beyond_quantization_allowance(self):
        for realm, name in (("window", "hdr:alpha:cloneFrame"), ("worker", "hdr:alpha:direct")):
            value = self.changed(); rows = value if realm == "window" else value["worker"]["value"]
            rows["cases"][name]["value"]["frame"]["hdrCanvas"]["value"]["bytes"][8] ^= 2
            with self.subTest(realm=realm), self.assertRaises(ValueError): validate(value)


if __name__ == "__main__":
    unittest.main()
