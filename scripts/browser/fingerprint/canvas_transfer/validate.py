"""Validate retained native Canvas transfer bytes independently of browser hashes."""

import json
import math
import struct

from . import validate_hdr
from .validate_pixels import (FORMATS, byte_array, compare, control_bytes, converted, crop,
                              decode, digest, drawing, native_alpha_roundtrip, packed, projection_matches, require)

BASE = ("direct", "visibleCrop", "cloneFrame", "structuredCloneFrame", "bitmap:none",
        "bitmap:default", "croppedBitmap", "structuredCloneBitmap")
HDR = ("direct", "bitmap", "transferBitmap", "visibleCrop", "croppedBitmap", "cloneFrame", "structuredCloneFrame")


def bounded(value):
    budget = [300000]
    def visit(item, depth):
        budget[0] -= 1
        require(budget[0] >= 0 and depth <= 18, "Canvas transfer JSON exceeded its node/depth bound")
        if item is None or type(item) in {bool, int}: return
        if type(item) is float: require(math.isfinite(item), "Canvas transfer metadata must be finite")
        elif isinstance(item, str): require(len(item) <= 1024, "Canvas transfer string exceeded its bound")
        elif isinstance(item, list):
            require(len(item) <= 16384, "Canvas transfer array exceeded its bound")
            for child in item: visit(child, depth + 1)
        elif isinstance(item, dict):
            require(len(item) <= 128 and all(isinstance(key, str) and len(key) <= 128 for key in item),
                    "Canvas transfer object exceeded its bound")
            for child in item.values(): visit(child, depth + 1)
        else: raise ValueError("Ordinary bounded Canvas transfer JSON required")
    visit(value, 0)
    require(len(json.dumps(value, separators=(",", ":"), allow_nan=False).encode()) <= 2 * 1024 * 1024,
            "Canvas transfer observation exceeded its dedicated byte bound")


def operation(item, key, coverage, gaps):
    if item is None:
        coverage[key] = "missing"; gaps.append(key + ":missing"); return None
    require(isinstance(item, dict) and isinstance(item.get("status"), str)
            and item["status"] in {"fulfilled", "rejected", "not_exposed", "not_requested"},
            "Explicit actual Canvas transfer operation status required")
    status = item["status"]
    coverage[key] = status
    if status == "rejected":
        require(isinstance(item.get("error"), dict) and isinstance(item["error"].get("name"), str)
                and 0 < len(item["error"]["name"]) <= 80, "Rejected Canvas API needs its actual bounded error")
    if status != "fulfilled":
        gaps.append(key + ":" + status); return None
    require("value" in item and "error" not in item, "Fulfilled Canvas API did not return an actual value")
    return item["value"]


def hdr_input(value, alpha):
    require(isinstance(value, dict) and set(value) == {"type", "colorSpace", "pixelFormat", "width", "height", "before", "after"}
            and value["type"] == "Float16Array" and value["colorSpace"] == "display-p3"
            and value["pixelFormat"] == "rgba-float16" and type(value["width"]) is int and value["width"] == 16
            and type(value["height"]) is int and value["height"] == 8, "Actual extended F16 input metadata is invalid")
    source = []
    for index in range(128):
        source.extend((2 if index % 7 == 0 else ((index * 17 + 29) % 256) / 255,
                       -0.25 if index % 7 == 0 else ((index * 7 + 71) % 256) / 255,
                       ((index * 11 + 131) % 256) / 255,
                       (0, 0.25, 0.5, 0.75, 1)[index % 5] if alpha else 1))
    raw = struct.pack("<512e", *source)
    require(byte_array(value["before"], 1024) == raw and byte_array(value["after"], 1024) == raw,
            "Canvas transfer changed user-provided F16 ImageData or substituted the real HDR fixture")
    return [(0, 0, 0, 0) if rgba[3] == 0 else rgba for rgba in decode(raw, 2)]


def reference(value, alpha, hdr, kind, key, coverage, gaps):
    require(isinstance(value, dict) and value.get("kind") == kind and value.get("alpha") is alpha
            and value.get("requestedHdr") is hdr and type(value.get("width")) is int and value["width"] == 16
            and type(value.get("height")) is int and value["height"] == 8
            and value.get("pixelFormat") == "rgba-unorm8" and isinstance(value.get("colorSpace"), str)
            and value["colorSpace"] in {"srgb", "display-p3"},
            "Actual Canvas reference kind, drawing geometry or pixel format differs")
    attrs = value.get("attributes")
    require(isinstance(attrs, dict) and attrs.get("alpha") is alpha and attrs.get("colorSpace") == value["colorSpace"]
            and isinstance(attrs.get("colorType"), str) and attrs["colorType"] in {"unorm8", "float16"},
            "Actual Canvas context attributes disagree with its pixels")
    require(hdr or value["colorSpace"] == "srgb" and attrs["colorType"] == "unorm8", "Standard Canvas backing was substituted")
    raw = byte_array(value.get("rgba"), 512)
    rgba = decode(raw)
    actual, true_hdr, half_observed = rgba, False, False
    expected = drawing(alpha, value["colorSpace"])
    if hdr:
        half = value.get("float16")
        true_hdr = attrs["colorType"] == "float16" and value["colorSpace"] == "display-p3"
        if not true_hdr:
            gaps.append(key + ":actual_p3_float16_backing_missing")
        if not isinstance(half, dict) or "error" in half:
            gaps.append(key + ":Float16Array_readback_missing"); true_hdr = False
        else:
            require(half.get("width") == 16 and type(half["width"]) is int and half.get("height") == 8
                    and type(half["height"]) is int and half.get("colorSpace") == "display-p3"
                    and isinstance(half.get("pixelFormat"), str) and isinstance(half.get("type"), str)
                    and (half.get("pixelFormat"), half.get("type")) in {
                        ("rgba-float16", "Float16Array"), ("rgba-unorm8", "Uint8ClampedArray")},
                    "Actual HDR backing was replaced with an inconsistent format or array type")
            half_observed = half["type"] == "Float16Array"
            actual = decode(byte_array(half.get("bytes"), 1024 if half_observed else 512), 2 if half_observed else 1)
            if not half_observed:
                gaps.append(key + ":Float16Array_request_returned_unorm8"); true_hdr = False
        supplied = value.get("hdrInput")
        if not isinstance(supplied, dict) or "error" in supplied:
            gaps.append(key + ":real_extended_F16_ImageData_input_missing"); true_hdr = False
        else:
            expected = hdr_input(supplied, alpha)
        if not half_observed and attrs["colorType"] == "float16": actual = expected
    compare(rgba, converted(expected, value["colorSpace"], value["colorSpace"]), tolerance=2 / 255)
    if true_hdr:
        compare(actual, expected, half=True)
        require(any(rgba[3] > 0 and rgba[0] > 1.5 and rgba[1] < -0.1 for rgba in actual),
                "Actual float16 Canvas lost its extended positive/negative RGB range")
        coverage[key + ".hdr"] = "actual_p3_float16_backing_extended_input_and_raw_Float16Array"
    elif hdr: coverage[key + ".hdr"] = "not_verified"
    return {"rgba": rgba, "pixels": actual, "space": value["colorSpace"], "hdr": true_hdr}


def frame(value, source, name, key, coverage, gaps, identities, control=False, hdr_carrier=None):
    require(isinstance(value, dict), "Actual native VideoFrame observation missing")
    cropped = name.endswith("croppedBitmap")
    visible_crop = name.endswith("visibleCrop")
    width, height = (8, 4) if control or cropped else (16, 8)
    visible = {"x": 4, "y": 2, "width": 8, "height": 4} if visible_crop else {"x": 0, "y": 0, "width": width, "height": height}
    require(all(type(value.get(field)) is int and value[field] == expected for field, expected in (
        ("codedWidth", width), ("codedHeight", height), ("displayWidth", visible["width"]), ("displayHeight", visible["height"])))
        and value.get("visibleRect") == visible and all(type(child) is int for child in value["visibleRect"].values()),
        "Actual native VideoFrame coded/visible/display geometry differs from the source crop")
    require(type(value.get("timestamp")) is int and (0 <= value["timestamp"] < 2**53 if name == "captureStream"
            else value["timestamp"] == (701 if name == "userBuffer" else 700))
            and (value.get("duration") is None or type(value["duration"]) is int and 0 <= value["duration"] <= 1000000000),
            "Actual native VideoFrame timestamp/duration was lost or substituted")
    expected_color = {"primaries": "smpte432" if source["space"] == "display-p3" else "bt709",
                      "transfer": "iec61966-2-1", "matrix": "rgb", "fullRange": True}
    require(value.get("colorSpace") == expected_color and value["colorSpace"].get("fullRange") is True,
            "Native VideoFrame color metadata does not describe the true Canvas color space")
    sx, sy, cw, ch = (4, 2, 8, 4) if cropped or visible_crop else (0, 0, width, height)
    source_width = 8 if control else 16
    expected = crop(source["pixels"], source_width, sx, sy, cw, ch)
    mask_reference = crop(source["rgba"], source_width, sx, sy, cw, ch)
    results = {}
    native_format = value.get("format")
    require("format" in value and (native_format is None or isinstance(native_format, str)),
            "Actual VideoFrame format observation is missing or invalid")
    for field, fmt, target_space in (("native", native_format, source["space"]), ("rgba", "RGBA", "srgb"), ("p3", "RGBA", "display-p3")):
        if field == "native" and source["hdr"] and native_format is None:
            validate_hdr.standard_native_rejection(value.get("native"))
            coverage[key + ".native"] = "standard_not_exposed_F16_copyTo"
            continue
        observation = operation(value.get(field), key + "." + field, coverage, gaps)
        if observation is None: continue
        if not isinstance(fmt, str) or fmt not in FORMATS:
            coverage[key + "." + field] = "not_verified_native_format"; gaps.append(key + ":native_format_not_independently_decoded"); continue
        decoded = packed(observation, cw, ch, fmt)
        target = converted(expected, source["space"], target_space, clip=decoded["size"] == 1)
        compare(decoded["pixels"], target, half=decoded["size"] == 2)
        mode = "independently_decoded_and_compared"
        if control and field in {"native", "rgba"}:
            control_expected = control_bytes()
            mode = "byte_exact_unmarked_input"
            if name == "imageDataBuffer" and field == "rgba" and native_format == "BGRA":
                control_expected = native_alpha_roundtrip(control_expected)
                mode = "exact_native_bgra_to_rgba_alpha_quantization"
            require(decoded["size"] == 1 and decoded["canonical"] == control_expected,
                    "An unmarked user/ImageData buffer was modified by Canvas fingerprint protection")
        elif not control:
            projection_matches(decoded, mask_reference)
            identities[key + "." + field] = digest(decoded["canonical"])
        coverage[key + "." + field] = mode
        results[field] = decoded
    if source["hdr"] and native_format not in {None, "RGBAF16"}:
        gaps.append(key + ":native_F16_frame_missing")
    if source["hdr"] and native_format is None:
        actual = operation(value.get("hdrCanvas"), key + ".hdrCanvas", coverage, gaps)
        if actual is not None and hdr_carrier is not None:
            decoded = validate_hdr.frame_output(actual, expected, cw, ch, hdr_carrier)
            results["hdrCanvas"] = decoded
            identities[key + ".hdrCanvas"] = digest(decoded["canonical"])
            coverage[key + ".hdrCanvas"] = "actual_standard_F16_frame_colors_alpha_precision_and_destination_projection"
    if not control and source["space"] == "srgb" and "native" in results and "rgba" in results and results["native"]["size"] == 1:
        require(results["native"]["canonical"] == results["rgba"]["canonical"], "Native and explicit sRGB readback changed the same Canvas pixels")
    cropped_read = operation(value.get("crop"), key + ".crop", coverage, gaps)
    if cropped_read is not None:
        decoded = packed(cropped_read, 4, 2, "RGBA")
        source_crop = crop(expected, cw, 2, 1, 4, 2)
        compare(decoded["pixels"], converted(source_crop, source["space"], "srgb"))
        require("rgba" in results and decoded["pixels"] == crop(results["rgba"]["pixels"], cw, 2, 1, 4, 2),
                "Actual VideoFrame copyTo crop lost its coded source origin or privacy projection")
        if not control:
            projection_matches(decoded, crop(mask_reference, cw, 2, 1, 4, 2))
            identities[key + ".crop"] = digest(decoded["canonical"])
        coverage[key + ".crop"] = "exact_full_readback_crop"
        results["crop"] = decoded
    return results


def cases_for(realm):
    kinds = ("html", "offscreen") if realm == "window" else ("offscreen",)
    cases = [f"{kind}:{alpha}:{suffix}" for kind in kinds for alpha in ("opaque", "alpha")
             for suffix in (*BASE, *(("transferBitmap",) if kind == "offscreen" else ()))]
    cases += [f"hdr:{alpha}:{suffix}" for alpha in ("opaque", "alpha") for suffix in HDR]
    return cases + ["userBuffer", "imageDataBuffer", "captureStream"]


def validate_realm(value, prefix, coverage, gaps, identities, incoming=None):
    require(isinstance(value, dict) and value.get("kind") == "cm-canvas-transfer-v1"
            and type(value.get("version")) is int and value["version"] == 1
            and isinstance(value.get("realm"), str) and value["realm"] in {"window", "worker"},
            "Actual versioned native transfer probe missing")
    if value.get("status") != "executed":
        require(isinstance(value.get("status"), str) and value["status"] in {"error", "not_exposed"},
                "Explicit actual Canvas transfer execution status required")
        gaps.append(prefix + ":" + value["status"]); return {}
    require("error" not in value and isinstance(value.get("cases"), dict), "Canvas transfer probe did not execute cleanly")
    realm, rows, completed = value["realm"], value["cases"], {}
    carrier = operation(value.get("hdrDestinationCarrier"), prefix + "hdrDestinationCarrier", coverage, gaps)
    if carrier is not None:
        carrier = validate_hdr.destination_carrier(carrier)
        coverage[prefix + "hdrDestinationCarrier"] = "known_input_exact_F16_destination_domain_not_upstream_marker_proof"
    expected = cases_for(realm)
    if incoming is not None: expected += ["inboundBitmap", "inboundFrame", "inboundCanvas", "inboundHdrBitmap", "inboundHdrFrame"]
    require(set(rows) <= set(expected) | {"offscreen:true", "offscreen:false"}, "Unknown Canvas transfer case was substituted")
    for name in expected:
        key = prefix + name
        if name == "captureStream" and realm == "worker":
            require(rows.get(name) == {"status": "not_exposed"}, "Worker captureStream must declare that its HTML path is unavailable")
            coverage[key] = "not_applicable_in_worker"; continue
        actual = operation(rows.get(name), key, coverage, gaps)
        if actual is None: continue
        is_control = name in {"userBuffer", "imageDataBuffer"}
        if is_control:
            require(isinstance(actual, dict) and byte_array(actual.get("original"), 128) == control_bytes(), "Unmarked buffer control input was changed")
            pixels = decode(control_bytes())
            ref = {"rgba": pixels, "pixels": pixels, "space": "srgb", "hdr": False}
            current = actual.get("frame")
        elif name.startswith("inbound") and name != "inboundCanvas":
            ref = incoming["hdr" if name.startswith("inboundHdr") else "standard"]
            current = actual
        else:
            require(isinstance(actual, dict), "Actual Canvas transfer source/frame pair missing")
            hdr = name.startswith("hdr:")
            alpha = name == "captureStream" or name == "inboundCanvas" or ":alpha:" in name
            kind = "transferredOffscreen" if name == "inboundCanvas" else "offscreen" if hdr else name.split(":")[0]
            if name == "captureStream": kind = "html"
            ref = reference(actual.get("reference"), alpha, hdr, kind, key, coverage, gaps)
            current = actual.get("frame")
        completed[name] = frame(current, ref, name, key, coverage, gaps, identities, is_control, carrier)
        coverage[key] = "executed_raw_pixels"
    for alpha in ("opaque", "alpha"):
        for base in ("offscreen:" + alpha, "hdr:" + alpha, *(('html:' + alpha,) if realm == "window" else ())):
            direct = completed.get(base + ":direct", {})
            for suffix in ("cloneFrame", "structuredCloneFrame", "structuredCloneBitmap", "bitmap:none", "bitmap:default", "bitmap", "transferBitmap"):
                current = completed.get(base + ":" + suffix, {})
                for fmt in set(direct) & set(current):
                    if base.startswith("hdr:") and suffix not in {"cloneFrame", "structuredCloneFrame"}: continue
                    require(direct[fmt]["canonical"] == current[fmt]["canonical"], "Native clone/bitmap transfer changed the same Canvas projection")
            for suffix in ("visibleCrop", "croppedBitmap"):
                current = completed.get(base + ":" + suffix, {})
                if "hdrCanvas" in direct and "hdrCanvas" in current:
                    validate_hdr.cropped_output(direct["hdrCanvas"], current["hdrCanvas"])
                for fmt in {"rgba", "p3"} & direct.keys() & current.keys():
                    if base.startswith("hdr:") and suffix == "croppedBitmap": continue
                    require(current[fmt]["pixels"] == crop(direct[fmt]["pixels"], 16, 4, 2, 8, 4),
                            "Canvas/ImageBitmap crop no longer matches the original source coordinates")
    return completed


def validate(value):
    bounded(value)
    require(isinstance(value, dict) and value.get("realm") == "window", "Native Main/iframe/OOP transfer observation must be a Window probe")
    coverage, gaps, identities = {}, [], {}
    window = validate_realm(value, "window.", coverage, gaps, identities)
    worker_value = operation(value.get("worker"), "worker", coverage, gaps)
    if worker_value is not None:
        require(isinstance(worker_value, dict) and worker_value.get("realm") == "worker", "Worker transfer was replaced by another Window observation")
        standard = reference(value.get("workerInputs"), True, False, "offscreen", "workerInputs", coverage, gaps)
        hdr = reference(value.get("workerInputsHdr"), True, True, "offscreen", "workerInputsHdr", coverage, gaps)
        worker = validate_realm(worker_value, "worker.", coverage, gaps, identities, {"standard": standard, "hdr": hdr})
        require(worker_value.get("security") == {"status": "not_requested"}, "Worker taint cannot claim an unexecuted HTML security path")
        coverage["worker.tainted_security"] = "not_applicable_in_worker"
        for name, local in (("inboundBitmap", "offscreen:alpha:direct"), ("inboundFrame", "offscreen:alpha:direct"),
                            ("inboundCanvas", "offscreen:alpha:direct"), ("inboundHdrFrame", "hdr:alpha:direct")):
            for fmt in set(worker.get(name, {})) & set(window.get(local, {})):
                require(worker[name][fmt]["canonical"] == window[local][fmt]["canonical"],
                        "True Worker input transfer no longer matches its original native Canvas frame")
        for name in set(window) & set(worker):
            for fmt in set(window[name]) & set(worker[name]):
                require(window[name][fmt]["canonical"] == worker[name][fmt]["canonical"], "Actual Window/Worker transfer pixels disagree")
        state = value.get("transferredState")
        require(isinstance(state, dict) and all(type(state.get(key)) is int and state[key] == 0 for key in
                ("bitmapWidth", "frameWidth", "hdrBitmapWidth", "hdrFrameWidth")),
                "Transferred native bitmap/frame did not actually detach in its sender")
    security = operation(value.get("security"), "tainted_security", coverage, gaps)
    if security is not None:
        require(isinstance(security, dict) and set(security) == {"reads", "frame", "capture"}, "Actual tainted operations are missing")
        for name, item in security.items():
            require(isinstance(item, dict) and item.get("status") == "rejected" and isinstance(item.get("error"), dict)
                    and item["error"].get("name") == "SecurityError", "Tainted Canvas escaped its native origin-clean security check")
            coverage["tainted_security." + name] = "actual_SecurityError"
    return {"ready": not gaps, "coverage": coverage, "gaps": gaps, "identities": identities,
            "standard_common": ["unmarked native bytes and userBuffer exact bytes",
                                "ImageData BGRA-to-RGBA pinned native alpha quantization",
                                "F16 copyTo is not exposed; F16 Canvas output requires existing RGBA/P3 upstream checks",
                                "pixel formats and capabilities", "timestamps", "tainted SecurityError"]}


def identity_domains(value):
    result = validate(value)
    require(result["ready"], "Incomplete Canvas transfer coverage cannot supply complete identity domains")
    return result["identities"]
