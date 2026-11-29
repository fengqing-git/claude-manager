"""GPU validator fixtures and negative cases; never start a browser or build Core."""

import copy
import hashlib
from pathlib import Path
import re
import struct
import unittest

from .gpu_validation import (ALIGNMENT_LIMITS, FORMATS, HIDDEN_FEATURES, MAX_LIMITS,
                            STANDARD_FEATURES, identity_gpu_readback, validate_gpu_readback)


def observation(name, noise=1):
    format_name, type_name, code, values, shared = FORMATS[name]
    upload = struct.pack("<" + code * len(values), *values)
    actual = bytearray(upload)
    if not shared:
        if name == "rgb10a2":
            for offset in range(0, len(actual), 4):
                word = int.from_bytes(actual[offset:offset + 4], "little")
                actual[offset:offset + 4] = (word | noise).to_bytes(4, "little")
        else:
            for offset in range(0, len(actual), 2):
                if offset % 8 != 6:
                    word = int.from_bytes(actual[offset:offset + 2], "little")
                    actual[offset:offset + 2] = (word | noise).to_bytes(2, "little")
    size, first, second = {8: (70, 34, 50), 16: (92, 44, 68), 32: (136, 64, 104)}[len(upload)]
    data = bytearray(b"\xa5" * size)
    data[first:first + len(actual) // 2] = actual[:len(actual) // 2]
    data[second:second + len(actual) // 2] = actual[len(actual) // 2:]
    return {"name": name, "executed": True, "preferredFormat": format_name, "preferredType": type_name,
            "shared_standard": shared, "exact_values": actual == upload,
            "raw": {"upload": list(upload), "typed": list(data), "pbo": list(data), "afterInvalid": list(data)},
            **{key: True for key in ("typed_matches_pbo", "canaries_preserved", "invalid_offset_error",
               "invalid_offset_preserved", "binding_preserved", "pack_state_preserved")},
            "invalid_offset_code": 1282, "after_invalid_error": 0,
            "pack_state": {"alignment": 8, "rowLength": 5, "skipPixels": 1, "skipRows": 1},
            "pixels": hashlib.sha256(data).hexdigest()}


def device():
    published = {**MAX_LIMITS, **ALIGNMENT_LIMITS}
    features = sorted(["core-features-and-limits", "shader-f16", "subgroups"])
    return {
        "webgl2": {"supported": True, "params": {"MAX_TEXTURE_SIZE": 8192, "MAX_CUBE_MAP_TEXTURE_SIZE": 8192,
            "MAX_RENDERBUFFER_SIZE": 8192, "MAX_3D_TEXTURE_SIZE": 2048, "MAX_ARRAY_TEXTURE_LAYERS": 256}},
        "floatPbo": {"supported": True},
        "additionalReadbacks": [observation(name) for name in FORMATS],
        "readbackExtensions": {"color_buffer_float": True, "texture_norm16": True},
        "integerReadback": {"exact": True, "no_error": True, "values": [17, 42, 63, 255], "error": 0},
        "textureLimitValidation": {"rejected": True, "maximum": 8192, "attempted": 8193, "error": 1281},
        "webgpu": {
            "supported": True, "vendor": "Apple Inc.", "architecture": "", "device": "", "description": "",
            "isFallbackAdapter": False, "subgroupMinSize": 32, "subgroupMaxSize": 32,
            "developer_info": {key: None for key in ("driver", "backend", "type", "powerPreference",
                "d3dShaderModel", "vkDriverVersion", "memoryHeaps", "subgroupMatrixConfigs")},
            "features": features, "limits": published, "device_limits": copy.deepcopy(published),
            "requested_features": ["shader-f16"], "device_features": features[:2],
            "required_limit_rejected": True,
            "required_limit_request": {"name": "maxTextureDimension2D", "available": 8192,
                                       "requested": 8193, "error": "OperationError"},
            "hidden_feature_rejections": [{"name": name, "error": "TypeError"} for name in HIDDEN_FEATURES],
            "actual_limit_enforced": True,
            "limit_validation": {"available": 268435456, "requested": 268435460, "error": "GPUValidationError"},
            "compute_values": [7, 10, 13, 16], "compute_exact": True, "compute_mode": "shader-f16",
        },
    }


def change_readback(value, index, replacement):
    item = value["additionalReadbacks"][index]
    for key in ("typed", "pbo", "afterInvalid"):
        item["raw"][key] = list(replacement)
    item["pixels"] = hashlib.sha256(bytes(replacement)).hexdigest()


class GpuValidationTests(unittest.TestCase):
    def test_actual_owned_bytes_limits_and_exact_math_are_checked_without_mutation(self):
        value = device()
        original = copy.deepcopy(value)
        result = validate_gpu_readback(value, True)
        self.assertEqual(result["status"], "executed")
        self.assertEqual(result["coverage_gaps"], [])
        self.assertEqual(set(result["identities"]), {"rgb10a2", "rgba16f", "rgba16"})
        self.assertEqual(value, original)

    def test_no_raw_or_stale_hash_cannot_be_replaced_by_true_booleans(self):
        for failure in ("raw", "pixels", "upload", "typed", "pbo", "afterInvalid"):
            value = device()
            item = value["additionalReadbacks"][3]
            if failure == "raw": del item["raw"]
            elif failure == "pixels": item["pixels"] = "a" * 64
            else: item["raw"][failure][0] ^= 1
            with self.subTest(failure=failure), self.assertRaises(ValueError):
                validate_gpu_readback(value, True)

    def test_consistently_forged_canaries_alpha_and_high_color_bits_still_fail(self):
        for index, offset, bit in ((0, 0, 1), (3, 44 + 3, 0x40), (4, 64 + 6, 1), (6, 64, 4)):
            value = device()
            data = value["additionalReadbacks"][index]["raw"]["pbo"][:]
            data[offset] ^= bit
            change_readback(value, index, data)
            with self.subTest(index=index), self.assertRaises(ValueError):
                validate_gpu_readback(value, True)

    def test_coarse_data_cannot_be_made_unique_even_with_matching_buffers_and_hashes(self):
        for index in (0, 1, 2, 5):
            value = device()
            item = value["additionalReadbacks"][index]
            offset = 34 if index < 3 else 44
            data = item["raw"]["pbo"][:]
            data[offset] ^= 1
            change_readback(value, index, data)
            item["exact_values"] = False
            with self.subTest(index=index), self.assertRaises(ValueError):
                validate_gpu_readback(value, True)

    def test_pack_binding_errors_and_cleanup_are_not_overridden_by_raw_equality(self):
        for change in ({"pack_state": {"alignment": 8, "rowLength": 5, "skipPixels": True, "skipRows": 1}},
                       {"binding_preserved": False}, {"invalid_offset_code": 0}, {"after_invalid_error": 1282},
                       {"cleanup_errors": []}, {"invalid_offset_preserved": 1}):
            value = device()
            value["additionalReadbacks"][3].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_gpu_readback(value, True)

    def test_native_rejected_pairs_are_gaps_not_executed_identity(self):
        value = device()
        item = value["additionalReadbacks"][3]
        value["additionalReadbacks"][3] = {"name": "rgb10a2", "executed": False,
            "reason": "native_read_pair_unavailable", "preferredFormat": 0x1908, "preferredType": 0x1401,
            "readError": 1282, "destination_preserved": True,
            "raw": {"upload": item["raw"]["upload"], "typed": [0xa5] * 92}}
        result = validate_gpu_readback(value, True)
        self.assertIn("rgb10a2:native_read_pair_unavailable", result["coverage_gaps"])
        self.assertNotIn("rgb10a2", result["identities"])
        rejected = value["additionalReadbacks"][3]
        for change in ({"preferredType": 0x8368}, {"readError": 1285}, {"destination_preserved": False}):
            broken = copy.deepcopy(value)
            broken["additionalReadbacks"][3] = {**rejected, **change}
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_gpu_readback(broken, True)

    def test_unavailable_optional_extensions_are_reported_and_not_fabricated(self):
        value = device()
        value["readbackExtensions"] = {"color_buffer_float": False, "texture_norm16": False}
        value["floatPbo"]["supported"] = False
        value["additionalReadbacks"] = value["additionalReadbacks"][:4]
        result = validate_gpu_readback(value, True)
        self.assertEqual(len(result["coverage_gaps"]), 3)
        self.assertEqual(set(result["identities"]), {"rgb10a2"})
        value["additionalReadbacks"].append(observation("rgba16f"))
        with self.assertRaises(ValueError): validate_gpu_readback(value, True)

    def test_optional_framebuffer_failure_is_a_gap_but_required_formats_cannot_be_skipped(self):
        value = device()
        for index in (0, 4):
            broken = copy.deepcopy(value)
            item = broken["additionalReadbacks"][index]
            broken["additionalReadbacks"][index] = {"name": item["name"], "executed": False,
                "reason": "native_framebuffer_unavailable", "uploadError": 0, "status": 0x8cdd,
                "raw": {"upload": item["raw"]["upload"]}}
            if index == 0:
                with self.assertRaises(ValueError): validate_gpu_readback(broken, True)
            else:
                result = validate_gpu_readback(broken, True)
                self.assertIn("rgba16f:native_framebuffer_unavailable", result["coverage_gaps"])
                self.assertNotIn("rgba16f", result["identities"])

    def test_duplicate_missing_and_unbounded_format_evidence_is_rejected(self):
        for failure in ("duplicate", "missing", "oversize", "boolean_byte", "name_type"):
            value = device()
            if failure == "duplicate": value["additionalReadbacks"][1] = observation("rgb565")
            elif failure == "missing": value["additionalReadbacks"].pop()
            elif failure == "oversize": value["additionalReadbacks"][3]["raw"]["pbo"] *= 10
            elif failure == "boolean_byte": value["additionalReadbacks"][3]["raw"]["pbo"][0] = True
            else: value["additionalReadbacks"][3]["name"] = []
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate_gpu_readback(value, True)

    def test_integer_and_compute_exact_claims_are_recomputed_from_actual_values(self):
        for location in ("integer", "compute", "missing_compute", "boolean_compute"):
            value = device()
            if location == "integer": value["integerReadback"]["values"][1] += 1
            elif location == "compute": value["webgpu"]["compute_values"][1] += 1
            elif location == "missing_compute": del value["webgpu"]["compute_values"]
            else: value["webgpu"]["compute_values"][0] = True
            with self.subTest(location=location), self.assertRaises(ValueError): validate_gpu_readback(value, True)

    def test_real_resource_and_required_limits_must_agree_with_getters(self):
        changes = (("limits", "maxTextureDimension2D", 16384), ("device_limits", "maxBufferSize", 536870912),
                   ("device_limits", "minStorageBufferOffsetAlignment", 128),
                   ("required_limit_request", "requested", 8192), ("required_limit_request", "error", None),
                   ("limit_validation", "requested", 268435456), ("limit_validation", "error", None))
        for section, key, replacement in changes:
            value = device()
            value["webgpu"][section][key] = replacement
            with self.subTest(section=section, key=key), self.assertRaises(ValueError): validate_gpu_readback(value, True)
        value = device(); value["textureLimitValidation"]["attempted"] = 8192
        with self.assertRaises(ValueError): validate_gpu_readback(value, True)

    def test_optional_feature_advertisement_requests_and_compute_mode_are_consistent(self):
        for failure in ("experimental", "unknown", "missing_request", "missing_device", "hidden_accepted", "wrong_shader"):
            value = device(); api = value["webgpu"]
            if failure in {"experimental", "unknown"}: api["features"].append(HIDDEN_FEATURES[0] if failure == "experimental" else "invented")
            elif failure == "missing_request": api["requested_features"] = []
            elif failure == "missing_device": api["device_features"] = ["core-features-and-limits"]
            elif failure == "hidden_accepted": api["hidden_feature_rejections"][0]["error"] = None
            else: api["compute_mode"] = "u32"
            with self.subTest(failure=failure), self.assertRaises(ValueError): validate_gpu_readback(value, True)
        value = device(); api = value["webgpu"]
        api["features"].remove("shader-f16"); api["device_features"].remove("shader-f16")
        api["requested_features"] = []; api["compute_mode"] = "u32"
        self.assertEqual(validate_gpu_readback(value, True)["coverage"]["compute"], "executed_exact")

    def test_metadata_software_fallback_and_impossible_subgroups_are_rejected(self):
        for change in ({"isFallbackAdapter": True}, {"architecture": "host-details"},
                       {"subgroupMinSize": 64, "subgroupMaxSize": 32}, {"vendor": []}):
            value = device(); value["webgpu"].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError): validate_gpu_readback(value, True)
        value = device(); value["webgpu"]["developer_info"]["memoryHeaps"] = [{"size": 10}]
        with self.assertRaises(ValueError): validate_gpu_readback(value, True)

    def test_identity_contains_only_native_projected_color_domains(self):
        value = device()
        first = identity_gpu_readback(value)
        self.assertEqual(set(first), {"identities", "coverage"})
        self.assertEqual(set(first["identities"]), {"rgb10a2", "rgba16f", "rgba16"})
        self.assertNotIn("compute", first["identities"])
        other = device(); other["webgpu"]["vendor"] = "Intel Inc."
        self.assertEqual(first, identity_gpu_readback(other))
        other["additionalReadbacks"][4] = observation("rgba16f", noise=2)
        self.assertNotEqual(first["identities"]["rgba16f"], identity_gpu_readback(other)["identities"]["rgba16f"])

    def test_unavailable_worker_gpu_is_never_presented_as_completed(self):
        value = {"webgl2": {"supported": False}, "webgpu": {"supported": False}}
        result = validate_gpu_readback(value, False)
        self.assertEqual(result["status"], "not_verified")
        self.assertEqual(result["identities"], {})
        self.assertEqual(len(result["coverage_gaps"]), 2)
        with self.assertRaises(ValueError): validate_gpu_readback(value, True)

    def test_missing_raw_metadata_and_wrong_json_types_fail_closed(self):
        for key in ("integerReadback", "textureLimitValidation", "readbackExtensions"):
            value = device(); value[key] = []
            with self.subTest(key=key), self.assertRaises(ValueError): validate_gpu_readback(value, True)
        for key in ("required_limit_request", "limit_validation", "limits", "developer_info"):
            value = device(); value["webgpu"][key] = []
            with self.subTest(key=key), self.assertRaises(ValueError): validate_gpu_readback(value, True)
        value = device(); value["webgpu"]["device_limits"]["maxImmediateSize"] = True
        with self.assertRaises(ValueError): validate_gpu_readback(value, True)

    def test_pinned_native_limit_and_feature_tables_match_the_validator(self):
        folder = Path(__file__).resolve().parents[1] / "device"
        native = {name: int(value) for name, value in re.findall(r"X\((\w+),\s*(\d+)\)",
                                                               (folder / "account_webgpu_policy.h").read_text())}
        self.assertEqual(native, {**MAX_LIMITS, **ALIGNMENT_LIMITS})
        self.assertEqual(len(STANDARD_FEATURES), 24)
        self.assertEqual(len(HIDDEN_FEATURES), 5)


if __name__ == "__main__":
    unittest.main()
