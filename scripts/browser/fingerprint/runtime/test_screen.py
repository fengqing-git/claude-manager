"""Offline host-baseline and native geometry contracts; no browser is started."""

from __future__ import annotations

import copy
import unittest

from .screen import (account_identity_sample, native_screen_changes, validate_baseline,
                     validate_device_screen, validate_native_screen, validate_native_screen_details)
from .validation import BASELINE_REALMS, compare_rounds, normalized_sample, validate_screen


def baseline(zoom=1.25):
    return {"kind": "cm-native-screen-baseline-v1",
            "screen": {"width": 1512, "height": 982, "availWidth": 1512, "availHeight": 944,
                       "availLeft": 0, "availTop": 38},
            "deviceScaleFactor": 2, "pageZoom": zoom,
            "contentBounds": {"x": 111, "y": 162, "width": 900, "height": 600},
            "outerBounds": {"x": 103, "y": 54, "width": 916, "height": 708}}


def snapshot():
    host = baseline()
    return {"kind": "cm-screen-native-v2", "supported": True, "topLevel": True,
            "screen": {**host["screen"], "colorDepth": 30, "pixelDepth": 30, "isExtended": True},
            "window": {"innerWidth": 720, "innerHeight": 480, "outerWidth": 916, "outerHeight": 708,
                       "screenX": 103, "screenY": 54, "screenLeft": 103, "screenTop": 54,
                       "devicePixelRatio": 2.5},
            "visualViewport": {"width": 720, "height": 480, "scale": 1, "offsetLeft": 0, "offsetTop": 0},
            "cssViewport": {"width": 720, "height": 480},
            "media": {key: True for key in ("deviceWidth", "deviceHeight", "resolution", "resolutionLower",
                "resolutionUpper", "width", "height", "widthLower", "widthUpper", "heightLower", "heightUpper",
                "gamutSrgb", "gamutP3")},
            "screenDetails": {"supported": True, "state": "not-requested"},
            "canvas": {"executed": True, "css": {"width": 96, "height": 48},
                       "devicePixelContentBox": {"width": 240, "height": 120},
                       "backing": {"width": 240, "height": 120},
                       "pixelRead": {"width": 240, "height": 120, "byteLength": 115200}}}


def sample(seed="one"):
    native = snapshot()
    device_screen = {**{key: native["screen"][key] for key in (
        "width", "height", "availWidth", "availHeight", "colorDepth", "pixelDepth")},
        **{key: native["window"][key] for key in (
            "devicePixelRatio", "innerWidth", "innerHeight", "outerWidth", "outerHeight")},
        "css_width_matches": True, "css_height_matches": True, "css_dpr_matches": True}
    return {"device": {"fixedCanvas": seed, "fixedAudio": seed, "screen": device_screen},
            "rendering": {"canvasHash": seed}, "screen": {"executed": True, "value": snapshot()}}


def rounds(same_identity=False):
    result = {}
    for account in ("account-a", "account-b", "account-c"):
        value = sample("same" if same_identity else account)
        for phase in (1, 2):
            result[(account, phase)] = {context: copy.deepcopy(value) for context in BASELINE_REALMS}
    return result


class NativeScreenTests(unittest.TestCase):
    def test_insecure_http_opt_in_never_fabricates_secure_context_capabilities(self):
        value = snapshot()
        del value["screen"]["isExtended"]
        value["screenDetails"]["supported"] = False
        before = copy.deepcopy(value)
        with self.assertRaises(ValueError):
            validate_native_screen(value, baseline())
        result = validate_native_screen(value, baseline(), insecure_context=True)
        self.assertEqual(result["status"], "matched_external_baseline")
        self.assertEqual(result["is_extended_coverage"], "not_exposed_in_insecure_context")
        self.assertEqual(result["screen_details_scope"], "not_measured")
        self.assertEqual(value, before)
        expected = baseline(); expected["screen"]["isExtended"] = True
        with self.assertRaises(ValueError):
            validate_native_screen(value, expected, insecure_context=True)
        value["screen"]["isExtended"] = "false"
        with self.assertRaises(ValueError):
            validate_native_screen(value, baseline(), insecure_context=True)

    def test_matches_external_host_without_requiring_a_virtual_tuple_or_srgb(self):
        value = snapshot()
        expected = baseline()
        expected["screen"].update(colorDepth=30, pixelDepth=30, isExtended=True)
        expected["media"] = {"gamutP3": True}
        self.assertEqual(validate_native_screen(value, expected)["status"], "matched_external_baseline")
        self.assertEqual(value["screen"]["height"], 982)

    def test_a_page_claim_cannot_replace_missing_external_native_geometry(self):
        value = snapshot()
        value["baselineComparison"] = {"status": "verified", "matched": True}
        value["checks"] = {"native": True}
        self.assertEqual(validate_native_screen(value)["status"], "not_verified")
        self.assertEqual(validate_screen({"executed": True, "value": value}, True),
                         "native_baseline_not_verified")
        expected = baseline()
        del expected["contentBounds"]
        self.assertEqual(validate_native_screen(value, expected)["reason"], "native_content_bounds_missing")

    def test_virtual_size_wrong_dpr_and_internally_consistent_wrong_pixels_are_rejected(self):
        for failure in ("screen", "DPR", "pixels"):
            value = snapshot()
            if failure == "screen":
                value["screen"]["width"] = 1280
            elif failure == "DPR":
                value["window"]["devicePixelRatio"] = 2
            else:
                value["canvas"]["devicePixelContentBox"] = {"width": 192, "height": 96}
                value["canvas"]["backing"] = {"width": 192, "height": 96}
                value["canvas"]["pixelRead"] = {"width": 192, "height": 96, "byteLength": 73728}
            with self.subTest(failure=failure), self.assertRaises(ValueError):
                validate_native_screen(value, baseline())

    def test_css_media_viewport_and_actual_pixel_buffer_cannot_disagree(self):
        for failure in ("media", "css", "content", "buffer"):
            value = snapshot()
            if failure == "media":
                value["media"]["deviceWidth"] = False
            elif failure == "css":
                value["cssViewport"]["width"] = 960
            elif failure == "content":
                value["window"]["innerWidth"] = 1280
                value["cssViewport"]["width"] = 1280
            else:
                value["canvas"]["pixelRead"]["byteLength"] -= 4
            with self.subTest(failure=failure), self.assertRaises(ValueError):
                validate_native_screen(value, baseline())

    def test_zoom_uses_native_scale_in_screen_details_and_local_iframe_viewport(self):
        value = snapshot()
        current = {**value["screen"], "devicePixelRatio": 2, "label": "Built-in display", "isInternal": True}
        value["screenDetails"] = {"state": "read", "currentScreen": current,
                                  "screens": [current, {**current, "width": 1920, "label": "External display"}]}
        validate_native_screen(value, baseline())
        value["screenDetails"]["currentScreen"]["devicePixelRatio"] = 2.5
        with self.assertRaisesRegex(ValueError, "ScreenDetails"):
            validate_native_screen(value, baseline())
        value = snapshot()
        value["topLevel"] = False
        value["window"].update(innerWidth=640, innerHeight=320)
        value["cssViewport"] = {"width": 640, "height": 320}
        expected = baseline()
        expected["viewportCss"] = {"width": 640, "height": 320}
        self.assertEqual(validate_native_screen(value, expected)["iframe_viewport"], "externally_matched")
        expected["viewportCss"]["width"] = 320
        with self.assertRaisesRegex(ValueError, "viewport"):
            validate_native_screen(value, expected)

    def test_unavailable_pixel_measurement_and_pinch_are_not_passes(self):
        value = snapshot()
        value["canvas"]["devicePixelContentBox"] = None
        self.assertEqual(validate_native_screen(value, baseline())["status"], "not_verified")
        value = snapshot()
        value["visualViewport"]["scale"] = 1.2
        self.assertEqual(validate_native_screen(value, baseline())["reason"], "pinch_zoom_not_covered")

    def test_full_native_display_list_accepts_three_and_rejects_virtual_single_screen(self):
        value = snapshot()
        displays = [
            {"screen": {"width": 2560, "height": 1440, "availWidth": 2560, "availHeight": 1294,
                        "availLeft": 0, "availTop": 30}, "deviceScaleFactor": 2},
            {"screen": {"width": 1728, "height": 1117, "availWidth": 1728, "availHeight": 1117,
                        "availLeft": -1728, "availTop": -136}, "deviceScaleFactor": 2},
            {"screen": {"width": 1440, "height": 2560, "availWidth": 1440, "availHeight": 2560,
                        "availLeft": 2560, "availTop": -864}, "deviceScaleFactor": 2}]
        observed = [{**row["screen"], "devicePixelRatio": 2, "label": "Real display"} for row in displays]
        value["screenDetails"] = {"state": "read", "screens": list(reversed(observed))}
        self.assertEqual(validate_native_screen_details(value, displays)["displays"], 3)
        value["screenDetails"]["screens"] = [observed[0]]
        with self.assertRaisesRegex(ValueError, "count"):
            validate_native_screen_details(value, displays)
        value["screenDetails"]["screens"] = copy.deepcopy(observed)
        value["screenDetails"]["screens"][2]["devicePixelRatio"] = 1
        with self.assertRaisesRegex(ValueError, "topology"):
            validate_native_screen_details(value, displays)

    def test_fractional_zoom_uses_painted_edge_snapping_not_a_fitted_virtual_size(self):
        value = snapshot()
        expected = baseline(1.1)
        value["window"].update(innerWidth=818, innerHeight=545, devicePixelRatio=2.2)
        value["cssViewport"] = {"width": 818.1818, "height": 545.4545}
        value["canvas"]["devicePixelContentBox"] = {"width": 212, "height": 105}
        value["canvas"]["backing"] = {"width": 212, "height": 105}
        value["canvas"]["pixelRead"] = {"width": 212, "height": 105, "byteLength": 89040}
        validate_native_screen(value, expected)
        value["canvas"]["devicePixelContentBox"]["width"] = 213
        value["canvas"]["backing"]["width"] = 213
        value["canvas"]["pixelRead"].update(width=213, byteLength=89460)
        with self.assertRaisesRegex(ValueError, "canvas"):
            validate_native_screen(value, expected)

    def test_external_baseline_schema_and_types_are_strict(self):
        for key, item in (("kind", "page-claimed"), ("pageZoom", True), ("pageZoom", float("nan")),
                          ("deviceScaleFactor", "2"), ("unknown", 1), ("contentBounds", [])):
            value = baseline()
            value[key] = item
            with self.subTest(key=key, item=item), self.assertRaises(ValueError):
                validate_baseline(value)
        value = baseline()
        value["screen"]["width"] = 1512.5
        with self.assertRaises(ValueError):
            validate_baseline(value)

    def test_malformed_observations_and_overflowing_input_are_explicit_failures(self):
        for field, item in (("cssViewport", []), ("visualViewport", [])):
            value = snapshot()
            value[field] = item
            with self.subTest(field=field), self.assertRaises(ValueError):
                validate_native_screen(value, baseline())
        value = snapshot()
        value["canvas"]["backing"] = []
        with self.assertRaises(ValueError):
            validate_native_screen(value, baseline())
        value = baseline()
        value["deviceScaleFactor"] = 10**1000
        with self.assertRaises(ValueError):
            validate_baseline(value)

    def test_normalization_retains_all_native_screen_readings_and_differences(self):
        value = sample()
        before = copy.deepcopy(value)
        normalized = normalized_sample(value)
        self.assertEqual(value, before)
        self.assertEqual(normalized["screen"], before["screen"])
        other = copy.deepcopy(normalized)
        other["screen"]["value"]["window"].update(screenX=400, screenLeft=400)
        self.assertNotEqual(normalized, other)
        changes = native_screen_changes(normalized, other)
        self.assertFalse(changes["raw_equal"])
        self.assertIn("screen.value.window.screenX", changes["changed_paths"])
        self.assertEqual(account_identity_sample(normalized), account_identity_sample(other))

    def test_restart_separates_native_window_changes_from_fixed_identity_stability(self):
        values = rounds()
        for context in BASELINE_REALMS:
            values[("account-a", 2)][context]["screen"]["value"]["window"].update(screenX=300, screenLeft=300)
            values[("account-a", 2)][context]["device"]["screen"].update(
                width=2560, height=1440, availWidth=2560, availHeight=1294, innerHeight=1163, outerHeight=1250)
        result = compare_rounds(values)
        self.assertTrue(result["stable_restarts"]["account-a"])
        self.assertFalse(result["raw_observation_stable_restarts"]["account-a"])
        self.assertFalse(result["native_screen_environment_changes"]["account-a"]["main"]["raw_equal"])
        self.assertIn("device.screen.outerHeight",
                      result["native_screen_environment_changes"]["account-a"]["main"]["changed_paths"])
        values[("account-a", 2)]["main"]["rendering"]["canvasHash"] = "changed"
        self.assertFalse(compare_rounds(values)["baseline_passed"])

    def test_native_geometry_never_creates_account_uniqueness(self):
        values = rounds(same_identity=True)
        for index, account in enumerate(("account-a", "account-b", "account-c")):
            for phase in (1, 2):
                for context in BASELINE_REALMS:
                    values[(account, phase)][context]["screen"]["value"]["window"].update(
                        screenX=index * 100, screenLeft=index * 100)
                    values[(account, phase)][context]["device"]["screen"].update(
                        width=1280 + index * 100, innerWidth=800 + index * 100)
        self.assertFalse(any(compare_rounds(values)["aggregate_unique_per_realm"].values()))

    def test_native_geometry_comparison_preserves_raw_checks_unknown_fields_and_identity(self):
        value = sample()
        before = copy.deepcopy(value)
        other = copy.deepcopy(value)
        for key in ("width", "height", "availWidth", "availHeight", "colorDepth", "pixelDepth",
                    "devicePixelRatio", "innerWidth", "innerHeight", "outerWidth", "outerHeight"):
            other["device"]["screen"][key] += 1
        self.assertEqual(account_identity_sample(value), account_identity_sample(other))
        self.assertEqual(value, before)
        self.assertEqual(len(native_screen_changes(value, other)["changed_paths"]), 11)
        for path in ("css_width_matches", "css_height_matches", "css_dpr_matches", "unknownIdentity"):
            changed = copy.deepcopy(other)
            changed["device"]["screen"][path] = False
            with self.subTest(path=path):
                self.assertNotEqual(account_identity_sample(value), account_identity_sample(changed))
        changed = copy.deepcopy(other)
        changed["device"]["fixedCanvas"] = "different"
        self.assertNotEqual(account_identity_sample(value), account_identity_sample(changed))

    def test_missing_native_proof_does_not_exclude_legacy_device_screen(self):
        value = sample()
        value["screen"]["executed"] = False
        self.assertEqual(account_identity_sample(value), value)
        del value["screen"]
        self.assertEqual(account_identity_sample(value), value)

    def test_duplicate_native_screen_values_must_agree_before_identity_comparison(self):
        value = sample()
        validate_device_screen(value["device"], value["screen"])
        for field in value["device"]["screen"]:
            if field.startswith("css_"):
                continue
            changed = copy.deepcopy(value)
            changed["device"]["screen"][field] += 1
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "disagree"):
                validate_device_screen(changed["device"], changed["screen"])
        del value["device"]["screen"]
        with self.assertRaisesRegex(ValueError, "missing"):
            validate_device_screen(value["device"], value["screen"])

    def test_duplicate_native_screen_boolean_one_is_not_a_numeric_match(self):
        for group, field in (("window", "devicePixelRatio"), ("screen", "colorDepth")):
            value = sample()
            value["screen"]["value"][group][field] = 1
            value["device"]["screen"][field] = True
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "disagree"):
                validate_device_screen(value["device"], value["screen"])

    def test_legacy_virtual_evidence_is_not_rewritten_as_native(self):
        value = sample()
        value["screen"]["value"]["kind"] = "cm-screen-v1"
        self.assertEqual(account_identity_sample(value), value)


if __name__ == "__main__":
    unittest.main()
