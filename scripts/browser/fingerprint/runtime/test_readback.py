"""Synthetic raw-byte contract tests; these do not execute or attest a browser."""

import cmath
import copy
import hashlib
import math
import struct
import unittest
import zlib

from .readback import identity_readback, validate_readback
from .readback_audio import analyse, validate_audio
from .readback_canvas import png_pixels, validate_canvas
from .canvas_precision import unorm as quantize_unorm


def rounded(value, size):
    code = "e" if size == 2 else "f"
    return struct.unpack("<" + code, struct.pack("<" + code, value))[0]


def image(values, size=1, width=16, height=4):
    raw = bytes(values) if size == 1 else struct.pack("<" + ("e" if size == 2 else "f") * len(values), *values)
    return {"width": width, "height": height, "arrayType": {1: "Uint8ClampedArray", 2: "Float16Array",
            4: "Float32Array"}[size], "bytes": list(raw)}


def chunk(name, body):
    return struct.pack(">I", len(body)) + name + body + struct.pack(">I", zlib.crc32(name + body))


def png(values, depth=8, p3=False, filters=(0, 1, 2, 4), profile=None):
    raw = bytes(values) if depth == 8 else struct.pack(">" + "H" * len(values), *values)
    stride, step = 16 * 4 * (depth // 8), 4 * (depth // 8)
    encoded, prior = bytearray(), bytes(stride)
    for y, mode in enumerate(filters):
        row = raw[y * stride:(y + 1) * stride]
        encoded.append(mode)
        for x, value in enumerate(row):
            left, up, diagonal = row[x - step] if x >= step else 0, prior[x], prior[x - step] if x >= step else 0
            if mode == 4:
                estimate = left + up - diagonal
                predictor = min((left, up, diagonal), key=lambda entry: abs(estimate - entry))
            else:
                predictor = (0, left, up, (left + up) // 2)[mode]
            encoded.append((value - predictor) & 255)
        prior = row
    metadata = chunk(b"cICP", bytes((12, 13, 0, 1))) if p3 else b""
    if profile is not None:
        metadata = chunk(b"iCCP", b"owned\0\0" + zlib.compress(profile))
    return list(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 16, 4, depth, 6, 0, 0, 0))
                + metadata + chunk(b"IDAT", zlib.compress(encoded)) + chunk(b"IEND", b""))


def profile():
    axes = ((0.515102, 0.241182, -0.00104941), (0.291965, 0.692236, 0.0418818),
            (0.157153, 0.0665819, 0.784378))
    bodies = [b"XYZ " + bytes(4) + struct.pack(">iii", *(round(value * 65536) for value in axis)) for axis in axes]
    curve = b"para" + bytes(4) + struct.pack(">HH", 4, 0) + struct.pack(">iiiiiii",
        *(round(value * 65536) for value in (2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045, 0, 0)))
    bodies.extend([curve] * 3)
    data, offset, tags = bytearray(132), 132 + 6 * 12, bytearray()
    data[16:24], data[36:40] = b"RGB XYZ ", b"acsp"
    data[128:132] = struct.pack(">I", 6)
    for name, body in zip((b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC", b"bTRC"), bodies):
        tags.extend(struct.pack(">4sII", name, offset, len(body)))
        offset += len(body)
    data.extend(tags + b"".join(bodies))
    data[:4] = struct.pack(">I", len(data))
    return bytes(data)


def grid(value, alpha):
    premultiplied = int(value * alpha / 255 + 0.5)
    return (premultiplied * 255 + alpha // 2) // alpha if alpha else 0


def canvas_case(kind, hdr=False, depth=None, insert=True):
    floats, unorm = [], []
    for y in range(4):
        for x in range(16):
            a = 0 if x < 2 else (0.25, 0.5, 0.75, 1)[(x + y) % 4]
            alpha = round(a * 255)
            rgb = [40 + x * 9, 70 + y * 30, 190 - x * 6]
            if hdr:
                linear = [(value / 255 / 12.92 if value / 255 <= 0.04045 else
                           ((value / 255 + 0.055) / 1.055) ** 2.4) for value in rgb]
                p3 = [sum(k * value for k, value in zip(row, linear)) for row in (
                      (0.82259287, 0.17753395, 0), (0.0331995, 0.9667835, 0),
                      (0.01708535, 0.07239572, 0.91030147))]
                colors = [rounded(12.92 * value if value <= 0.0031308 else
                          1.055 * value ** (1 / 2.4) - 0.055, 2) for value in p3]
                rgba = colors + [rounded(alpha / 255, 2)]
                if insert and y == 3 and x >= 8:
                    rgba, alpha = [1.5, -0.25, 0.375, 1], 255
                if x < 2:
                    rgba = [0, 0, 0, 0]
                floats.extend(rgba)
                unorm.extend([grid(round(min(1, max(0, value)) * 255), alpha) for value in rgba[:3]] + [alpha])
            else:
                colors = [grid(value, alpha) for value in rgb]
                unorm.extend(colors + [alpha])
                floats.extend([int(value * alpha / 255 + 0.5) / alpha if alpha else 0 for value in rgb]
                              + [alpha / 255])
    formats = {}
    for format_name, size in (("rgba-unorm8", 1), ("rgba-float16", 2), ("rgba-float32", 4)):
        first = image(unorm if size == 1 else floats, size)
        crop = first["bytes"][64 * size + 12 * size:64 * size + 44 * size]
        crop += first["bytes"][128 * size + 12 * size:128 * size + 44 * size]
        formats[format_name] = {"status": "executed", "expectedType": first["arrayType"],
                               "first": first, "repeated": copy.deepcopy(first),
                               "crop": {"width": 8, "height": 2, "arrayType": first["arrayType"], "bytes": crop}}
    depth = depth or (16 if hdr else 8)
    normalized = [min(1, max(0, value)) for value in floats] if hdr else [value / 255 for value in unorm]
    integers = [quantize_unorm(value, (1 << depth) - 1) for value in normalized]
    encoded = png(integers, depth, p3=hdr)
    case = {"canvas": kind, "executed": True, "requestedHdr": hdr, "colorSpace": "display-p3" if hdr else "srgb",
            "contextAttributes": {"colorSpace": "display-p3" if hdr else "srgb", "colorType": "float16" if hdr else "unorm8"},
            "formats": formats, "png": {"type": "image/png", "bytes": encoded},
            "decodedContextAttributes": {"colorSpace": "display-p3" if hdr else "srgb", "colorType": "float16" if hdr else "unorm8"},
            "decodedPNG": image(unorm)}
    if kind == "html":
        case["dataURL"] = {"bytes": encoded.copy()}
    if hdr and insert:
        case["hdrInput"] = {"x": 8, "y": 3, "width": 8, "height": 1, "expectedUnpremultiplied": [1.5, -0.25, 0.375, 1]}
        case["decodedHdrCrop"] = image([1, 0, 0.37646484375, 1] * 8, 2, 8, 1)
    return case


def canvas(document=True, hdr=False, depth=None):
    return {"kind": "cm-canvas-readback-v2", "cases": [canvas_case(kind, hdr, depth)
            for kind in (("html", "offscreen") if document else ("offscreen",))]}


def analysis(mode):
    times = [0.0 if mode == "silence" else 0.125 if mode == "constant" else
             rounded(1 - 4 * abs(((1920 + index) * 997 / 44100) % 1 - 0.5), 4) for index in range(128)]
    windowed = [rounded(value * rounded(0.42 - 0.5 * math.cos(2 * math.pi * index / 128)
                + 0.08 * math.cos(4 * math.pi * index / 128), 4), 4) for index, value in enumerate(times)]
    spectrum = [abs(sum(value * cmath.exp(-2j * math.pi * index * k / 128)
                for index, value in enumerate(windowed))) / 128 for k in range(64)]
    frequencies = [rounded(20 * math.log10(value), 4) if value else -math.inf for value in spectrum]
    def packed(values):
        return list(struct.pack("<" + "f" * len(values), *values))
    values = {"time": packed(times + [12345] * 5), "frequency": packed(frequencies + [12345] * 5),
              "byteTime": [int(min(255, max(0, rounded(128 * rounded(value + 1, 4), 4)))) for value in times] + [165] * 5,
              "byteFrequency": [0 if value == -math.inf else int(min(255, max(0, 255 * (value + 100) * (1 / 70))))
                                for value in frequencies] + [165] * 5}
    return {"fftSize": 128, "frequencyBinCount": 64, "minDecibels": -100, "maxDecibels": -30,
            "smoothing": 0, "first": values, "repeated": copy.deepcopy(values)}


def audio(document=True):
    if not document:
        return {"kind": "cm-audio-readback-v2", "offline": {"status": "not_exposed"}, "realtime": {"status": "not_exposed"}}
    samples = [rounded(0.125 * (1 - 4 * abs((index * 997 / 44100) % 1 - 0.5)), 4) for index in range(4096)]
    raw = struct.pack("<" + "f" * 4096, *samples)
    return {"kind": "cm-audio-readback-v2", "offline": {"status": "executed", "sampleRate": 44100,
            "length": 4096, "analysis": analysis("triangle"), "rendered": {"sha256": hashlib.sha256(raw).hexdigest(),
            "prefix": list(raw[:512]), "channelCopy": list(raw[:512])}}, "realtime": {"status": "executed",
            "state": "suspended", "source": "constant-0.125-muted-after-analyser", "framesAdvanced": True,
            "sampleRate": 44100, "analysis": analysis("constant"), "silenceAnalysis": analysis("silence")}}


class ReadbackTests(unittest.TestCase):
    def test_standard_alpha_float_formats_png_filters_and_16_bit_encoding(self):
        for document in (False, True):
            for depth in (8, 16):
                with self.subTest(document=document, depth=depth):
                    checked = validate_canvas(canvas(document, depth=depth), document)
                    self.assertEqual(checked["status"], "executed")
        values = canvas_case("html")["formats"]["rgba-unorm8"]["first"]["bytes"]
        self.assertEqual(png_pixels(png(values, filters=(3, 3, 3, 3)))["bytes"], bytes(values))

    def test_actual_hdr_backing_extended_values_and_legal_clipped_png_8_or_16(self):
        for depth in (8, 16):
            result = validate_canvas(canvas(hdr=True, depth=depth), True, hdr=True)
            self.assertEqual(result["status"], "executed")
            self.assertEqual(result["coverage"]["html.hdr"], "actual_p3_f16_extended_imagedata")

    def test_p3_icc_is_independently_checked_and_srgb_is_not_substituted(self):
        case = canvas_case("html", True)
        integers = png_pixels(case["png"]["bytes"], "display-p3")["components"]
        actual = png(integers, 16, profile=profile())
        self.assertEqual(png_pixels(actual, "display-p3")["components"], integers)
        with self.assertRaises(ValueError):
            png_pixels(actual, "srgb")
        corrupt = bytearray(profile()); corrupt[204] ^= 32
        with self.assertRaises(ValueError):
            png_pixels(png(integers, 16, profile=corrupt), "display-p3")

    def test_missing_hdr_or_rejected_context_remains_explicitly_unverified(self):
        value = {"kind": "cm-canvas-readback-v2", "cases": [canvas_case(kind, True, insert=False)
                 for kind in ("html", "offscreen")]}
        self.assertEqual(validate_canvas(value, True, hdr=True)["status"], "not_verified")
        rejected = {"kind": "cm-canvas-readback-v2", "cases": [
            {"canvas": kind, "executed": False, "formats": {}, "error": {"name": "Error", "message": "Canvas 2D unavailable"}}
            for kind in ("html", "offscreen")]}
        self.assertEqual(validate_canvas(rejected, True, hdr=True)["coverage"]["html.hdr"], "not_verified")
        with self.assertRaises(ValueError):
            validate_canvas(rejected, True)

    def test_canvas_missing_format_alpha_crop_color_or_repeat_never_passes(self):
        for failure in ("format", "alpha", "crop", "color", "repeat", "float_alpha", "float_range"):
            value = canvas(); case = value["cases"][0]; item = case["formats"]["rgba-unorm8"]
            if failure == "format": del case["formats"]["rgba-float32"]
            elif failure == "alpha": item["first"]["bytes"][11] ^= 1
            elif failure == "crop": item["crop"]["bytes"][0] ^= 1
            elif failure == "color": item["first"]["bytes"][20] = 255
            elif failure == "repeat": item["repeated"]["bytes"][8] ^= 1
            else:
                observed = case["formats"]["rgba-float16"]["first"]["bytes"]
                observed[22 if failure == "float_alpha" else 16:24 if failure == "float_alpha" else 18] = list(struct.pack("<e", 0.123))
                case["formats"]["rgba-float16"]["repeated"] = copy.deepcopy(case["formats"]["rgba-float16"]["first"])
            if failure in {"alpha", "color"}:
                item["repeated"] = copy.deepcopy(item["first"])
            with self.subTest(failure=failure), self.assertRaises(ValueError):
                validate_canvas(value, True)

    def test_png_crc_truncation_trailing_data_alpha_and_wrong_pixels_never_pass(self):
        for failure in ("crc", "truncated", "trailing", "alpha", "color", "decode"):
            value = canvas(); case = value["cases"][0]; encoded = case["png"]["bytes"]
            if failure == "crc": encoded[-1] ^= 1
            elif failure == "truncated": del encoded[-2:]
            elif failure == "trailing": encoded.append(0)
            elif failure == "decode": case["decodedPNG"]["bytes"][8] ^= 1
            else:
                raw = case["formats"]["rgba-unorm8"]["first"]["bytes"].copy()
                raw[11 if failure == "alpha" else 8] ^= 1
                case["png"]["bytes"] = png(raw)
            with self.subTest(failure=failure), self.assertRaises(ValueError):
                validate_canvas(value, True)

    def test_hdr_color_metadata_backing_range_and_decoder_alpha_are_required(self):
        for failure in ("metadata", "range", "alpha", "encoded_alpha", "clipping", "decode_space", "decode_backing"):
            value = canvas(hdr=True); case = value["cases"][0]
            if failure == "metadata":
                integers = png_pixels(case["png"]["bytes"], "display-p3")["components"]
                case["png"]["bytes"] = png(integers, 16)
            elif failure == "range":
                item = case["formats"]["rgba-float16"]; item["first"]["bytes"][448:450] = list(struct.pack("<e", 1.0))
                item["repeated"] = copy.deepcopy(item["first"])
            elif failure == "alpha": case["decodedPNG"]["bytes"][11] ^= 1
            elif failure in {"encoded_alpha", "clipping"}:
                integers = list(png_pixels(case["png"]["bytes"], "display-p3")["components"])
                integers[227 if failure == "encoded_alpha" else 225] += -1 if failure == "encoded_alpha" else 1
                case["png"]["bytes"] = png(integers, 16, p3=True)
            elif failure == "decode_space": case["decodedContextAttributes"]["colorSpace"] = "srgb"
            else: case["decodedContextAttributes"]["colorType"] = "unorm8"
            with self.subTest(failure=failure), self.assertRaises(ValueError):
                validate_canvas(value, True, hdr=True)

    def test_optional_formats_report_real_unsupported_or_fallback_bytes(self):
        value = canvas()
        for case in value["cases"]:
            case["formats"]["rgba-float32"] = {"status": "unsupported", "error": {"name": "TypeError", "message": "unsupported enum"}}
            fallback = copy.deepcopy(case["formats"]["rgba-unorm8"])
            fallback.update(status="not_exposed", expectedType="Float16Array")
            case["formats"]["rgba-float16"] = fallback
        self.assertEqual(validate_canvas(value, True)["coverage"]["html.rgba-float16"], "not_exposed")
        value["cases"][0]["formats"]["rgba-float16"]["expectedType"] = "Uint8ClampedArray"
        with self.assertRaises(ValueError): validate_canvas(value, True)

    def test_audio_native_signal_spectrum_byte_semantics_and_silence(self):
        result = validate_audio(audio(), True)
        self.assertEqual(len(result["identities"]), 5)
        self.assertIn("realtime.silence", result["coverage"])
        self.assertEqual(validate_audio(audio(False), False)["status"], "not_exposed_in_worker")

    def test_audio_every_float_and_byte_suffix_canary_is_checked(self):
        for field in ("time", "frequency", "byteTime", "byteFrequency"):
            value = analysis("constant")
            value["first"][field][-1] ^= 1
            value["repeated"] = copy.deepcopy(value["first"])
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "destination range"):
                analyse(value, realtime=True)

    def test_audio_conversion_cannot_hide_a_one_byte_frequency_or_time_error(self):
        for field in ("byteFrequency", "byteTime"):
            value = analysis("triangle"); index = 63 if field == "byteFrequency" else 0
            value["first"][field][index] ^= 1
            value["repeated"] = copy.deepcopy(value["first"])
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "samples disagree"):
                analyse(value)

    def test_audio_matching_byte_arrays_do_not_hide_a_wrong_spectrum(self):
        value = analysis("constant")
        value["first"]["frequency"][:4] = list(struct.pack("<f", -60))
        value["first"]["byteFrequency"][0] = int(255 * 40 * (1 / 70))
        value["repeated"] = copy.deepcopy(value["first"])
        with self.assertRaisesRegex(ValueError, "spectrum disagrees"):
            analyse(value, realtime=True)

    def test_silence_requires_exact_zero_negative_infinity_and_native_bytes(self):
        for field in ("time", "frequency", "byteTime", "byteFrequency"):
            value = analysis("silence")
            if field in {"time", "frequency"}:
                value["first"][field][:4] = list(struct.pack("<f", 1e-8 if field == "time" else -120))
            else: value["first"][field][0] ^= 1
            value["repeated"] = copy.deepcopy(value["first"])
            with self.subTest(field=field), self.assertRaises(ValueError):
                analyse(value, silence=True)

    def test_audio_missing_silence_frame_advance_nan_or_channel_copy_is_rejected(self):
        for failure in ("silence", "frames", "nan", "copy"):
            value = audio()
            if failure == "silence": del value["realtime"]["silenceAnalysis"]
            elif failure == "frames": value["realtime"]["framesAdvanced"] = False
            elif failure == "copy": value["offline"]["rendered"]["channelCopy"][0] ^= 1
            else:
                item = value["realtime"]["analysis"]
                item["first"]["time"][:4] = list(struct.pack("<f", math.nan)); item["repeated"] = copy.deepcopy(item["first"])
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate_audio(value, True)

    def test_exact_envelope_and_identity_keep_hdr_status_without_quantized_uniqueness(self):
        value = {"kind": "cm-native-readback-v2", "canvas": canvas(False),
                 "hdrCanvas": canvas(False, True), "audio": audio(False)}
        checked = validate_readback(value, False)
        identity = identity_readback(value, False)
        self.assertEqual(identity["hdrCanvas"]["status"], "executed")
        self.assertEqual(identity["canvas"]["identities"], checked["canvas"]["identities"])
        for failure in ("missing", "extra"):
            changed = copy.deepcopy(value)
            if failure == "missing": del changed["hdrCanvas"]
            else: changed["passed"] = True
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate_readback(changed, False)


if __name__ == "__main__":
    unittest.main()
