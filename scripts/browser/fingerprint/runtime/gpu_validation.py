"""Independently check owned GPU bytes, real capability bounds, and exact compute."""

import hashlib
import math
import struct

from .readback_canvas import byte_array, require

MAX_LIMITS = {
    "maxTextureDimension1D": 8192, "maxTextureDimension2D": 8192,
    "maxTextureDimension3D": 2048, "maxTextureArrayLayers": 256,
    "maxBindGroups": 4, "maxBindGroupsPlusVertexBuffers": 24,
    "maxBindingsPerBindGroup": 1000, "maxDynamicUniformBuffersPerPipelineLayout": 8,
    "maxDynamicStorageBuffersPerPipelineLayout": 4, "maxSampledTexturesPerShaderStage": 16,
    "maxSamplersPerShaderStage": 16, "maxStorageBuffersPerShaderStage": 8,
    "maxStorageTexturesPerShaderStage": 4, "maxUniformBuffersPerShaderStage": 12,
    "maxUniformBufferBindingSize": 65536, "maxStorageBufferBindingSize": 134217728,
    "maxVertexBuffers": 8, "maxBufferSize": 268435456, "maxVertexAttributes": 16,
    "maxVertexBufferArrayStride": 2048, "maxInterStageShaderVariables": 16,
    "maxColorAttachments": 8, "maxColorAttachmentBytesPerSample": 32,
    "maxComputeWorkgroupStorageSize": 16384, "maxComputeInvocationsPerWorkgroup": 256,
    "maxComputeWorkgroupSizeX": 256, "maxComputeWorkgroupSizeY": 256,
    "maxComputeWorkgroupSizeZ": 64, "maxComputeWorkgroupsPerDimension": 65535,
    "maxStorageBuffersInFragmentStage": 8, "maxStorageTexturesInFragmentStage": 4,
    "maxStorageBuffersInVertexStage": 8, "maxStorageTexturesInVertexStage": 4,
    "maxImmediateSize": 64,
}
ALIGNMENT_LIMITS = {"minUniformBufferOffsetAlignment": 256, "minStorageBufferOffsetAlignment": 256}
STANDARD_FEATURES = frozenset("""core-features-and-limits depth-clip-control depth32float-stencil8
texture-compression-bc texture-compression-bc-sliced-3d texture-compression-etc2
texture-compression-astc texture-compression-astc-sliced-3d timestamp-query indirect-first-instance
shader-f16 rg11b10ufloat-renderable bgra8unorm-storage float32-filterable float32-blendable
clip-distances dual-source-blending subgroups texture-component-swizzle texture-formats-tier1
texture-formats-tier2 primitive-index subgroup-size-control atomic-vec2u-min-max""".split())
HIDDEN_FEATURES = (
    "chromium-experimental-sampling-resource-table",
    "chromium-experimental-timestamp-query-inside-passes",
    "chromium-experimental-multi-draw-indirect", "chromium-experimental-subgroup-matrix",
    "texture-compression-unaligned",
)
FORMATS = {
    "rgb565": (0x1907, 0x8363, "H", (0x6418,) * 4, True),
    "rgba4": (0x1908, 0x8033, "H", (0x47b8,) * 4, True),
    "rgb5a1": (0x1908, 0x8034, "H", (0x3bbf,) * 4, True),
    "rgb10a2": (0x1908, 0x8368, "I", (0xa0080200,) * 4, False),
    "rgba16f": (0x1908, 0x140b, "H", (0x3400, 0x3800, 0x3a00, 0x3800) * 4, False),
    "r11g11b10f": (0x1907, 0x8c3b, "I", (0x741c0340,) * 4, True),
    "rgba16": (0x1908, 0x1403, "H", (16384, 32768, 49152, 32768) * 4, False),
}
BASE_FORMATS = tuple(FORMATS)[:4]
PACK_STATE = {"alignment": 8, "rowLength": 5, "skipPixels": 1, "skipRows": 1}
STANDARD_COMMON = (
    "RGB565/RGBA4/RGB5_A1/R11G11B10F exact standard quantization",
    "integer/depth/alpha-only framebuffer values and arbitrary compute buffers",
    "real-supported core capability baselines, standard features and subgroup sizes",
    "shader arithmetic and the owned exact u32/f16 compute result",
)


def integer(value, minimum=0, maximum=2**53 - 1):
    return type(value) is int and minimum <= value <= maximum


def flags(value, names):
    require(isinstance(value, dict) and all(value.get(key) is True for key in names), "Actual GPU behavior flags failed")


def layout(name):
    _, _, code, values, _ = FORMATS[name]
    upload = struct.pack("<" + code * len(values), *values)
    pixel_bytes = len(upload) // 4
    row_bytes = math.ceil(5 * pixel_bytes / 8) * 8
    skipped = row_bytes + pixel_bytes
    starts = (16 + skipped, 16 + skipped + row_bytes)
    return upload, pixel_bytes, starts, starts[1] + 2 * pixel_bytes + 16


def color_values(name, actual, upload):
    if FORMATS[name][4]:
        require(actual == upload, "Coarse standard GPU values changed")
        return
    if name == "rgb10a2":
        color_bits = (1 << 0) | (1 << 10) | (1 << 20)
        for before, after in zip(struct.unpack("<4I", upload), struct.unpack("<4I", actual)):
            require((before ^ after) & ~color_bits == 0, "RGB10_A2 changed alpha or high color bits")
        return
    before, after = struct.unpack("<16H", upload), struct.unpack("<16H", actual)
    mask = 3 if name == "rgba16f" else 1
    for index, (source, output) in enumerate(zip(before, after)):
        if index % 4 == 3:
            require(source == output, "GPU privacy processing changed alpha")
        else:
            require((source ^ output) & ~mask == 0, "GPU color projection exceeded low-bit precision")
            if name == "rgba16f":
                original = struct.unpack("<e", struct.pack("<H", source))[0]
                observed = struct.unpack("<e", struct.pack("<H", output))[0]
                ulp = 2 ** (((source >> 10) & 31) - 15 - 10)
                require(math.isfinite(observed) and abs(observed - original) <= 3 * ulp,
                        "Actual GPU float16 value exceeds three native ULPs")


def checked_case(item):
    require(isinstance(item, dict) and isinstance(item.get("name"), str) and item["name"] in FORMATS
            and type(item.get("executed")) is bool and "cleanup_errors" not in item
            and "error" not in item, "Malformed or unclean GPU readback observation")
    name = item["name"]
    upload, pixel_bytes, starts, size = layout(name)
    raw = item.get("raw")
    require(isinstance(raw, dict) and byte_array(raw.get("upload"), 64) == upload,
            "Actual GPU uploaded bytes differ from the owned fixture")
    preferred = (item.get("preferredFormat"), item.get("preferredType"))
    if not item["executed"]:
        if item.get("reason") == "native_framebuffer_unavailable":
            require(name not in BASE_FORMATS and set(raw) == {"upload"}
                    and integer(item.get("uploadError")) and item["uploadError"] in {0, 1280, 1281, 1282}
                    and integer(item.get("status")) and item["status"] in {0x8cd6, 0x8cd7, 0x8cd9, 0x8cdd, 0x8d56},
                    "A required framebuffer or unproven native failure was called unsupported")
        else:
            require(item.get("reason") == "native_read_pair_unavailable"
                    and set(raw) == {"upload", "typed"}
                    and all(integer(value, 1, 65535) for value in preferred)
                    and preferred != FORMATS[name][:2]
                    and integer(item.get("readError")) and item["readError"] in {1280, 1282}
                    and item.get("destination_preserved") is True
                    and byte_array(raw["typed"], 256) == b"\xa5" * size,
                    "Unsupported GPU readback lacks a real error and untouched destination")
        return None
    require(set(raw) == {"upload", "typed", "pbo", "afterInvalid"}
            and all(integer(value, 1, 65535) for value in preferred), "Actual GPU buffer evidence is missing")
    typed, pbo, after = (byte_array(raw[key], 256) for key in ("typed", "pbo", "afterInvalid"))
    require(len(pbo) == size and typed == pbo == after, "Actual typed/PBO or invalid-offset bytes disagree")
    flags(item, ("typed_matches_pbo", "canaries_preserved", "invalid_offset_error",
                 "invalid_offset_preserved", "binding_preserved", "pack_state_preserved"))
    require(type(item.get("invalid_offset_code")) is int and item["invalid_offset_code"] == 1282
            and type(item.get("after_invalid_error")) is int and item["after_invalid_error"] == 0,
            "Actual PBO offset validation or extraction error disagrees")
    state = item.get("pack_state")
    require(isinstance(state, dict) and state == PACK_STATE and all(type(value) is int for value in state.values()),
            "Actual GPU pack state changed")
    written = {index for start in starts for index in range(start, start + 2 * pixel_bytes)}
    require(all(value == 0xa5 for index, value in enumerate(pbo) if index not in written),
            "GPU readback overwrote a prefix, skip region, padding, or suffix")
    visible = b"".join(pbo[start:start + 2 * pixel_bytes] for start in starts)
    require(item.get("pixels") == hashlib.sha256(pbo).hexdigest()
            and item.get("exact_values") is (visible == upload)
            and item.get("shared_standard") is FORMATS[name][4], "GPU hashes or declared color semantics disagree")
    color_values(name, visible, upload)
    return visible


def webgl(device, document, coverage, gaps, identities):
    api = device.get("webgl2")
    require(isinstance(api, dict) and type(api.get("supported")) is bool, "Explicit WebGL2 support is required")
    if not api["supported"]:
        require(not document and not any(key in device for key in ("additionalReadbacks", "readbackExtensions",
                "integerReadback", "textureLimitValidation")), "A document GPU gate requires real WebGL2")
        coverage["webgl2"] = "not_supported"
        gaps.append("webgl2:not_supported_in_worker")
        return
    params = api.get("params", {})
    require(isinstance(params, dict), "Actual WebGL parameter values are required")
    for key, maximum in {"MAX_TEXTURE_SIZE": 8192, "MAX_CUBE_MAP_TEXTURE_SIZE": 8192,
                         "MAX_RENDERBUFFER_SIZE": 8192, "MAX_3D_TEXTURE_SIZE": 2048,
                         "MAX_ARRAY_TEXTURE_LAYERS": 256}.items():
        require(integer(params.get(key), 1, maximum), "WebGL published dimension exceeds real-supported policy")
    extensions = device.get("readbackExtensions")
    require(isinstance(extensions, dict) and set(extensions) == {"color_buffer_float", "texture_norm16"}
            and all(type(value) is bool for value in extensions.values()), "GPU optional extension coverage is missing")
    expected = list(BASE_FORMATS)
    for flag, names in (("color_buffer_float", ("rgba16f", "r11g11b10f")), ("texture_norm16", ("rgba16",))):
        if extensions[flag]:
            expected.extend(names)
        else:
            for name in names:
                coverage[name] = "extension_not_supported"
                gaps.append(name + ":extension_not_supported")
    require(isinstance(device.get("floatPbo"), dict)
            and device["floatPbo"].get("supported") is extensions["color_buffer_float"],
            "Native float PBO and extension exposure disagree")
    cases = device.get("additionalReadbacks")
    require(isinstance(cases, list) and len(cases) == len(expected)
            and all(isinstance(item, dict) for item in cases)
            and [item.get("name") for item in cases] == expected, "Owned GPU formats are missing, duplicated, or unexpected")
    for item in cases:
        visible = checked_case(item)
        name = item["name"]
        coverage[name] = "executed" if visible is not None else item["reason"]
        if visible is None:
            gaps.append(name + ":" + item["reason"])
        elif not FORMATS[name][4]:
            identities[name] = hashlib.sha256(visible).hexdigest()
    exact = device.get("integerReadback", {})
    flags(exact, ("exact", "no_error"))
    require(byte_array(exact.get("values"), 4) == bytes((17, 42, 63, 255))
            and type(exact.get("error")) is int and exact["error"] == 0,
            "Actual integer framebuffer calculation changed")
    limit = device.get("textureLimitValidation", {})
    require(isinstance(limit, dict) and limit.get("rejected") is True
            and type(limit.get("error")) is int and limit["error"] == 1281
            and integer(limit.get("maximum"), 1, 8192) and limit["maximum"] == params["MAX_TEXTURE_SIZE"]
            and integer(limit.get("attempted")) and limit["attempted"] == limit["maximum"] + 1,
            "WebGL getter and actual texture allocation validation disagree")
    coverage.update(webgl2="executed", integer_framebuffer="executed_exact", texture_limit="executed")


def limits(value, adapter=None):
    require(isinstance(value, dict) and set(value) == set(MAX_LIMITS) | set(ALIGNMENT_LIMITS),
            "Every actual adapter/device limit must be observed")
    for name, maximum in MAX_LIMITS.items():
        require(integer(value[name], 0, maximum) and (adapter is None or value[name] <= adapter[name]),
                "Actual WebGPU maximum exceeds the shared native-supported policy")
    for name, minimum in ALIGNMENT_LIMITS.items():
        require(integer(value[name], minimum, 2**32 - 2) and value[name] & (value[name] - 1) == 0
                and (adapter is None or value[name] >= adapter[name]), "WebGPU alignment limit is inconsistent")
    require(value["maxBufferSize"] >= 16 and value["maxStorageBufferBindingSize"] >= 16
            and value["maxComputeWorkgroupsPerDimension"] >= 4
            and value["maxComputeInvocationsPerWorkgroup"] >= 1
            and value["maxComputeWorkgroupSizeX"] >= 1 and value["maxStorageBuffersPerShaderStage"] >= 1
            and value["maxBindGroups"] >= 1, "Advertised limits cannot execute the owned compute fixture")


def feature_list(value):
    require(isinstance(value, list) and len(value) <= len(STANDARD_FEATURES)
            and all(isinstance(item, str) and item in STANDARD_FEATURES for item in value)
            and value == sorted(set(value)), "GPU features contain hidden, unknown, or duplicate names")
    return set(value)


def webgpu(value, document, coverage, gaps):
    require(isinstance(value, dict) and type(value.get("supported")) is bool, "Explicit WebGPU support is required")
    if not value["supported"]:
        require(not document and set(value) == {"supported"}, "A document GPU gate requires real hardware WebGPU")
        coverage["webgpu"] = "not_supported"
        gaps.append("webgpu:not_supported_in_worker")
        return
    require(isinstance(value.get("vendor"), str) and value["vendor"] in {"", "Apple Inc.", "NVIDIA Corporation", "ATI Technologies Inc.",
                                      "Intel Inc.", "Qualcomm", "ARM", "Microsoft", "Google Inc."}
            and all(value.get(key) == "" for key in ("architecture", "device", "description"))
            and value.get("isFallbackAdapter") is False, "Native GPU identity redaction or hardware acceleration failed")
    info = value.get("developer_info")
    require(isinstance(info, dict) and set(info) == {"driver", "backend", "type", "powerPreference",
            "d3dShaderModel", "vkDriverVersion", "memoryHeaps", "subgroupMatrixConfigs"}
            and all(info[key] is None or info[key] == "" for key in ("driver", "backend", "type", "powerPreference"))
            and all(info[key] is None for key in ("d3dShaderModel", "vkDriverVersion"))
            and all(info[key] is None or info[key] == [] for key in ("memoryHeaps", "subgroupMatrixConfigs")),
            "GPU developer metadata disclosed host-specific details")
    minimum, maximum = value.get("subgroupMinSize"), value.get("subgroupMaxSize")
    require(integer(minimum, 0, 1024) and integer(maximum, minimum, 1024)
            and (minimum == maximum == 0 or minimum > 0 and minimum & (minimum - 1) == 0
                 and maximum & (maximum - 1) == 0), "Actual subgroup bounds are inconsistent")
    available = feature_list(value.get("features"))
    enabled = feature_list(value.get("device_features"))
    requested = ["shader-f16"] if "shader-f16" in available else []
    require(value.get("requested_features") == requested and set(requested) <= enabled <= available
            and enabled - set(requested) <= {"core-features-and-limits"}, "Requested GPU features and actual device features disagree")
    limits(value.get("limits"))
    limits(value.get("device_limits"), value["limits"])
    request = value.get("required_limit_request", {})
    require(isinstance(request, dict) and value.get("required_limit_rejected") is True
            and request.get("name") == "maxTextureDimension2D"
            and integer(request.get("available")) and request["available"] == value["limits"]["maxTextureDimension2D"]
            and integer(request.get("requested")) and request["requested"] == request["available"] + 1
            and request.get("error") == "OperationError", "Actual requiredLimits rejection disagrees with the published adapter")
    rejected = value.get("hidden_feature_rejections")
    require(isinstance(rejected, list) and len(rejected) == len(HIDDEN_FEATURES)
            and all(isinstance(item, dict) and set(item) == {"name", "error"} and item["error"] == "TypeError"
                    for item in rejected) and [item["name"] for item in rejected] == list(HIDDEN_FEATURES),
            "A hidden feature request bypassed public capability validation")
    validation = value.get("limit_validation", {})
    require(isinstance(validation, dict) and value.get("actual_limit_enforced") is True and integer(validation.get("available"))
            and validation["available"] == value["device_limits"]["maxBufferSize"]
            and integer(validation.get("requested")) and validation["requested"] == validation["available"] + 4
            and validation.get("error") == "GPUValidationError", "Actual GPU device resource limit was not enforced")
    values = value.get("compute_values")
    require(isinstance(values, list) and len(values) == 4 and all(integer(item, 0, 2**32 - 1) for item in values)
            and values == [index * 3 + 7 for index in range(4)] and value.get("compute_exact") is True
            and value.get("compute_mode") == ("shader-f16" if requested else "u32"),
            "Actual GPU integer/f16 compute output changed")
    coverage.update(webgpu="executed", webgpu_features="executed", webgpu_limits="executed", compute="executed_exact")


def validate_gpu_readback(device: dict, document: bool) -> dict:
    require(isinstance(device, dict) and type(document) is bool, "GPU evidence and realm must be explicit")
    coverage, gaps, identities = {}, [], {}
    webgl(device, document, coverage, gaps, identities)
    webgpu(device.get("webgpu"), document, coverage, gaps)
    status = "executed" if coverage.get("webgl2") == coverage.get("webgpu") == "executed" else "not_verified"
    return {"status": status, "coverage": coverage, "coverage_gaps": gaps, "standard_common": list(STANDARD_COMMON),
            "identities": identities, "raw_math_scope": "executed_cases_only"}


def identity_gpu_readback(device: dict) -> dict:
    checked = validate_gpu_readback(device, False)
    return {"identities": checked["identities"], "coverage": checked["coverage"]}
