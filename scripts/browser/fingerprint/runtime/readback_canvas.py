"""Independently check owned Canvas bytes, PNG filters, alpha and native precision."""

import hashlib
import math
import struct
import zlib
from .canvas_precision import bitmap_half_values, expected_alphas, fixture_byte, unorm

FORMATS = {"rgba-unorm8": ("Uint8ClampedArray", 1),
           "rgba-float16": ("Float16Array", 2), "rgba-float32": ("Float32Array", 4)}
P3 = ((0.515102, 0.291965, 0.157153), (0.241182, 0.692236, 0.0665819),
      (-0.00104941, 0.0418818, 0.784378))
SRGB = ((0x6FA2 / 65536, 0x6299 / 65536, 0x24A0 / 65536),
        (0x38F5 / 65536, 0xB785 / 65536, 0x0F84 / 65536),
        (0x0390 / 65536, 0x18DA / 65536, 0xB6CF / 65536))


def require(value, reason):
    if not value:
        raise ValueError(reason)


def byte_array(value, maximum=16384):
    require(isinstance(value, list) and 0 < len(value) <= maximum
            and all(type(item) is int and 0 <= item <= 255 for item in value),
            "Invalid bounded actual pixel bytes")
    return bytes(value)


def inflate(data, limit):
    try:
        decoder = zlib.decompressobj()
        result = decoder.decompress(data, limit + 1)
        require(len(result) <= limit and decoder.eof and not decoder.unused_data
                and not decoder.unconsumed_tail, "Invalid bounded PNG decompression")
        return result
    except zlib.error as error:
        raise ValueError("Invalid PNG compressed stream") from error


def icc_matches(data, color_space):
    require(132 <= len(data) <= 65536 and int.from_bytes(data[:4], "big") == len(data)
            and data[16:24] == b"RGB XYZ " and data[36:40] == b"acsp", "Invalid PNG ICC profile")
    count = int.from_bytes(data[128:132], "big")
    require(count <= 128 and 132 + count * 12 <= len(data), "Invalid ICC tag inventory")
    tags = {}
    for index in range(count):
        name, start, size = struct.unpack_from(">4sII", data, 132 + index * 12)
        require(name not in tags and start >= 132 + count * 12 and size >= 8
                and start + size <= len(data), "Invalid ICC tag bounds")
        tags[name] = data[start:start + size]
    matrix = P3 if color_space == "display-p3" else SRGB
    for column, name in enumerate((b"rXYZ", b"gXYZ", b"bXYZ")):
        body = tags.get(name, b"")
        require(len(body) >= 20 and body[:4] == b"XYZ ", "Missing PNG RGB colorimetry")
        observed = [value / 65536 for value in struct.unpack_from(">iii", body, 8)]
        require(all(abs(observed[row] - matrix[row][column]) <= 4 / 65536 for row in range(3)),
                "PNG colorimetry disagrees with its Canvas colorspace")
    for name in (b"rTRC", b"gTRC", b"bTRC"):
        body = tags.get(name, b"")
        require(len(body) >= 12 and body[:4] == b"para", "Missing PNG parametric transfer curve")
        function = int.from_bytes(body[8:10], "big")
        count = {3: 5, 4: 7}.get(function)
        require(count is not None and len(body) >= 12 + count * 4, "Unsupported PNG transfer curve")
        values = [value / 65536 for value in struct.unpack_from(">" + "i" * count, body, 12)]
        expected = [2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045, 0, 0][:count]
        require(all(abs(a - b) <= 4 / 65536 for a, b in zip(values, expected)),
                "PNG transfer curve disagrees with sRGB/P3 encoding")


def png_pixels(value, color_space="srgb"):
    data = byte_array(value)
    require(data[:8] == b"\x89PNG\r\n\x1a\n", "Actual PNG signature missing")
    cursor, compressed, header, ended, idat_ended = 8, bytearray(), None, False, False
    metadata = {}
    for _ in range(128):
        require(cursor + 12 <= len(data), "Truncated owned PNG")
        size = int.from_bytes(data[cursor:cursor + 4], "big")
        kind = data[cursor + 4:cursor + 8]
        require(all(65 <= item <= 90 or 97 <= item <= 122 for item in kind)
                and 65 <= kind[2] <= 90, "Invalid PNG chunk type")
        require(size <= 16384 and cursor + size + 12 <= len(data), "Oversized PNG chunk")
        body = data[cursor + 8:cursor + 8 + size]
        crc = int.from_bytes(data[cursor + 8 + size:cursor + 12 + size], "big")
        require(zlib.crc32(kind + body) == crc, "PNG CRC mismatch")
        require(header is not None or kind == b"IHDR", "PNG header must be first")
        if kind == b"IHDR":
            require(header is None and cursor == 8 and size == 13, "Invalid PNG header")
            header = struct.unpack(">IIBBBBB", body)
            require(header[:2] == (16, 4) and header[2] in (8, 16)
                    and header[3:] == (6, 0, 0, 0), "Owned PNG geometry or format changed")
        elif kind == b"IDAT":
            require(not idat_ended, "Nonconsecutive PNG data chunks")
            compressed.extend(body)
        elif kind == b"IEND":
            require(size == 0, "Invalid PNG end chunk")
            ended = True
        else:
            if compressed:
                idat_ended = True
            require(kind[:1].islower() or kind == b"PLTE", "Unknown critical PNG chunk")
            if kind == b"PLTE":
                require(not compressed and 0 < size <= 768 and size % 3 == 0, "Invalid PNG palette hint")
            if kind in (b"iCCP", b"cICP", b"sRGB"):
                require(kind not in metadata and not compressed, "Invalid PNG color metadata order")
                metadata[kind] = body
        cursor += size + 12
        if ended:
            break
    require(ended and cursor == len(data) and compressed, "Incomplete owned PNG")
    require(not (b"iCCP" in metadata and b"sRGB" in metadata), "Conflicting PNG color declarations")
    if b"iCCP" in metadata:
        body = metadata[b"iCCP"]
        terminator = body.find(b"\0")
        require(1 <= terminator <= 79 and body[terminator + 1:terminator + 2] == b"\0",
                "Invalid PNG ICC compression")
        icc_matches(inflate(body[terminator + 2:], 65536), color_space)
    if b"cICP" in metadata:
        require(metadata[b"cICP"] == bytes((12 if color_space == "display-p3" else 1, 13, 0, 1)),
                "PNG cICP colorspace disagrees")
    if b"sRGB" in metadata:
        require(color_space == "srgb" and len(metadata[b"sRGB"]) == 1
                and metadata[b"sRGB"][0] <= 3, "Invalid PNG sRGB declaration")
    require(color_space != "display-p3" or b"iCCP" in metadata or b"cICP" in metadata,
            "P3 PNG requires actual matching color metadata")
    depth, stride, step = header[2], 16 * 4 * (header[2] // 8), 4 * (header[2] // 8)
    raw = inflate(bytes(compressed), (stride + 1) * 4)
    require(len(raw) == (stride + 1) * 4, "PNG decoded length disagrees")
    result, prior = bytearray(), bytes(stride)
    for y in range(4):
        mode = raw[y * (stride + 1)]
        row = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        require(mode <= 4, "Unknown PNG filter")
        for x in range(stride):
            left, up, diagonal = row[x - step] if x >= step else 0, prior[x], prior[x - step] if x >= step else 0
            if mode == 4:
                estimate = left + up - diagonal
                predictor = min((left, up, diagonal), key=lambda item: abs(estimate - item))
            else:
                predictor = (0, left, up, (left + up) // 2)[mode]
            row[x] = (row[x] + predictor) & 255
        result.extend(row)
        prior = row
    components = list(result) if depth == 8 else struct.unpack(">" + "H" * 256, result)
    return {"bytes": bytes(result), "depth": depth, "components": components,
            "normalized": [item / ((1 << depth) - 1) for item in components]}


def pixels(value, width, height, array_type):
    require(isinstance(value, dict) and set(value) == {"width", "height", "arrayType", "bytes"}
            and type(value["width"]) is int and type(value["height"]) is int
            and (value["width"], value["height"], value["arrayType"]) == (width, height, array_type),
            "Actual Canvas storage type or geometry disagrees")
    size = {"Uint8ClampedArray": 1, "Float16Array": 2, "Float32Array": 4}[array_type]
    data = byte_array(value["bytes"])
    require(len(data) == width * height * 4 * size, "Canvas pixel buffer size disagrees")
    return data, size


def components(raw, size):
    return list(raw) if size == 1 else struct.unpack("<" + ("e" if size == 2 else "f") * (len(raw) // size), raw)


def ulp(value, size):
    if value == 0:
        return 2 ** (-24 if size == 2 else -149)
    return 2 ** max(-24 if size == 2 else -149,
                    math.frexp(abs(value))[1] - 1 - (10 if size == 2 else 23))


def format_pixels(case, backing, inserted, coverage, identities):
    require(isinstance(case.get("formats"), dict) and set(case["formats"]) == set(FORMATS),
            "Every Canvas format needs explicit coverage")
    observed = {}
    for name, (array_type, size) in FORMATS.items():
        item, domain = case["formats"][name], case["canvas"] + "." + name
        require(isinstance(item, dict), "Invalid Canvas format observation")
        status = item.get("status")
        coverage[domain] = status
        require(status in {"executed", "not_exposed", "unsupported"}, "Canvas format execution failed")
        if status == "unsupported":
            require(set(item) == {"status", "error"} and isinstance(item["error"], dict)
                    and item["error"].get("name") in {"TypeError", "NotSupportedError"},
                    "Canvas unsupported status lacks an actual API error")
            require(name != "rgba-unorm8", "Canvas unorm8 must execute")
            continue
        require(set(item) == {"status", "expectedType", "first", "repeated", "crop"}
                and item["expectedType"] == array_type, "Incomplete actual Canvas format evidence")
        actual_type = item["first"].get("arrayType") if isinstance(item["first"], dict) else None
        if status == "not_exposed":
            require(name != "rgba-unorm8" and actual_type == "Uint8ClampedArray",
                    "An exposed Canvas format was marked unavailable")
        else:
            require(actual_type == array_type, "Canvas format storage was substituted")
        raw, actual_size = pixels(item["first"], 16, 4, actual_type)
        repeated, _ = pixels(item["repeated"], 16, 4, actual_type)
        crop, _ = pixels(item["crop"], 8, 2, actual_type)
        stride = 16 * 4 * actual_size
        require(raw == repeated, "Repeated Canvas readback changed")
        require(crop == b"".join(raw[y * stride + 12 * actual_size:y * stride + 44 * actual_size]
                                     for y in (1, 2)), "Canvas crop and full-image coordinates disagree")
        values = components(raw, actual_size)
        require(all(math.isfinite(item) for item in values), "Nonfinite owned Canvas pixels")
        for y in range(4):
            for x in range(16):
                rgba = values[(y * 16 + x) * 4:(y * 16 + x + 1) * 4]
                require(rgba[3] in expected_alphas(x, y, backing, actual_size, inserted),
                        "Canvas privacy processing changed alpha")
                if x < 2:
                    require(all(item == 0 for item in rgba), "Transparent pixels were changed")
                elif actual_size == 1 and case["colorSpace"] == "srgb" and not inserted:
                    rgb = (40 + x * 9, 70 + y * 30, 190 - x * 6)
                    require(all(abs(round(a * rgba[3] / 255) - round(b * rgba[3] / 255)) <= 2
                                for a, b in zip(rgba[:3], rgb)), "Canvas pixels disagree with the owned drawing")
        if status == "executed":
            observed[name] = (raw, values, size)
            identities[domain] = hashlib.sha256(raw).hexdigest()
    require("rgba-unorm8" in observed, "Canvas unorm8 must execute")
    if "rgba-float16" in observed and "rgba-float32" in observed:
        for index, (a, b) in enumerate(zip(observed["rgba-float16"][1], observed["rgba-float32"][1])):
            require(abs(a - b) <= 2 * ulp(a, 2) + ulp(b, 4), "Canvas float formats disagree beyond native precision")
            if backing == "float16" and index % 4 == 3:
                require(a == b, "Stored float16 alpha changed across native readback formats")
    base = observed["rgba-unorm8"][1]
    for name in ("rgba-float16", "rgba-float32"):
        if name in observed:
            for index, value in enumerate(observed[name][1]):
                if index % 4 != 3:
                    alpha = base[index // 4 * 4 + 3]
                    require(abs(base[index] * alpha / 255 - min(1, max(0, value)) * alpha)
                            <= 2 + 2 * ulp(value, observed[name][2]) * alpha,
                            "Canvas unorm8/float premultiplied colors disagree")
    return observed


def validate_canvas(value, document_realm, hdr=False):
    require(isinstance(value, dict) and set(value) == {"kind", "cases"}
            and value["kind"] == "cm-canvas-readback-v2", "Explicit Canvas readback v2 evidence is required")
    cases, expected = value["cases"], ["html", "offscreen"] if document_realm else ["offscreen"]
    require(isinstance(cases, list) and all(isinstance(item, dict) for item in cases)
            and [item.get("canvas") for item in cases] == expected, "Actual HTML/Offscreen Canvas coverage is missing")
    identities, coverage, missing = {}, {}, {}
    for case in cases:
        name = case["canvas"]
        if hdr and (case.get("executed") is not True or "error" in case):
            require(isinstance(case.get("error"), dict) and isinstance(case["error"].get("name"), str)
                    and isinstance(case["error"].get("message"), str), "Missing actual HDR context error")
            missing[name] = "hdr_probe_failed_or_context_rejected"
            coverage[name + ".hdr"] = "not_verified"
            continue
        require(case.get("executed") is True and "error" not in case, "Canvas readback probe failed")
        require(case.get("requestedHdr") is hdr and case.get("colorSpace") in {"srgb", "display-p3"}
                and isinstance(case.get("contextAttributes"), dict)
                and case["contextAttributes"].get("colorSpace") == case["colorSpace"],
                "Actual Canvas context and requested probe mode disagree")
        require(hdr or case["colorSpace"] == "srgb", "Standard Canvas fixture must use sRGB")
        backing = case["contextAttributes"].get("colorType", "unorm8")
        require(backing in {"unorm8", "float16"}, "Unexpected actual Canvas backing format")
        inserted = "hdrInput" in case
        if inserted:
            require(hdr and backing == "float16" and case["hdrInput"] == {
                "x": 8, "y": 3, "width": 8, "height": 1,
                "expectedUnpremultiplied": [1.5, -0.25, 0.375, 1]}, "Actual extended HDR drawing region disagrees")
        observed = format_pixels(case, backing, inserted, coverage, identities)
        if hdr and (backing != "float16" or case["colorSpace"] != "display-p3"
                    or not inserted or "rgba-float16" not in observed):
            missing[name] = "actual_p3_float16_backing_and_extended_imagedata_required"
        if inserted and "rgba-float16" in observed:
            for format_name in ("rgba-float16", "rgba-float32"):
                if format_name not in observed:
                    continue
                raw, _, size = observed[format_name]
                code = "H" if size == 2 else "I"
                integers = struct.unpack("<" + code * 256, raw)
                source = struct.unpack("<" + code * 4, struct.pack("<" + ("e" if size == 2 else "f") * 4,
                                                                  1.5, -0.25, 0.375, 1))
                require(all((integers[index] & ~1) == (source[index % 4] & ~1)
                            for index in range((3 * 16 + 8) * 4, 256)), "Extended HDR values lost range or native precision")
        require(case.get("png", {}).get("type") == "image/png", "Actual PNG Blob type missing")
        encoded = png_pixels(case["png"].get("bytes"), case["colorSpace"])
        base = observed["rgba-unorm8"][0]
        reference = observed.get("rgba-float16", observed.get("rgba-float32", observed["rgba-unorm8"]))
        maximum = (1 << encoded["depth"]) - 1
        for index in range(3, 256, 4):
            if backing == "float16":
                alpha = observed.get("rgba-float32", reference)[1][index]
            else:
                alpha = fixture_byte(index // 4 % 16, index // 64, inserted) / 255
            require(encoded["components"][index] == unorm(alpha, maximum),
                    "PNG encoding changed the actual alpha channel")
            if alpha == 0:
                require(all(item == 0 for item in encoded["components"][index - 3:index + 1]),
                        "PNG encoding changed fully transparent pixels")
        if not hdr:
            require(bytes(round(item * 255) for item in encoded["normalized"]) == base,
                    "PNG actual pixels disagree with getImageData")
        else:
            for index, value in enumerate(reference[1]):
                expected_value = value / 255 if reference[2] == 1 else value
                if reference[2] != 1 and index % 4 != 3 and (value <= 0 or value >= 1):
                    require(encoded["components"][index] == (0 if value <= 0 else maximum),
                            "HDR PNG clipping changed a saturated channel")
                tolerance = (2 / max(1, reference[1][index // 4 * 4 + 3]) if reference[2] == 1
                             else 2 * ulp(expected_value, reference[2])) + 1 / maximum
                require(abs(encoded["normalized"][index] - min(1, max(0, expected_value))) <= tolerance,
                        "HDR PNG pixels disagree beyond clipping and encoder quantization")
        decoded, _ = pixels(case.get("decodedPNG"), 16, 4, "Uint8ClampedArray")
        require(isinstance(case.get("decodedContextAttributes"), dict)
                and case["decodedContextAttributes"].get("colorSpace") == case["colorSpace"],
                "PNG decoding did not use the original Canvas colorspace")
        if not hdr:
            require(decoded == base, "PNG decoding/drawing changed the account fingerprint")
        else:
            for index, value in enumerate(decoded):
                alpha = decoded[index // 4 * 4 + 3]
                if index % 4 == 3:
                    require(value == round(encoded["normalized"][index] * 255),
                            "HDR PNG decoding changed alpha")
                elif alpha == 0:
                    require(value == 0, "HDR PNG decoding changed fully transparent pixels")
                else:
                    require(abs(value * alpha / 255 - encoded["normalized"][index] * alpha)
                            <= 2 + 2 * ulp(encoded["normalized"][index], 2) * alpha,
                            "HDR PNG decoded colors disagree beyond native quantization")
            if inserted:
                require(case["decodedContextAttributes"].get("colorType") == "float16",
                        "HDR PNG decoding did not use actual float16 backing")
                crop, _ = pixels(case.get("decodedHdrCrop"), 8, 1, "Float16Array")
                original_bits = struct.unpack("<" + "H" * 256, observed["rgba-float16"][0])
                for index, value in enumerate(components(crop, 2)):
                    original = encoded["normalized"][(3 * 16 + 8) * 4 + index]
                    expected_alpha = struct.unpack("<e", struct.pack("<e", original))[0]
                    require(value == expected_alpha if index % 4 == 3 else
                            value in bitmap_half_values(original, original_bits[224 + index] & 1),
                            "Decoded HDR PNG crop disagrees with independently decoded bytes")
        if name == "html":
            data_url = png_pixels(case.get("dataURL", {}).get("bytes"), case["colorSpace"])
            require(data_url["depth"] == encoded["depth"] and data_url["bytes"] == encoded["bytes"],
                    "Canvas data URL pixels disagree with Blob")
        identities[name + ".png"] = hashlib.sha256(encoded["bytes"]).hexdigest()
        coverage[name + ".png"] = "independently_decoded_rgba" + str(encoded["depth"])
        if hdr:
            coverage[name + ".hdr"] = "not_verified" if name in missing else "actual_p3_f16_extended_imagedata"
    result = {"status": "not_verified" if missing else "executed", "coverage": coverage, "identities": identities}
    if missing:
        result["unverified"] = missing
    return result
