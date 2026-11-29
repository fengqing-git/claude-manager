"""Synthetic raw fixtures exercise rejection paths; they are not browser evidence."""

import copy
import hashlib
import math
import struct
import unittest

from .validate import BASE, HDR, bounded, cases_for, frame as check_frame, identity_domains, validate
from .validate_pixels import control_bytes, converted, crop, decode, drawing, native_alpha_roundtrip, packed
from .test_validate_hdr_fixtures import carrier, half_canvas, native_rejected

IMAGE_DATA_RGBA = bytes.fromhex(
    "14395c82a2d1f3163b6086aacef3193e6488acd2f81b41668bb0d5fa1f44688eb4daff22"
    "476c90b6dd00264a6f94b9de02284c72aaaad4062b4f769abce30b2e53789cc2e70c3256"
    "7ba0c5ea0e35597eaac6f112375c81a6caf2163a5f84aacef2173c6287acd1f61c41668a"
    "b2d4f61e43698cb2d7fb21466a90b5daff25486e")


def mask(x, y, channel, seed):
    return hashlib.sha256(f"{seed}/{x}/{y}/{channel}".encode()).digest()[0] & 1


def projected(pixels, width, seed, half=False, origin=(0, 0)):
    output = bytearray()
    for index, rgba in enumerate(pixels):
        x, y = origin[0] + index % width, origin[1] + index // width
        if half:
            values = list(struct.unpack("<4H", struct.pack("<4e", *rgba)))
            if rgba[3] > 0:
                for channel in range(3):
                    if values[channel] & 0x7c00 not in {0, 0x7c00}:
                        values[channel] = (values[channel] & ~1) | mask(x, y, channel, seed)
            output.extend(struct.pack("<4H", *values))
        else:
            values = [round(max(0, min(1, item)) * 255) for item in rgba]
            alpha = values[3]
            if alpha:
                for channel in range(3):
                    premul = (values[channel] * alpha + 127) // 255
                    premul = (premul & ~1) | mask(x, y, channel, seed)
                    if premul > alpha: premul = alpha - 1
                    values[channel] = (premul * 255 + alpha // 2) // alpha
            else: values = [0, 0, 0, 0]
            output.extend(values)
    return bytes(output)


def reference(alpha, hdr, kind, seed):
    space = "display-p3" if hdr else "srgb"
    pixels = drawing(alpha, space)
    input_raw = None
    if hdr:
        pixels = []
        for index in range(128):
            pixels.append((2 if index % 7 == 0 else ((index * 17 + 29) % 256) / 255,
                -0.25 if index % 7 == 0 else ((index * 7 + 71) % 256) / 255,
                ((index * 11 + 131) % 256) / 255, (0, .25, .5, .75, 1)[index % 5] if alpha else 1))
        input_raw = struct.pack("<512e", *(child for rgba in pixels for child in rgba))
        pixels = [(0, 0, 0, 0) if rgba[3] == 0 else rgba for rgba in decode(input_raw, 2)]
    half = projected(pixels, 16, seed, True) if hdr else None
    if hdr: pixels = decode(half, 2)
    raw = projected(pixels, 16, seed)
    result = {"kind": kind, "alpha": alpha, "requestedHdr": hdr,
        "attributes": {"alpha": alpha, "colorSpace": space, "colorType": "float16" if hdr else "unorm8"},
        "width": 16, "height": 8, "colorSpace": space, "pixelFormat": "rgba-unorm8", "rgba": list(raw)}
    if hdr:
        result["hdrInput"] = {"type": "Float16Array", "colorSpace": space, "pixelFormat": "rgba-float16",
            "width": 16, "height": 8, "before": list(input_raw), "after": list(input_raw)}
        result["float16"] = {"width": 16, "height": 8, "colorSpace": space,
            "pixelFormat": "rgba-float16", "type": "Float16Array", "bytes": list(half)}
    return result


def buffer(raw, width, size=1):
    return {"status": "fulfilled", "value": {"allocationSize": len(raw),
        "layouts": [{"offset": 0, "stride": width * 4 * size}], "bytes": list(raw)}}


def frame(ref, name, seed, control=False):
    half = not control and ref["requestedHdr"]
    source = decode(control_bytes()) if control else decode(bytes(ref["float16"]["bytes"]), 2) if half else decode(bytes(ref["rgba"]))
    cropped, visible_crop = name.endswith("croppedBitmap"), name.endswith("visibleCrop")
    width, height = (8, 4) if control or cropped else (16, 8)
    sx, sy, cw, ch = (4, 2, 8, 4) if cropped or visible_crop else (0, 0, width, height)
    source = crop(source, 8 if control else 16, sx, sy, cw, ch)
    space = "srgb" if control else ref["colorSpace"]
    native = control_bytes() if control else projected(source, cw, seed, half, (sx, sy))
    image_data = control and name == "imageDataBuffer"
    if image_data:
        native = b"".join(bytes((native[index + 2], native[index + 1], native[index], native[index + 3]))
                          for index in range(0, len(native), 4))
    outputs = {}
    for field, target in (("rgba", "srgb"), ("p3", "display-p3")):
        pixels = converted(source, space, target)
        raw = bytes(round(item * 255) for rgba in pixels for item in rgba) if control else projected(pixels, cw, seed, origin=(sx, sy))
        if image_data and field == "rgba": raw = native_alpha_roundtrip(control_bytes())
        outputs[field] = buffer(raw, cw)
    rgba_values = decode(bytes(outputs["rgba"]["value"]["bytes"]))
    sub = crop(rgba_values, cw, 2, 1, 4, 2)
    return {"format": "BGRA" if image_data else None if half else "RGBA", "codedWidth": width, "codedHeight": height,
        "visibleRect": {"x": 4 if visible_crop else 0, "y": 2 if visible_crop else 0, "width": cw, "height": ch},
        "displayWidth": cw, "displayHeight": ch, "timestamp": 0 if name == "captureStream" else 701 if name == "userBuffer" else 700,
        "duration": None, "colorSpace": {"primaries": "smpte432" if space == "display-p3" else "bt709",
            "transfer": "iec61966-2-1", "matrix": "rgb", "fullRange": True},
        "native": native_rejected() if half else buffer(native, cw), **outputs,
        **({"hdrCanvas": half_canvas(projected(source, cw, seed, True), cw, ch)} if half else {}),
        "crop": buffer(bytes(round(item * 255) for rgba in sub for item in rgba), 4)}


def fixture(seed="one", realm="window"):
    result = {"kind": "cm-canvas-transfer-v1", "version": 1, "realm": realm,
              "status": "executed", "cases": {}, "security": {"status": "not_requested"},
              "hdrDestinationCarrier": carrier(seed, projected)}
    refs = {}
    for name in cases_for(realm):
        if name == "captureStream" and realm == "worker":
            result["cases"][name] = {"status": "not_exposed"}; continue
        control = name in {"userBuffer", "imageDataBuffer"}
        alpha = name == "captureStream" or ":alpha:" in name
        hdr = name.startswith("hdr:")
        kind = "offscreen" if hdr else "html" if name == "captureStream" else name.split(":")[0]
        key = (alpha, hdr, kind)
        if not control and key not in refs: refs[key] = reference(alpha, hdr, kind, seed)
        ref = refs.get(key)
        item = {"original": list(control_bytes())} if control else {"reference": copy.deepcopy(ref)}
        item["frame"] = frame(ref, name, seed, control)
        result["cases"][name] = {"status": "fulfilled", "value": item}
    if realm == "window":
        worker = fixture(seed, "worker")
        result["workerInputs"] = reference(True, False, "offscreen", seed)
        result["workerInputsHdr"] = reference(True, True, "offscreen", seed)
        for name in ("inboundBitmap", "inboundFrame", "inboundHdrBitmap", "inboundHdrFrame"):
            ref = result["workerInputsHdr" if name.startswith("inboundHdr") else "workerInputs"]
            worker["cases"][name] = {"status": "fulfilled", "value": frame(ref, name, seed)}
        ref = reference(True, False, "transferredOffscreen", seed)
        worker["cases"]["inboundCanvas"] = {"status": "fulfilled", "value": {"reference": ref, "frame": frame(ref, "inboundCanvas", seed)}}
        result["worker"] = {"status": "fulfilled", "value": worker}
        result["transferredState"] = {"bitmapWidth": 0, "frameWidth": 0, "hdrBitmapWidth": 0, "hdrFrameWidth": 0}
        result["security"] = {"status": "fulfilled", "value": {key: {"status": "rejected",
            "error": {"name": "SecurityError", "message": "Owned tainted fixture"}} for key in ("reads", "frame", "capture")}}
    return result


class CanvasTransferValidationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.value = fixture()

    def changed(self):
        return copy.deepcopy(self.value)

    def test_real_bytes_controls_hdr_crops_and_workers_pass_without_mutation(self):
        before = copy.deepcopy(self.value)
        result = validate(self.value)
        self.assertTrue(result["ready"], result["gaps"])
        self.assertTrue(result["identities"])
        self.assertFalse(any("Buffer" in key or "tainted" in key for key in result["identities"]))
        self.assertEqual(identity_domains(self.value), result["identities"])
        self.assertEqual(before, self.value)

    def test_color_matrices_have_independent_known_primary_and_inverse_checks(self):
        p3 = converted([(1, 0, 0, 1)], "srgb", "display-p3")[0]
        for actual, expected in zip(p3, (0.9175, 0.2003, 0.1386, 1)):
            self.assertAlmostEqual(actual, expected, delta=0.001)
        original = converted([p3], "display-p3", "srgb")[0]
        self.assertAlmostEqual(original[0], 1, delta=0.001)
        self.assertLess(original[1], 0.001); self.assertLess(original[2], 0.001)

    def test_missing_or_unavailable_required_case_is_a_gap_never_a_pass(self):
        for failure in ("missing", "unavailable"):
            value = self.changed()
            if failure == "missing": del value["cases"]["offscreen:alpha:direct"]
            else: value["cases"]["offscreen:alpha:direct"] = {"status": "not_exposed"}
            with self.subTest(failure=failure): self.assertFalse(validate(value)["ready"])
            with self.assertRaises(ValueError): identity_domains(value)

    def test_native_allocation_stride_offset_size_and_alpha_are_not_declarations(self):
        for failure in ("size", "stride", "offset", "byte", "alpha"):
            value = self.changed(); row = value["cases"]["html:alpha:direct"]["value"]["frame"]["native"]["value"]
            if failure == "size": row["allocationSize"] -= 1
            elif failure == "stride": row["layouts"][0]["stride"] -= 4
            elif failure == "offset": row["layouts"][0]["offset"] = 4
            elif failure == "byte": row["bytes"][0] = True
            else: row["bytes"][3] = 255
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)

    def test_unmarked_control_pixels_must_remain_exact(self):
        for name in ("userBuffer", "imageDataBuffer"):
            for field in ("original", "native", "rgba"):
                value = self.changed(); item = value["cases"][name]["value"]
                if field == "original": item["original"][0] ^= 1
                else: item["frame"][field]["value"]["bytes"][0] ^= 1
                with self.subTest(name=name, field=field), self.assertRaises(ValueError): validate(value)

    def test_image_data_expected_bytes_match_all_128_observed_control_bytes(self):
        self.assertEqual(native_alpha_roundtrip(control_bytes()), IMAGE_DATA_RGBA)
        self.assertEqual(IMAGE_DATA_RGBA[8], 59)
        self.assertEqual(IMAGE_DATA_RGBA[21], 27)
        self.assertEqual(IMAGE_DATA_RGBA[54], 212)
        self.assertEqual(native_alpha_roundtrip(bytes([19, 56, 93, 0, 19, 56, 93, 255])),
                         bytes([0, 0, 0, 0, 19, 56, 93, 255]))
        result = validate(self.value)
        for prefix in ("window.", "worker."):
            self.assertEqual(result["coverage"][prefix + "imageDataBuffer.rgba"],
                             "exact_native_bgra_to_rgba_alpha_quantization")
            self.assertEqual(result["coverage"][prefix + "imageDataBuffer.native"], "byte_exact_unmarked_input")

    def test_every_changed_native_or_explicit_image_data_bit_including_alpha_is_rejected(self):
        original = self.value["cases"]["imageDataBuffer"]["value"]["frame"]
        pixels = decode(control_bytes())
        source = {"rgba": pixels, "pixels": pixels, "space": "srgb", "hdr": False}
        for field in ("native", "rgba"):
            for index in range(128):
                for bit in range(8):
                    item = copy.deepcopy(original); item[field]["value"]["bytes"][index] ^= 1 << bit
                    with self.subTest(field=field, index=index, bit=bit), self.assertRaises(ValueError):
                        check_frame(item, source, "imageDataBuffer", "control", {}, [], {}, True)

    def test_same_format_and_user_buffer_never_use_image_data_alpha_conversion(self):
        for name in ("imageDataBuffer", "userBuffer"):
            value = self.changed()
            items = [cases[name]["value"]["frame"] for cases in
                     (value["cases"], value["worker"]["value"]["cases"])]
            sub = crop(decode(control_bytes()), 8, 2, 1, 4, 2)
            for item in items:
                item["format"] = "RGBA"; item["native"] = buffer(control_bytes(), 8)
                item["rgba"] = buffer(control_bytes(), 8)
                item["crop"] = buffer(bytes(round(c * 255) for pixel in sub for c in pixel), 4)
            with self.subTest(name=name): self.assertTrue(validate(value)["ready"])
            for item in items: item["rgba"] = buffer(IMAGE_DATA_RGBA, 8)
            with self.subTest(name=name), self.assertRaises(ValueError): validate(value)

    def test_transparent_colors_and_same_frame_copy_crop_cannot_change(self):
        for failure in ("transparent", "crop", "origin"):
            value = self.changed(); name = "html:alpha:direct" if failure != "origin" else "html:alpha:visibleCrop"
            frame = value["cases"][name]["value"]["frame"]
            if failure == "transparent": frame["rgba"]["value"]["bytes"][0] = 10
            elif failure == "crop": frame["crop"]["value"]["bytes"][:4] = [0, 0, 0, 0]
            else: frame["visibleRect"]["x"] = 2
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)

    def test_final_projection_bits_catch_unprotected_or_wrong_origin_readback(self):
        value = self.changed()
        row = value["cases"]["html:opaque:direct"]["value"]["frame"]["rgba"]["value"]["bytes"]
        row[0] ^= 1
        with self.assertRaisesRegex(ValueError, "projection"): validate(value)

    def test_worker_window_impersonation_detach_and_inbound_replacement_fail(self):
        for failure in ("realm", "detach", "inbound", "worker_security"):
            value = self.changed(); worker = value["worker"]["value"]
            if failure == "realm": worker["realm"] = "window"
            elif failure == "detach": value["transferredState"]["frameWidth"] = 16
            elif failure == "inbound": worker["cases"]["inboundFrame"]["value"]["rgba"]["value"]["bytes"][4] ^= 2
            else: worker["security"] = copy.deepcopy(value["security"])
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)

    def test_srgb_bytes_cannot_be_relabelled_as_p3(self):
        value = self.changed(); frame = value["cases"]["html:opaque:direct"]["value"]["frame"]
        frame["p3"] = copy.deepcopy(frame["rgba"])
        with self.assertRaises(ValueError): validate(value)

    def test_fake_f16_attributes_and_wrong_typed_array_cannot_pass_hdr(self):
        for failure in ("backing", "type", "size", "nan", "range"):
            value = self.changed(); ref = value["cases"]["hdr:alpha:direct"]["value"]["reference"]
            if failure == "backing": ref["attributes"]["colorType"] = "unorm8"
            elif failure == "type": ref["float16"]["type"] = "Uint8ClampedArray"
            elif failure == "size": ref["float16"]["bytes"].pop()
            elif failure == "nan": ref["float16"]["bytes"][:2] = [0, 126]
            else: ref["float16"]["bytes"][8:10] = list(struct.pack("<e", 10))
            with self.subTest(failure=failure):
                if failure == "backing": self.assertFalse(validate(value)["ready"])
                else:
                    with self.assertRaises(ValueError): validate(value)

    def test_f16_input_buffers_are_exact_and_extended_range_must_really_survive(self):
        for failure in ("before", "after", "range", "projection"):
            value = self.changed(); item = value["cases"]["hdr:opaque:direct"]["value"]
            if failure in {"before", "after"}: item["reference"]["hdrInput"][failure][0] ^= 1
            elif failure == "range": item["reference"]["float16"]["bytes"][:2] = list(struct.pack("<e", 1))
            else: item["frame"]["hdrCanvas"]["value"]["bytes"][0] ^= 1
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)
        value = self.changed()
        value["cases"]["hdr:alpha:direct"]["value"]["reference"]["hdrInput"] = {"error": {"name": "TypeError"}}
        with self.assertRaises(ValueError): validate(value)

    def test_a_genuinely_unavailable_f16_readback_is_retained_as_not_verified(self):
        value = self.changed(); item = value["cases"]["hdr:alpha:direct"]["value"]
        item["reference"]["float16"] = {"error": {"name": "NotSupportedError"}}
        result = validate(value)
        self.assertFalse(result["ready"])
        self.assertTrue(any("Float16Array_readback_missing" in gap for gap in result["gaps"]))

    def test_native_bgra_and_rgbx_layouts_are_decoded_without_changing_common_padding(self):
        raw = bytes([13, 29, 47, 0, 83, 103, 127, 239])
        bgra = packed(buffer(raw, 2)["value"], 2, 1, "BGRA")
        self.assertEqual(bgra["canonical"], bytes([47, 29, 13, 0, 127, 103, 83, 239]))
        rgbx = packed(buffer(raw, 2)["value"], 2, 1, "RGBX")
        self.assertEqual(rgbx["raw"], raw)
        self.assertEqual(rgbx["canonical"], bytes([13, 29, 47, 255, 83, 103, 127, 255]))
        value = self.changed(); frame = value["cases"]["html:opaque:direct"]["value"]["frame"]
        frame["format"] = "BGRA"; raw = frame["native"]["value"]["bytes"]
        for index in range(0, len(raw), 4): raw[index], raw[index + 2] = raw[index + 2], raw[index]
        self.assertTrue(validate(value)["ready"])

    def test_each_tainted_operation_requires_real_security_error(self):
        for name in ("reads", "frame", "capture"):
            value = self.changed(); value["security"]["value"][name]["error"]["name"] = "TypeError"
            with self.subTest(name=name), self.assertRaises(ValueError): validate(value)
        value = self.changed(); value["security"] = {"status": "not_requested"}
        self.assertFalse(validate(value)["ready"])

    def test_account_identity_domains_are_distinct_but_controls_are_standard_common(self):
        first, second = validate(self.value), validate(fixture("two"))
        self.assertEqual(first["identities"].keys(), second["identities"].keys())
        self.assertTrue(all(first["identities"][key] != second["identities"][key] for key in first["identities"]))
        self.assertEqual(self.value["cases"]["userBuffer"], fixture("two")["cases"]["userBuffer"])

    def test_unknown_cases_nonfinite_and_large_arrays_are_refused(self):
        value = self.changed(); value["cases"]["unreviewed"] = {"status": "fulfilled", "value": True}
        with self.assertRaises(ValueError): validate(value)
        with self.assertRaises(ValueError): bounded({"nan": math.nan})
        with self.assertRaises(ValueError): bounded({"bytes": [0] * 16385})

    def test_malformed_json_types_and_unbounded_native_clock_are_refused(self):
        for failure in ("status", "space", "backing", "half_type", "clock"):
            value = self.changed(); item = value["cases"]["hdr:opaque:direct"]
            if failure == "status": item["status"] = []
            elif failure == "space": item["value"]["reference"]["colorSpace"] = []
            elif failure == "backing": item["value"]["reference"]["attributes"]["colorType"] = []
            elif failure == "half_type": item["value"]["reference"]["float16"]["type"] = []
            else: value["cases"]["captureStream"]["value"]["frame"]["timestamp"] = 2**53
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate(value)


if __name__ == "__main__":
    unittest.main()
